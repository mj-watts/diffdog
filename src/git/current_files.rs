use super::*;
use std::collections::HashSet;

impl Repo {
    /// List the checkout, not the selected history ref. Keep raw path bytes for opening files.
    pub fn current_files(&self) -> Result<Vec<File>> {
        let list = |args: &[&str]| {
            run(
                self.command().args(["ls-files", "-z"]).args(args),
                MAX_METADATA,
            )
        };
        let entries = list(&["--cached", "--others", "--exclude-standard"])?;
        let deleted = list(&["--deleted"])?;
        let deleted: HashSet<_> = deleted.split_terminator_nul().collect();
        let mut seen = HashSet::new();
        Ok(entries
            .split_terminator_nul()
            .filter(|path| !path.is_empty() && !deleted.contains(path) && seen.insert(*path))
            .map(|path| {
                let path = OsStr::from_bytes(path).to_owned();
                File {
                    status: String::new(),
                    old_path: path.clone(),
                    new_path: path,
                    old: None,
                    new: None,
                }
            })
            .collect())
    }

    pub fn current_file_bytes(&self, path: &OsStr) -> Result<Vec<u8>> {
        read_worktree_file(&self.0, Path::new(path), blob_limit(path, path))
    }

    pub fn file_history(&self, path: &OsStr, limit: usize) -> Result<Vec<Commit>> {
        // HEAD can be unborn in a new checkout. Don't use a selected branch or tag.
        let Ok(head) = self.resolve("HEAD") else {
            return Ok(Vec::new());
        };
        let output = run(
            self.command()
                .args([
                    "log",
                    "-z",
                    "--follow",
                    "--find-renames",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--no-relative",
                    "--no-notes",
                    "--no-show-signature",
                    "--no-decorate",
                    "--encoding=UTF-8",
                    HISTORY_FORMAT,
                    &format!("--max-count={limit}"),
                    &head,
                    "--",
                ])
                .arg(path),
            MAX_METADATA,
        )?;
        parse_history(&output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(repo: &Repo, args: &[&str]) -> Result<()> {
        run(repo.command().args(args), MAX_METADATA)?;
        Ok(())
    }

    #[test]
    fn current_files_list_disk_paths_and_read_unstaged_bytes() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let repo = Repo(temp.path().to_owned());
        git(&repo, &["init", "-q"])?;
        fs::write(temp.path().join(".gitignore"), "*.log\n")?;
        fs::write(temp.path().join("tracked.log"), "staged")?;
        fs::write(temp.path().join("gone.txt"), "staged then deleted")?;
        git(&repo, &["add", ".gitignore", "gone.txt"])?;
        git(&repo, &["add", "-f", "tracked.log"])?;
        fs::write(temp.path().join("tracked.log"), "on disk")?;
        fs::write(temp.path().join("ignored.log"), "ignored")?;
        fs::remove_file(temp.path().join("gone.txt"))?;
        let literal = OsStr::new("path [*]\nliteral.txt");
        fs::write(temp.path().join(literal), "untracked")?;
        std::os::unix::fs::symlink("tracked.log", temp.path().join("link"))?;
        let paths: HashSet<_> = repo
            .current_files()?
            .into_iter()
            .map(|file| file.new_path)
            .collect();
        assert_eq!(
            paths,
            [
                OsStr::new(".gitignore"),
                OsStr::new("tracked.log"),
                OsStr::new("link"),
                literal
            ]
            .map(OsStr::to_owned)
            .into()
        );
        assert_eq!(
            repo.current_file_bytes(OsStr::new("tracked.log"))?,
            b"on disk"
        );
        assert_eq!(repo.current_file_bytes(literal)?, b"untracked");
        assert!(repo.current_file_bytes(OsStr::new("link")).is_err());
        assert!(repo.file_history(literal, PAGE_SIZE)?.is_empty());
        Ok(())
    }

    #[test]
    fn file_history_matches_literal_path_and_follows_renames() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let repo = Repo(temp.path().to_owned());
        git(&repo, &["init", "-q"])?;
        let commit = |message: &str| {
            git(
                &repo,
                &[
                    "-c",
                    "user.name=Tester",
                    "-c",
                    "user.email=test@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "-qm",
                    message,
                ],
            )
        };
        fs::write(temp.path().join("old.md"), "# Hello\n")?;
        git(&repo, &["add", "old.md"])?;
        commit("Add old file")?;
        git(&repo, &["mv", "old.md", "new[doc].md"])?;
        commit("Rename file")?;
        fs::write(temp.path().join("newd.md"), "unrelated")?;
        git(&repo, &["add", "newd.md"])?;
        commit("Change another file")?;
        let path = OsStr::new("new[doc].md");
        let commits = repo.file_history(path, 10)?;
        assert_eq!(
            commits
                .iter()
                .map(|commit| commit.subject.as_str())
                .collect::<Vec<_>>(),
            ["Rename file", "Add old file"]
        );
        assert_eq!(repo.file_history(path, 1)?.len(), 1);
        let head = repo.resolve("HEAD")?;
        let history = repo.history(&head, 0)?;
        assert_eq!(
            history[0].changed_paths.as_deref(),
            Some(["newd.md".to_owned()].as_slice())
        );
        assert_eq!(
            history[1].changed_paths.as_deref(),
            Some(["old.md".to_owned(), "new[doc].md".to_owned()].as_slice())
        );
        assert_eq!(
            history[2].changed_paths.as_deref(),
            Some(["old.md".to_owned()].as_slice())
        );
        Ok(())
    }
}
