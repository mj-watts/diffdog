mod current_files;
mod file_counts;

pub use file_counts::FileCounts;

use crate::{
    image_preview,
    process::{run, run_diff},
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    ffi::{OsStr, OsString},
    fs,
    io::Read,
    os::unix::ffi::OsStrExt,
    path::{Component, Path, PathBuf},
    process::Command,
    sync::Arc,
};

pub const PAGE_SIZE: usize = 150;
const MAX_METADATA: usize = 16 * 1024 * 1024;
const MAX_PATCH: usize = 2 * 1024 * 1024;
const MAX_BLOB: usize = 512 * 1024;

pub fn blob_limit(old: &OsStr, new: &OsStr) -> usize {
    if image_preview::supported_path(old) || image_preview::supported_path(new) {
        8 * 1024 * 1024
    } else {
        MAX_BLOB
    }
}

#[derive(Clone, Debug)]
pub struct Repo(pub PathBuf);

#[derive(Debug, PartialEq, Eq)]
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
    pub file_counts: Option<FileCounts>,
    /// Case-normalized paths changed versus the first parent, when available.
    pub changed_paths: Option<Vec<String>>,
}

pub fn search_path(path: &OsStr) -> String {
    path.to_string_lossy().to_lowercase()
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum WorkingSide {
    Staged,
    Unstaged,
}

#[derive(Debug, Default, PartialEq, Eq, Hash)]
pub struct WorkingContent {
    pub before: Option<Arc<[u8]>>,
    pub after: Option<Arc<[u8]>>,
    pub(crate) before_entry: Option<Entry>,
    pub(crate) after_entry: Option<Entry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkingFile {
    pub index: u8,
    pub worktree: u8,
    pub path: OsString,
    pub original: Option<OsString>,
}

impl WorkingFile {
    pub fn label(&self) -> String {
        if let Some(original) = &self.original {
            format!(
                "{} → {}",
                original.to_string_lossy(),
                self.path.to_string_lossy()
            )
        } else {
            self.path.to_string_lossy().into_owned()
        }
    }

    pub fn code(&self, side: WorkingSide) -> u8 {
        match side {
            WorkingSide::Staged if self.index == b'?' || self.conflicted() => b' ',
            WorkingSide::Staged => self.index,
            WorkingSide::Unstaged => self.worktree,
        }
    }

    pub fn default_side(&self) -> WorkingSide {
        if self.code(WorkingSide::Unstaged) != b' ' {
            WorkingSide::Unstaged
        } else {
            WorkingSide::Staged
        }
    }

    pub fn old_path(&self, side: WorkingSide) -> &OsStr {
        if matches!(self.code(side), b'R' | b'C')
            && let Some(path) = &self.original
        {
            return path;
        }
        &self.path
    }

    pub fn row(&self) -> File {
        File {
            status: if self.conflicted() {
                "U".into()
            } else {
                (self.code(self.default_side()) as char).to_string()
            },
            old_path: self.original.as_ref().unwrap_or(&self.path).clone(),
            new_path: self.path.clone(),
            old: None,
            new: None,
        }
    }

    pub fn conflicted(&self) -> bool {
        matches!(
            [self.index, self.worktree],
            [b'U', _] | [_, b'U'] | [b'A', b'A'] | [b'D', b'D']
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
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
                "-c",
                "core.fsmonitor=false",
            ]);
        cmd
    }

    fn text<const N: usize>(&self, args: [&str; N]) -> Result<String> {
        let output = run(self.command().args(args), MAX_METADATA)?;
        Ok(String::from_utf8_lossy(&output).into_owned())
    }

    pub fn is_bare(&self) -> Result<bool> {
        Ok(self.text(["rev-parse", "--is-bare-repository"])?.trim() == "true")
    }

    pub fn working_files(&self) -> Result<Vec<WorkingFile>> {
        let bytes = run(
            self.command().args([
                "status",
                "--porcelain=v1",
                "-z",
                "--untracked-files=all",
                "--renames",
                "--ignore-submodules=dirty",
            ]),
            MAX_METADATA,
        )?;
        parse_working_files(&bytes)
    }

    pub fn working_file_stamp(&self, file: &WorkingFile) -> Option<WorktreeStamp> {
        use rustix::fs::{AtFlags, statat};
        let (parent, name) = open_worktree_parent(&self.0, Path::new(&file.path)).ok()?;
        let stat = statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW).ok()?;
        Some(WorktreeStamp(stat))
    }

    pub fn working_content(
        &self,
        file: &WorkingFile,
        side: WorkingSide,
        previous: Option<&WorkingContent>,
    ) -> Result<WorkingContent> {
        ensure!(
            !file.conflicted(),
            "This file has unresolved merge conflicts"
        );
        let code = file.code(side);
        ensure!(code != b' ', "No changes in this comparison");
        let before_entry = if matches!(code, b'A' | b'?') {
            None
        } else {
            let path = file.old_path(side);
            let command = match side {
                WorkingSide::Staged => &["ls-tree", "-z", "HEAD", "--"][..],
                WorkingSide::Unstaged => &["ls-files", "--stage", "-z", "--"][..],
            };
            Some(self.path_entry(command, path, side)?)
        };
        let after_entry = if code != b'D' && side == WorkingSide::Staged {
            Some(self.path_entry(
                &["ls-files", "--stage", "-z", "--"],
                &file.path,
                WorkingSide::Unstaged,
            )?)
        } else {
            None
        };
        let limit = blob_limit(file.old_path(side), &file.path);
        let read_blob = |entry: &Entry| -> Result<Arc<[u8]>> {
            // Recheck Git's entries every poll, but reuse immutable blob bytes.
            if let Some(previous) = previous {
                for (old_entry, bytes) in [
                    (&previous.before_entry, &previous.before),
                    (&previous.after_entry, &previous.after),
                ] {
                    if old_entry.as_ref() == Some(entry)
                        && let Some(bytes) = bytes
                        && bytes.len() <= limit
                    {
                        return Ok(Arc::clone(bytes));
                    }
                }
            }
            Ok(self.blob(entry, limit)?.into())
        };
        let before = before_entry.as_ref().map(read_blob).transpose()?;
        let after = if code != b'D' && side == WorkingSide::Unstaged {
            Some(read_worktree_file(&self.0, Path::new(&file.path), limit)?.into())
        } else {
            after_entry.as_ref().map(read_blob).transpose()?
        };
        Ok(WorkingContent {
            before,
            after,
            before_entry,
            after_entry,
        })
    }

    fn path_entry(&self, command: &[&str], path: &OsStr, source: WorkingSide) -> Result<Entry> {
        let output = run(self.command().args(command).arg(path), MAX_METADATA)?;
        let mut records = output.split_terminator_nul();
        let record = records
            .next()
            .context("File revision no longer available")?;
        let separator = record
            .iter()
            .position(|&c| c == b'\t')
            .context("Invalid Git entry")?;
        ensure!(
            records.next().is_none() && &record[separator + 1..] == path.as_bytes(),
            "Expected a single Git file entry"
        );
        let metadata = std::str::from_utf8(&record[..separator])?;
        let parts: Vec<_> = metadata.split_ascii_whitespace().collect();
        let (mode, oid) = match (source, parts.as_slice()) {
            (WorkingSide::Staged, [mode, "blob", oid])
            | (WorkingSide::Unstaged, [mode, oid, "0"]) => (*mode, *oid),
            _ => bail!("Not a regular Git file revision"),
        };
        Ok(Entry {
            mode: mode.into(),
            oid: oid.into(),
        })
    }

    pub fn working_patch(
        &self,
        file: &WorkingFile,
        side: WorkingSide,
        content: Result<&WorkingContent, &str>,
    ) -> Result<String> {
        if side == WorkingSide::Staged && !file.conflicted() {
            let mut command = self.command();
            command.args([
                "diff",
                "--cached",
                "--patch",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "--no-relative",
                "--ignore-submodules=none",
                "--submodule=short",
                "-M",
                "-l1000",
                "--",
            ]);
            command.args([file.old_path(side), &file.path]);
            return Ok(decode(&run(&mut command, MAX_PATCH)?));
        }
        if file.conflicted() {
            bail!("Resolve this file’s merge conflicts before comparing its changes");
        }
        let content = content.map_err(|error| anyhow::anyhow!("{error}"))?;
        // No filters, external diff drivers, or repository config are run on
        // working-tree bytes. The disposable copies also keep both views on
        // the same content if the file changes between rendering and toggling.
        let dir = tempfile::tempdir()?;
        let name = Path::new(&file.path)
            .file_name()
            .context("Missing file name")?;
        let path = |label: &str, bytes: &Option<Arc<[u8]>>| -> Result<PathBuf> {
            let Some(bytes) = bytes else {
                return Ok(PathBuf::from("/dev/null"));
            };
            fs::create_dir(dir.path().join(label))?;
            let relative = Path::new(label).join(name);
            fs::write(dir.path().join(&relative), bytes)?;
            Ok(relative)
        };
        let before = path("before", &content.before)?;
        let after = path("after", &content.after)?;
        let output = run_diff(
            self.command()
                .current_dir(dir.path())
                .env("GIT_DIR", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .args([
                    "diff",
                    "--no-index",
                    "--no-prefix",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--no-color",
                    "--",
                ])
                .arg(before)
                .arg(after),
            MAX_PATCH,
        )?;
        Ok(decode(&output))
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
        let output = run(
            self.command().args([
                "log",
                "-z",
                "--topo-order",
                "--no-notes",
                "--no-show-signature",
                "--no-decorate",
                "--encoding=UTF-8",
                HISTORY_FORMAT,
                &format!("--skip={skip}"),
                &format!("--max-count={PAGE_SIZE}"),
                target,
                "--",
            ]),
            MAX_METADATA,
        )?;
        let mut commits = parse_history(&output)?;
        self.load_file_details(&mut commits);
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

    pub fn blob(&self, entry: &Entry, limit: usize) -> Result<Vec<u8>> {
        ensure!(
            entry.is_regular() && valid_id(&entry.oid),
            "Not a regular Git blob"
        );
        run(self.command().args(["cat-file", "blob", &entry.oid]), limit)
    }
}

const HISTORY_FORMAT: &str =
    "--format=%H%x00%P%x00%an%x00%ae%x00%aI%x00%cn%x00%ce%x00%cI%x00%s%x00%b";

fn parse_history(output: &[u8]) -> Result<Vec<Commit>> {
    let mut commits = Vec::new();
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
            file_counts: None,
            changed_paths: None,
        });
    }
    Ok(commits)
}

