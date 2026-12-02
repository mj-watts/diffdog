use crate::process::run;
use anyhow::{Context, Result, bail, ensure};
use std::{
    ffi::{OsStr, OsString},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::Command,
};

pub const PAGE_SIZE: usize = 150;
const MAX_METADATA: usize = 16 * 1024 * 1024;
const MAX_PATCH: usize = 2 * 1024 * 1024;
pub const MAX_BLOB: usize = 512 * 1024;

#[derive(Clone, Debug)]
pub struct Repo(pub PathBuf);

#[derive(Debug)]
pub struct Ref {
    pub name: String,
    pub target: String,
}

#[derive(Clone, Debug)]
pub struct Commit {
    pub id: String,
    pub parents: Vec<String>,
    pub author: String,
    pub author_email: String,
    pub date: String,
    pub committer: String,
    pub committer_email: String,
    pub committed_date: String,
    pub subject: String,
    pub body: String,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub mode: String,
    pub oid: String,
}

impl Entry {
    pub fn is_regular(&self) -> bool {
        matches!(self.mode.as_str(), "100644" | "100755")
    }
}

#[derive(Clone, Debug)]
pub struct File {
    pub status: String,
    pub old_path: OsString,
    pub new_path: OsString,
    pub old: Option<Entry>,
    pub new: Option<Entry>,
}

impl File {
    pub fn label(&self) -> String {
        if self.old_path != self.new_path {
            format!(
                "{} → {}",
                self.old_path.to_string_lossy(),
                self.new_path.to_string_lossy()
            )
        } else {
            self.new_path.to_string_lossy().into_owned()
        }
    }
}

#[derive(Clone, Debug)]
pub struct Comparison {
    pub commit: String,
    pub parent: Option<String>,
}

