use super::{
    Commit, Comparison, MAX_METADATA, NullRecords, OsStr, OsStrExt, Repo, WorkingFile, run,
    search_path, valid_id,
};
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

#[derive(Default)]
struct ChangedFiles {
    counts: FileCounts,
    paths: Vec<String>,
}

impl Repo {
    pub(super) fn load_file_details(&self, commits: &mut [Commit]) {
        let ids = commits
            .iter()
            .filter(|commit| !commit.parents.is_empty())
            .map(|commit| commit.id.as_str())
            .collect::<Vec<_>>();
        let mut changes = self.batch_file_details(&ids).unwrap_or_else(|_| {
            // One large change can exceed the output limit for a whole history page.
            // Fall back to smaller batches so other commits still get path metadata.
            ids.chunks(16)
                .flat_map(|batch| self.batch_file_details(batch).unwrap_or_default())
                .collect()
        });
        for commit in commits {
            let details = if commit.parents.is_empty() {
                // The ordinary comparison distinguishes a true root from a shallow boundary.
                let comparison = Comparison {
                    commit: commit.id.clone(),
                    parent: None,
                };
                self.files(&comparison).ok().map(|files| {
                    let mut details = ChangedFiles::default();
                    for file in files {
                        if let Some(status) = file.status.bytes().next() {
                            details.counts.count(status);
                        }
                        if file.old_path != file.new_path {
                            details.paths.push(search_path(&file.old_path));
                        }
                        details.paths.push(search_path(&file.new_path));
                    }
                    details
                })
            } else {
                changes.remove(&commit.id)
            };
            if let Some(details) = details {
                commit.file_counts = Some(details.counts);
                commit.changed_paths = Some(details.paths);
            }
        }
    }

    fn batch_file_details(&self, ids: &[&str]) -> Result<HashMap<String, ChangedFiles>> {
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
        parse_file_details(&output)
    }
}

fn parse_file_details(output: &[u8]) -> Result<HashMap<String, ChangedFiles>> {
    let mut records = output.split_terminator_nul();
    let mut changes = HashMap::new();
    let mut current = None;
    while let Some(record) = records.next() {
        if record.is_empty() {
            let id = std::str::from_utf8(records.next().context("Missing commit ID")?)?;
            ensure!(valid_id(id), "Invalid commit ID");
            current = Some(
                changes
                    .entry(id.to_owned())
                    .or_insert_with(ChangedFiles::default),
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
            let details = current
                .as_deref_mut()
                .context("File status outside a commit")?;
            let path = records.next().context("Missing changed path")?;
            details.paths.push(search_path(OsStr::from_bytes(path)));
            if matches!(*status, b'R' | b'C') {
                let new = records.next().context("Missing destination path")?;
                details.paths.push(search_path(OsStr::from_bytes(new)));
            }
            details.counts.count(*status);
        }
    }
    Ok(changes)
}