pub struct WorktreeStamp(rustix::fs::Stat);

impl PartialEq for WorktreeStamp {
    fn eq(&self, other: &Self) -> bool {
        let a = &self.0;
        let b = &other.0;
        (
            a.st_dev,
            a.st_ino,
            a.st_size,
            a.st_mtime,
            a.st_mtime_nsec,
            a.st_ctime,
            a.st_ctime_nsec,
        ) == (
            b.st_dev,
            b.st_ino,
            b.st_size,
            b.st_mtime,
            b.st_mtime_nsec,
            b.st_ctime,
            b.st_ctime_nsec,
        )
    }
}

fn open_worktree_parent<'a>(
    root: &Path,
    path: &'a Path,
) -> Result<(rustix::fd::OwnedFd, &'a OsStr)> {
    use rustix::fs::{Mode, OFlags, open, openat};
    let directory = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::DIRECTORY;
    let mut parent = open(root, directory, Mode::empty())?;
    let mut components = path.components().peekable();
    while let Some(component) = components.next() {
        let Component::Normal(name) = component else {
            bail!("Invalid working-tree path");
        };
        if components.peek().is_some() {
            parent = openat(&parent, name, directory, Mode::empty())?;
            continue;
        }
        return Ok((parent, name));
    }
    bail!("Missing working-tree path")
}