impl Repo {
    pub fn open(directory: &Path) -> Result<Self> {
        let repo = Self(directory.canonicalize().context("Could not open folder")?);
        let bare = repo
            .text(["rev-parse", "--is-bare-repository"])
            .context("Select a Git repository folder")?;
        let flag = if bare.trim() == "true" {
            "--absolute-git-dir"
        } else {
            "--show-toplevel"
        };
        let path = run(repo.command().args(["rev-parse", flag]), MAX_METADATA)?;
        let path = path
            .strip_suffix(b"\n")
            .context("Git did not return a repository path")?;
        Ok(Self(PathBuf::from(OsStr::from_bytes(path))))
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new("/usr/bin/git");
        for (name, _) in std::env::vars_os() {
            if name.as_encoded_bytes().starts_with(b"GIT_") {
                cmd.env_remove(name);
            }
        }
        cmd.current_dir(&self.0)
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_ALLOW_PROTOCOL", "")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_NO_REPLACE_OBJECTS", "1")
            .args([
                "--no-pager",
                "--literal-pathspecs",
                "-c",
                "core.quotePath=true",
            ]);
        cmd
    }

    fn text<const N: usize>(&self, args: [&str; N]) -> Result<String> {
        let output = run(self.command().args(args), MAX_METADATA)?;
        Ok(String::from_utf8_lossy(&output).into_owned())
    }

    pub fn refs(&self) -> Result<Vec<Ref>> {
        let head = self.resolve("HEAD").ok();
        let symbolic = self
            .text(["symbolic-ref", "--quiet", "--short", "HEAD"])
            .ok();
        let mut refs = vec![Ref {
            name: symbolic.map_or("Current checkout (detached)".into(), |name| {
                format!("Current checkout ({})", name.trim_end())
            }),
            target: head.unwrap_or_default(),
        }];
        let output = self.text([
            "for-each-ref",
            "--format=%(refname)%00%(objecttype)%00%(objectname)%00%(*objecttype)%00%(*objectname)",
            "refs/heads",
            "refs/tags",
        ])?;
        for line in output.lines() {
            let fields: Vec<_> = line.split('\0').collect();
            let [name, kind, oid, peeled_kind, peeled_oid] = fields.as_slice() else {
                continue;
            };
            let target = match (*kind, *peeled_kind) {
                ("commit", _) => (*oid).to_owned(),
                ("tag", "commit") => (*peeled_oid).to_owned(),
                ("tag", "tag") => match self.resolve(name) {
                    Ok(id) => id,
                    Err(_) => continue,
                },
                _ => continue,
            };
            let label = if let Some(branch) = name.strip_prefix("refs/heads/") {
                format!("Branch: {branch}")
            } else {
                format!("Tag: {}", name.strip_prefix("refs/tags/").unwrap_or(name))
            };
            refs.push(Ref {
                name: label,
                target,
            });
        }
        Ok(refs)
    }

    fn resolve(&self, target: &str) -> Result<String> {
        let value = self.text([
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{target}^{{commit}}"),
        ])?;
        let id = value.trim().to_owned();
        ensure!(valid_id(&id), "Git returned an invalid object ID");
        Ok(id)
    }

    pub fn history(&self, target: &str, skip: usize) -> Result<Vec<Commit>> {
        if target.is_empty() {
            return Ok(Vec::new());
        }
        ensure!(valid_id(target), "Invalid history revision");
        let mut commits = Vec::new();
        let output = run(
            self.command().args([
                "log",
                "-z",
                "--topo-order",
                "--no-notes",
                "--no-show-signature",
                "--no-decorate",
                "--encoding=UTF-8",
                "--format=%H%x00%P%x00%an%x00%ae%x00%aI%x00%cn%x00%ce%x00%cI%x00%s%x00%b",
                &format!("--skip={skip}"),
                &format!("--max-count={PAGE_SIZE}"),
                target,
                "--",
            ]),
            MAX_METADATA,
        )?;
        let mut fields = output.split_terminator_nul();
        while let Some(id) = fields.next() {
            let mut get = || {
                fields
                    .next()
                    .map(decode)
                    .context("Incomplete Git history record")
            };
            let id = decode(id);
            let parents: Vec<_> = get()?.split_ascii_whitespace().map(str::to_owned).collect();
            ensure!(
                valid_id(&id) && parents.iter().all(|p| valid_id(p)),
                "Invalid Git history record"
            );
            commits.push(Commit {
                id,
                parents,
                author: get()?,
                author_email: get()?,
                date: get()?,
                committer: get()?,
                committer_email: get()?,
                committed_date: get()?,
                subject: get()?,
                body: get()?,
            });
        }
        Ok(commits)
    }

    fn diff_command(&self, comparison: &Comparison, format: &str) -> Result<Command> {
        ensure!(valid_id(&comparison.commit), "Invalid commit ID");
        let mut command = self.command();
        command.args([
            "diff-tree",
            format,
            "--no-commit-id",
            "-r",
            "-M",
            "-l1000",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--ignore-submodules=none",
            "--no-relative",
        ]);
        if format == "--raw" {
            command.args(["-z", "--no-abbrev"]);
        } else {
            command.args([
                "--full-index",
                "--src-prefix=a/",
                "--dst-prefix=b/",
                "--submodule=short",
                "--output-indicator-new=+",
                "--output-indicator-old=-",
                "--output-indicator-context= ",
                "--diff-algorithm=myers",
                "--unified=3",
            ]);
        }
        if let Some(parent) = &comparison.parent {
            ensure!(valid_id(parent), "Invalid parent ID");
            command.arg(parent);
        } else {
            // git log hides parents at shallow history boundaries. Do not show
            // a whole tree as additions unless this really is a root commit.
            let object = run(
                self.command()
                    .args(["cat-file", "commit", &comparison.commit]),
                MAX_METADATA,
            )?;
            let parents = object
                .split(|&byte| byte == b'\n')
                .take_while(|line| !line.is_empty());
            ensure!(
                !parents.into_iter().any(|line| line.starts_with(b"parent ")),
                "Parent unavailable in this local history"
            );
            command.arg("--root");
        }
        command.args([comparison.commit.as_str(), "--"]);
        Ok(command)
    }

    pub fn files(&self, comparison: &Comparison) -> Result<Vec<File>> {
        let bytes = run(&mut self.diff_command(comparison, "--raw")?, MAX_METADATA)?;
        parse_files(&bytes)
    }

    pub fn patch(&self, comparison: &Comparison, file: &File) -> Result<String> {
        let mut command = self.diff_command(comparison, "--patch")?;
        command.arg(&file.old_path);
        if file.old_path != file.new_path {
            command.arg(&file.new_path);
        }
        Ok(decode(&run(&mut command, MAX_PATCH)?))
    }

    pub fn blob(&self, entry: Option<&Entry>) -> Result<Vec<u8>> {
        let Some(entry) = entry else {
            return Ok(Vec::new());
        };
        ensure!(
            entry.is_regular() && valid_id(&entry.oid),
            "Not a regular Git blob"
        );
        run(
            self.command().args(["cat-file", "blob", &entry.oid]),
            MAX_BLOB,
        )
    }
}

