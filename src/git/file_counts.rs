use super::{Commit, Comparison, MAX_METADATA, NullRecords, Repo, WorkingFile, run, valid_id};
use anyhow::{Context, Result, bail, ensure};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FileCounts {
    pub modified: usize,
    pub added: usize,
    pub deleted: usize,
}

impl FileCounts {
    pub fn for_working_tree(files: &[WorkingFile]) -> Self {
        let mut counts = Self::default();
        for file in files {
            // Count each status entry once, even if it has both staged and unstaged changes.
            counts.count(if file.conflicted() {
                b'U'
            } else if file.worktree == b'D' {
                b'D'
            } else if matches!(file.index, b'A' | b'C' | b'?') {
                b'A'
            } else if file.worktree == b' ' {
                file.index
            } else {
                file.worktree
            });
        }
        counts
    }

    fn count(&mut self, status: u8) {
        match status {
            b'A' | b'C' => self.added += 1,
            b'D' => self.deleted += 1,
            _ => self.modified += 1,
        }
    }
}

impl Repo {
    pub(super) fn load_file_counts(&self, commits: &mut [Commit]) {
        let ids = commits
            .iter()
            .filter(|commit| !commit.parents.is_empty())
            .map(|commit| commit.id.as_str())
            .collect::<Vec<_>>();
        let counts = self.batch_file_counts(&ids).unwrap_or_default();
        for commit in commits {
            commit.file_counts = if commit.parents.is_empty() {
                // The ordinary comparison distinguishes a true root from a shallow boundary.
                let comparison = Comparison {
                    commit: commit.id.clone(),
                    parent: None,
                };
                self.files(&comparison).ok().map(|files| {
                    let mut counts = FileCounts::default();
                    for file in files {
                        if let Some(status) = file.status.bytes().next() {
                            counts.count(status);
                        }
                    }
                    counts
                })
            } else {
                counts.get(&commit.id).copied()
            };
        }
    }

    fn batch_file_counts(&self, ids: &[&str]) -> Result<HashMap<String, FileCounts>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        ensure!(ids.iter().all(|id| valid_id(id)), "Invalid commit ID");
        let output = run(
            self.command()
                .args([
                    "log",
                    "--no-walk=unsorted",
                    "--diff-merges=first-parent",
                    "--format=%x00%H",
                    "--name-status",
                    "-z",
                    "-M",
                    "-l1000",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--no-color",
                    "--no-notes",
                    "--no-show-signature",
                    "--no-decorate",
                    "--no-relative",
                    "--ignore-submodules=none",
                ])
                .args(ids)
                .arg("--"),
            MAX_METADATA,
        )?;
        parse_counts(&output)
    }
}

fn parse_counts(output: &[u8]) -> Result<HashMap<String, FileCounts>> {
    let mut records = output.split_terminator_nul();
    let mut counts = HashMap::new();
    let mut current = None;
    while let Some(record) = records.next() {
        if record.is_empty() {
            let id = std::str::from_utf8(records.next().context("Missing commit ID")?)?;
            ensure!(valid_id(id), "Invalid commit ID");
            current = Some(
                counts
                    .entry(id.to_owned())
                    .or_insert_with(FileCounts::default),
            );
        } else {
            let code = record.strip_prefix(b"\n").unwrap_or(record);
            let [status, ..] = code else {
                bail!("Missing file status");
            };
            ensure!(
                matches!(
                    *status,
                    b'A' | b'C' | b'D' | b'M' | b'R' | b'T' | b'U' | b'X' | b'B'
                ),
                "Invalid file status"
            );
            records.next().context("Missing changed path")?;
            if matches!(*status, b'R' | b'C') {
                records.next().context("Missing destination path")?;
            }
            current
                .as_deref_mut()
                .context("File status outside a commit")?
                .count(*status);
        }
    }
    Ok(counts)
}