fn read_worktree_file(root: &Path, path: &Path, limit: usize) -> Result<Vec<u8>> {
    use rustix::fs::{Mode, OFlags, openat};
    let (parent, name) = open_worktree_parent(root, path)?;
    // Never follow links or block on a FIFO if a path was replaced after status.
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
    let file = fs::File::from(
        openat(&parent, name, flags, Mode::empty())
            .context("Could not open working-tree file without following links")?,
    );
    ensure!(
        file.metadata()?.is_file(),
        "Not a regular working-tree file"
    );
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= limit,
        "Working-tree file exceeds the viewer limit ({limit} bytes)"
    );
    Ok(bytes)
}

fn parse_working_files(bytes: &[u8]) -> Result<Vec<WorkingFile>> {
    ensure!(
        bytes.is_empty() || bytes.ends_with(b"\0"),
        "Incomplete Git status"
    );
    let mut records = bytes.split_terminator_nul();
    let mut files = Vec::new();
    while let Some(record) = records.next() {
        let [index, worktree, b' ', _, ..] = record else {
            bail!("Invalid Git status record");
        };
        let original = if [index, worktree]
            .iter()
            .any(|&&code| matches!(code, b'R' | b'C'))
        {
            let original = records
                .next()
                .filter(|p| !p.is_empty())
                .context("Git omitted the original path")?;
            Some(OsStr::from_bytes(original).to_owned())
        } else {
            None
        };
        files.push(WorkingFile {
            index: *index,
            worktree: *worktree,
            path: OsStr::from_bytes(&record[3..]).to_owned(),
            original,
        });
    }
    Ok(files)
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
    fn patches_treat_selected_filenames_as_literal_paths() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let repo = Repo(dir.path().to_owned());
        git(&repo, &["init", "--initial-branch=base", "--template="])?;
        fs::write(dir.path().join("a*.txt"), "selected file\n")?;
        fs::write(dir.path().join("also.txt"), "other file\n")?;
        git(&repo, &["add", "--", "."])?;
        let selected = repo
            .working_files()?
            .into_iter()
            .find(|file| file.path == "a*.txt")
            .unwrap();
        let content = repo.working_content(&selected, WorkingSide::Staged, None)?;
        let staged = repo.working_patch(&selected, WorkingSide::Staged, Ok(&content))?;
        git(&repo, &["commit", "-m", "Add files"])?;
        let comparison = Comparison {
            commit: repo.resolve("HEAD")?,
            parent: None,
        };
        let selected = repo
            .files(&comparison)?
            .into_iter()
            .find(|file| file.new_path == "a*.txt")
            .unwrap();
        let committed = repo.patch(&comparison, &selected)?;
        for patch in [staged, committed] {
            assert!(patch.contains("+selected file"), "{patch}");
            assert!(!patch.contains("+other file"), "{patch}");
        }
        Ok(())
    }

    #[test]
    fn working_files_distinguish_staged_unstaged_and_untracked_paths() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let repo = Repo(dir.path().to_owned());
        git(&repo, &["init", "--initial-branch=base", "--template="])?;
        fs::write(dir.path().join(".gitignore"), "node_modules/\n")?;
        fs::write(dir.path().join("package-lock.json"), "baseline")?;
        fs::write(dir.path().join("old\tname"), "preserve through rename")?;
        git(&repo, &["add", "--", "."])?;
        git(&repo, &["commit", "-m", "Baseline"])?;
        assert!(repo.working_files()?.is_empty());

        fs::write(dir.path().join("package-lock.json"), "staged")?;
        git(&repo, &["add", "--", "package-lock.json"])?;
        fs::write(dir.path().join("package-lock.json"), "also unstaged")?;
        git(&repo, &["mv", "--", "old\tname", "new\nname"])?;
        fs::create_dir(dir.path().join("node_modules"))?;
        fs::write(dir.path().join("node_modules/ignored.js"), "ignored")?;
        fs::create_dir(dir.path().join("generated"))?;
        fs::write(dir.path().join("generated/new.json"), "untracked")?;

        let index = fs::read(dir.path().join(".git/index"))?;
        let files = repo.working_files()?;
        assert_eq!(fs::read(dir.path().join(".git/index"))?, index);
        let states = files
            .iter()
            .map(|f| (f.label(), [f.index, f.worktree]))
            .collect::<Vec<_>>();
        assert_eq!(
            states,
            [
                ("old\tname → new\nname".to_owned(), *b"R "),
                ("package-lock.json".to_owned(), *b"MM"),
                ("generated/new.json".to_owned(), *b"??"),
            ]
        );
        Ok(())
    }

    #[test]
    fn working_diffs_compare_head_index_and_disk_separately() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let repo = Repo(dir.path().to_owned());
        git(&repo, &["init", "--initial-branch=base", "--template="])?;
        let name = "[a] lock\tfile.txt";
        let path = dir.path().join(name);
        fs::write(&path, "committed\n")?;
        git(&repo, &["add", "--", name])?;
        git(&repo, &["commit", "-m", "Before"])?;
        fs::write(&path, "staged\n")?;
        git(&repo, &["add", "--", name])?;
        fs::write(&path, "unstaged\n")?;
        fs::create_dir(dir.path().join("nested"))?;
        fs::write(dir.path().join("nested/new.txt"), "untracked\n")?;
        let files = repo.working_files()?;
        assert_eq!(files.len(), 2);
        let tracked = &files[0];
        let staged = repo.working_content(tracked, WorkingSide::Staged, None)?;
        assert_eq!(staged.before.as_deref(), Some(b"committed\n".as_slice()));
        assert_eq!(staged.after.as_deref(), Some(b"staged\n".as_slice()));
        let polled = repo.working_content(tracked, WorkingSide::Staged, Some(&staged))?;
        assert!(Arc::ptr_eq(
            staged.before.as_ref().unwrap(),
            polled.before.as_ref().unwrap()
        ));
        assert!(Arc::ptr_eq(
            staged.after.as_ref().unwrap(),
            polled.after.as_ref().unwrap()
        ));
        let staged_patch = repo.working_patch(tracked, WorkingSide::Staged, Err("not loaded"))?;
        assert!(staged_patch.contains("-committed\n+staged\n"));
        let unstaged = repo.working_content(tracked, WorkingSide::Unstaged, None)?;
        assert_eq!(unstaged.before.as_deref(), Some(b"staged\n".as_slice()));
        assert_eq!(unstaged.after.as_deref(), Some(b"unstaged\n".as_slice()));
        let polled = repo.working_content(tracked, WorkingSide::Unstaged, Some(&unstaged))?;
        assert!(Arc::ptr_eq(
            unstaged.before.as_ref().unwrap(),
            polled.before.as_ref().unwrap()
        ));
        assert_eq!(unstaged, polled);
        let patch = repo.working_patch(tracked, WorkingSide::Unstaged, Ok(&unstaged))?;
        assert!(patch.contains("-staged\n+unstaged\n"));
        let untracked = repo.working_content(&files[1], WorkingSide::Unstaged, None)?;
        assert!(untracked.before.is_none());
        assert!(
            repo.working_patch(&files[1], WorkingSide::Unstaged, Ok(&untracked))?
                .contains("+untracked\n")
        );

        fs::remove_file(&path)?;
        let deleted = &repo.working_files()?[0];
        let content = repo.working_content(deleted, WorkingSide::Unstaged, None)?;
        assert!(content.after.is_none());
        assert!(
            repo.working_patch(deleted, WorkingSide::Unstaged, Ok(&content))?
                .contains("-staged\n")
        );
        Ok(())
    }

    #[test]
    fn image_previews_use_the_selected_git_revisions() -> Result<()> {
        use crate::{
            image_preview::Side,
            structural::{self, View},
        };
        use image::{ExtendedColorType, ImageEncoder, codecs::ico::IcoEncoder};

        let dir = tempfile::tempdir()?;
        let repo = Repo(dir.path().to_owned());
        git(&repo, &["init", "--initial-branch=base", "--template="])?;
        let name = "icon.ICO";
        let path = dir.path().join(name);
        let write_icon = |width: u32| -> Result<()> {
            let mut bytes = Vec::new();
            IcoEncoder::new(&mut bytes).write_image(
                &vec![255; width as usize * 4],
                width,
                1,
                ExtendedColorType::Rgba8,
            )?;
            fs::write(&path, bytes)?;
            Ok(())
        };
        let assert_widths = |view, expected| {
            let View::Images(preview) = view else {
                panic!("Expected image preview");
            };
            let widths = preview.0.map(|side| match side {
                Side::Missing => None,
                Side::Image { pixels, .. } => Some(pixels.resolution()[0]),
                Side::Unavailable(reason) => panic!("{reason}"),
            });
            assert_eq!(widths, expected);
        };
        let engine = || Err("Image previews don't require Difftastic".into());

        write_icon(2)?;
        git(&repo, &["add", "--", name])?;
        git(&repo, &["commit", "-m", "Add icon"])?;
        let comparison = Comparison {
            commit: repo.resolve("HEAD")?,
            parent: None,
        };
        let file = &repo.files(&comparison)?[0];
        assert_widths(
            structural::view(engine(), &repo, &comparison, file),
            [None, Some(2)],
        );
        assert!(repo.patch(&comparison, file)?.contains("Binary files"));

        write_icon(3)?;
        git(&repo, &["add", "--", name])?;
        write_icon(4)?;
        let working_view = |side| -> Result<View> {
            let file = &repo.working_files()?[0];
            let content = repo.working_content(file, side, None)?;
            Ok(structural::working_view(
                engine(),
                &repo,
                file,
                side,
                Ok(&content),
            ))
        };
        assert_widths(working_view(WorkingSide::Staged)?, [Some(2), Some(3)]);
        assert_widths(working_view(WorkingSide::Unstaged)?, [Some(3), Some(4)]);
        fs::remove_file(&path)?;
        assert_widths(working_view(WorkingSide::Unstaged)?, [Some(3), None]);
        Ok(())
    }

    #[test]
    fn worktree_reads_stay_inside_the_repository_and_skip_nonregular_entries() -> Result<()> {
        let root = tempfile::tempdir()?;
        let outside = tempfile::tempdir()?;
        fs::write(outside.path().join("file"), "not in the repository")?;
        std::os::unix::fs::symlink(outside.path(), root.path().join("linked-directory"))?;
        std::os::unix::fs::symlink(outside.path().join("file"), root.path().join("linked-file"))?;
        assert!(
            read_worktree_file(root.path(), Path::new("linked-directory/file"), MAX_BLOB).is_err()
        );
        assert!(read_worktree_file(root.path(), Path::new("linked-file"), MAX_BLOB).is_err());
        assert!(read_worktree_file(root.path(), outside.path(), MAX_BLOB).is_err());
        assert!(read_worktree_file(root.path(), Path::new(".."), MAX_BLOB).is_err());
        Ok(())
    }

    #[test]
    fn working_status_keeps_raw_paths_and_flags_conflicts() -> Result<()> {
        let files = parse_working_files(b"UU weird\xff\0?? -literal [x]\0")?;
        assert_eq!(files[0].path.as_bytes(), b"weird\xff");
        assert!(files[0].conflicted());
        assert!(!files[1].conflicted());
        assert!(parse_working_files(b"R  target\0").is_err());
        assert!(parse_working_files(b"?? truncated").is_err());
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
        assert_eq!(
            repo.blob(file.new.as_ref().unwrap(), MAX_BLOB)?,
            after.as_bytes()
        );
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
            let old: Vec<_> = rows.iter().filter_map(|row| row.old.as_ref()).collect();
            let new: Vec<_> = rows.iter().filter_map(|row| row.new.as_ref()).collect();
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
            assert_eq!(
                crate::syntax::highlight(&file.old_path, old.iter().copied()).len(),
                old.len()
            );
            assert_eq!(
                crate::syntax::highlight(&file.new_path, new.iter().copied()).len(),
                new.len()
            );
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
        if std::env::var_os("DIFFDOG_DIFFT").is_some() {
            use crate::structural::{Engine, View, view};
            let View::Rows { rows, .. } = view(
                Engine::discover().map_err(|e| e.to_string()),
                &repo,
                &root,
                file,
            ) else {
                bail!("Expected structural rows for added file");
            };
            assert!(!rows.is_empty());
            assert!(rows.iter().all(|row| row.old.is_none() && row.changed()));
        }
        Ok(())
    }

    #[test]
    fn history_counts_files_by_status_including_renames_and_empty_commits() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let repo = Repo(dir.path().to_owned());
        git(&repo, &["init", "--initial-branch=base", "--template="])?;
        for (name, text) in [
            ("edit.txt", "one\n"),
            ("remove.txt", "two\n"),
            ("old.txt", "three\n"),
        ] {
            fs::write(dir.path().join(name), text)?;
        }
        git(&repo, &["add", "."])?;
        git(&repo, &["commit", "-m", "Root"])?;
        fs::write(dir.path().join("edit.txt"), "edited\n")?;
        fs::write(dir.path().join("new\nfile.txt"), "added\n")?;
        git(&repo, &["mv", "old.txt", "renamed.txt"])?;
        git(&repo, &["rm", "remove.txt"])?;
        git(&repo, &["add", "."])?;
        git(&repo, &["commit", "-m", "Mixed"])?;
        git(&repo, &["commit", "--allow-empty", "-m", "Empty"])?;
        let history = repo.history(&repo.resolve("HEAD")?, 0)?;
        assert_eq!(
            history
                .iter()
                .map(|commit| commit.file_counts)
                .collect::<Vec<_>>(),
            [
                Some(FileCounts::default()),
                Some(FileCounts {
                    modified: 2,
                    added: 1,
                    deleted: 1
                }),
                Some(FileCounts {
                    added: 3,
                    ..Default::default()
                }),
            ]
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
        assert_eq!(
            merge.file_counts,
            Some(FileCounts {
                added: 1,
                ..Default::default()
            })
        );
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