fn parse_files(bytes: &[u8]) -> Result<Vec<File>> {
    let mut records = bytes.split_terminator_nul();
    let mut files = Vec::new();
    while let Some(meta) = records.next() {
        let meta = std::str::from_utf8(meta)?;
        let fields: Vec<_> = meta.split_ascii_whitespace().collect();
        let [old_mode, new_mode, old_hash, new_hash, status] = fields.as_slice() else {
            bail!("Invalid Git file record");
        };
        let entry = |mode: &str, oid: &str| {
            (mode != "000000").then(|| Entry {
                mode: mode.to_owned(),
                oid: oid.to_owned(),
            })
        };
        let mut path = || {
            records
                .next()
                .map(|p| OsStr::from_bytes(p).to_owned())
                .context("Git omitted a changed path")
        };
        let old_path = path()?;
        let new_path = if status.starts_with(['R', 'C']) {
            path()?
        } else {
            old_path.clone()
        };
        files.push(File {
            status: (*status).to_owned(),
            old_path,
            new_path,
            old: entry(
                old_mode
                    .strip_prefix(':')
                    .context("Missing Git file record prefix")?,
                old_hash,
            ),
            new: entry(new_mode, new_hash),
        });
    }
    Ok(files)
}

pub fn short(id: &str) -> &str {
    &id[..id.len().min(8)]
}

fn valid_id(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn decode(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

trait NullRecords {
    fn split_terminator_nul(&self) -> impl Iterator<Item = &[u8]>;
}
impl NullRecords for [u8] {
    fn split_terminator_nul(&self) -> impl Iterator<Item = &[u8]> {
        // Slice::split yields a synthetic final empty field. Empty fields inside
        // the records (root parents, empty commit bodies) must remain intact.
        self.split(|byte| *byte == 0)
            .take(self.iter().filter(|&&b| b == 0).count())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn git(repo: &Repo, args: &[&str]) -> Result<()> {
        run(
            repo.command()
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_AUTHOR_NAME", "Fixture")
                .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
                .env("GIT_COMMITTER_NAME", "Fixture")
                .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
                .args(args),
            MAX_METADATA,
        )?;
        Ok(())
    }

    #[test]
    fn committed_reflow_root_and_rename() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let repo = Repo(dir.path().to_owned());
        git(&repo, &["init", "--initial-branch=base", "--template="])?;
        let name = "-demo [literal].rs";
        let before = "fn demo() {\n    call(1, 10);\n}\n";
        let after = "fn demo() {\n    call(\n        1,\n        20\n    );\n}\n";
        fs::write(dir.path().join(name), before)?;
        git(&repo, &["add", "--", name])?;
        git(&repo, &["commit", "-m", "Root"])?;
        let root = repo.resolve("HEAD")?;
        git(&repo, &["tag", "root-point"])?;
        fs::write(dir.path().join(name), after)?;
        git(&repo, &["add", "--", name])?;
        git(
            &repo,
            &[
                "commit",
                "-m",
                "Reflow and change argument",
                "-m",
                "Fixture body",
            ],
        )?;
        let edited = repo.resolve("HEAD")?;
        git(&repo, &["mv", "--", name, "moved.rs"])?;
        git(&repo, &["commit", "-m", "Rename"])?;
        fs::write(
            dir.path().join("moved.rs"),
            "Uncommitted and intentionally ignored\n",
        )?;

        let child = dir.path().join("nested");
        fs::create_dir(&child)?;
        let repo = Repo::open(&child)?;
        assert_eq!(repo.0, dir.path().canonicalize()?);
        let refs = repo.refs()?;
        assert!(refs.iter().any(|r| r.name == "Branch: base"));
        assert!(
            refs.iter()
                .any(|r| r.name == "Tag: root-point" && r.target == root)
        );
        let history = repo.history(&refs[0].target, 0)?;
        assert_eq!(history.len(), 3);
        assert_eq!(repo.history(&refs[0].target, 2)?[0].id, root);
        assert_eq!(history[1].body.trim(), "Fixture body");
        assert_eq!(history[1].author_email, "fixture@example.invalid");
        assert_eq!(history[1].committer, "Fixture");
        assert_eq!(history[1].committer_email, "fixture@example.invalid");
        assert!(!history[1].committed_date.is_empty());
        let compare = |commit: &Commit| Comparison {
            commit: commit.id.clone(),
            parent: commit.parents.first().cloned(),
        };
        let rename = compare(&history[0]);
        let file = &repo.files(&rename)?[0];
        assert_eq!(file.status, "R100");
        assert!(repo.patch(&rename, file)?.contains("rename to moved.rs"));
        assert_eq!(repo.blob(file.new.as_ref())?, after.as_bytes());
        let reflow = compare(&history[1]);
        assert_eq!(reflow.commit, edited);
        let file = &repo.files(&reflow)?[0];
        let patch = repo.patch(&reflow, file)?;
        assert!(patch.contains("-    call(1, 10);"));
        assert!(patch.contains("+        20"));
        if std::env::var_os("DIFFDOG_DIFFT").is_some() {
            use crate::structural::{Engine, View, view};
            let View::Rows { label, rows } = view(
                Engine::discover().map_err(|e| e.to_string()),
                &repo,
                &reflow,
                file,
            ) else {
                bail!("Expected structural rows for Git fixture");
            };
            assert_eq!(label, "Structural diff · Rust");
            let before = rows
                .iter()
                .filter_map(|r| r.old.as_ref())
                .find(|line| !line.changes.is_empty())
                .unwrap();
            let after = rows
                .iter()
                .filter_map(|r| r.new.as_ref())
                .find(|line| !line.changes.is_empty())
                .unwrap();
            assert_eq!((before.number, before.changes.len()), (2, 1));
            assert_eq!((after.number, after.changes.len()), (4, 1));
            let full = crate::structural::full_file(
                Engine::discover().map_err(|e| e.to_string()),
                &repo,
                file,
            )?;
            assert_eq!(full.label, "Structural diff · Rust");
            let old: Vec<_> = full
                .rows
                .iter()
                .filter_map(|row| row.old.as_ref())
                .collect();
            let new: Vec<_> = full
                .rows
                .iter()
                .filter_map(|row| row.new.as_ref())
                .collect();
            assert_eq!(
                old.iter()
                    .map(|line| line.text.as_str())
                    .collect::<Vec<_>>(),
                ["fn demo() {", "    call(1, 10);", "}"]
            );
            assert_eq!(
                new.iter().map(|line| line.number).collect::<Vec<_>>(),
                [1, 2, 3, 4, 5, 6]
            );
            assert_eq!(new[3].changes, [(8, 10)]);
            assert_eq!(full.syntax[0].len(), old.len());
            assert_eq!(full.syntax[1].len(), new.len());
        }
        let unavailable = Comparison {
            commit: edited,
            parent: None,
        };
        assert!(
            repo.files(&unavailable)
                .unwrap_err()
                .to_string()
                .contains("Parent unavailable")
        );
        let root = compare(&history[2]);
        let file = &repo.files(&root)?[0];
        assert_eq!(file.status, "A");
        assert!(file.old.is_none());
        assert!(repo.patch(&root, file)?.contains("new file mode 100644"));
        let full =
            crate::structural::full_file(Err("Engine disabled in fixture".into()), &repo, file)?;
        assert_eq!(full.label, "Added file");
        assert!(
            full.rows
                .iter()
                .all(|row| row.old.is_none() && row.changed())
        );
        Ok(())
    }

    #[test]
    fn merge_can_compare_each_parent() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let repo = Repo(dir.path().to_owned());
        git(&repo, &["init", "--initial-branch=base", "--template="])?;
        git(&repo, &["commit", "--allow-empty", "-m", "Root"])?;
        git(&repo, &["switch", "-c", "side"])?;
        fs::write(dir.path().join("side.txt"), "side\n")?;
        git(&repo, &["add", "side.txt"])?;
        git(&repo, &["commit", "-m", "Side"])?;
        git(&repo, &["switch", "base"])?;
        fs::write(dir.path().join("base.txt"), "base\n")?;
        git(&repo, &["add", "base.txt"])?;
        git(&repo, &["commit", "-m", "Base"])?;
        git(&repo, &["merge", "--no-ff", "-m", "Merge", "side"])?;
        let id = repo.resolve("HEAD")?;
        let commits = repo.history(&id, 0)?;
        let merge = &commits[0];
        assert_eq!(merge.parents.len(), 2);
        for (parent, expected) in merge.parents.iter().zip(["side.txt", "base.txt"]) {
            let comparison = Comparison {
                commit: id.clone(),
                parent: Some(parent.clone()),
            };
            let files = repo.files(&comparison)?;
            assert_eq!(files.len(), 1);
            assert_eq!(files[0].new_path, expected);
            assert!(repo.patch(&comparison, &files[0])?.contains(expected));
        }
        Ok(())
    }

    #[test]
    fn rename_preserves_path_bytes() {
        let mut input = format!(
            ":100644 100644 {} {} R100\0",
            "1".repeat(40),
            "1".repeat(40)
        )
        .into_bytes();
        input.extend(b"old\nname\0new\xff\0");
        let files = parse_files(&input).unwrap();
        assert_eq!(files[0].old_path.as_encoded_bytes(), b"old\nname");
        assert_eq!(files[0].new_path.as_encoded_bytes(), b"new\xff");
    }
}
