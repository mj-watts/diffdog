use super::{
    RepoView,
    jobs::{LOADING_HISTORY, Loaded, REFRESHING},
    session::Selection,
    working_tree::{WorkingBytes, WorkingSelection},
};
use crate::{
    git::{PAGE_SIZE, Ref, Repo, WorkingFile, WorktreeStamp},
    navigation::Target,
};
use anyhow::Result;
use eframe::egui;
use std::{
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};

const CHECK_INTERVAL: Duration = Duration::from_secs(2);
const BACKGROUND_CHECK_INTERVAL: Duration = Duration::from_secs(6);

pub(super) struct Snapshot {
    refs: Result<Vec<Ref>>,
    working_files: Option<Result<WorkingSnapshot>>,
    working_preview: Option<(WorkingSelection, WorkingBytes)>,
}

struct WorkingSnapshot {
    files: Vec<WorkingFile>,
    stamps: Vec<Option<WorktreeStamp>>,
}

impl RepoView {
    pub(super) fn open(&mut self, ctx: &egui::Context, directory: PathBuf) {
        self.open_restoring(ctx, directory, None);
    }

    pub(super) fn open_restoring(
        &mut self,
        ctx: &egui::Context,
        directory: PathBuf,
        selection: Option<Selection>,
    ) {
        self.repo = None;
        self.local_file_action = None;
        self.refs.clear();
        self.has_working_tree = false;
        self.show_working_tree = false;
        self.current = Default::default();
        self.file_search = Default::default();
        self.working_files = None;
        self.working_counts = None;
        self.working_stamps = None;
        self.repo_changes_detected = false;
        self.attention = Default::default();
        self.snapshot = None;
        self.next_check = None;
        self.commits.clear();
        self.keyboard = Some(Target::Open);
        self.reference_cursor = None;
        self.remembered_files.clear();
        self.startup_selection = selection.clone();
        self.remembered_working_file = None;
        self.reference = 0;
        self.more = false;
        self.selected = None;
        self.set_files(Vec::new());
        self.summary = Default::default();
        self.clear_diff();
        self.work(ctx, "Opening repository…", move || {
            let repo = Repo::open(&directory)?;
            let has_working_tree = !repo.is_bare()?;
            let refs = repo.refs()?;
            let reference = refreshed_ref(
                &refs,
                selection
                    .as_ref()
                    .and_then(|saved| saved.reference.as_deref()),
            );
            let commit = selection.as_ref().and_then(|saved| {
                saved
                    .comparison
                    .as_ref()
                    .map(|comparison| comparison.commit.as_str())
            });
            let depth = selection
                .as_ref()
                .map_or(0, |saved| saved.history_depth.min(PAGE_SIZE * 256));
            let (history, more) =
                history_to_selection(&repo, &refs[reference].target, commit, depth)?;
            Ok(Loaded::Repository(
                repo,
                has_working_tree,
                refs,
                reference,
                history,
                more,
            ))
        });
    }

    pub(super) fn refresh(&mut self, ctx: &egui::Context) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        self.snapshot = None;
        self.next_check = None;
        self.reload_history(ctx, repo, None);
    }

    fn reload_history(&mut self, ctx: &egui::Context, repo: Repo, refs: Option<Vec<Ref>>) {
        let reference = (self.reference != 0).then(|| self.refs[self.reference].name.clone());
        let selected = self.selected.map(|i| self.commits[i].id.clone());
        let previously_loaded = self.commits.len();
        self.work(ctx, REFRESHING, move || {
            let refs = match refs {
                Some(refs) => refs,
                None => repo.refs()?,
            };
            let reference = refreshed_ref(&refs, reference.as_deref());
            let (history, more) = history_to_selection(
                &repo,
                &refs[reference].target,
                selected.as_deref(),
                previously_loaded,
            )?;
            Ok(Loaded::Refresh(refs, reference, history, more))
        });
    }

    pub(super) fn check_repository(&mut self, ctx: &egui::Context, active: bool) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let foreground = active && super::shell::window_focused(ctx);
        let interval = if foreground {
            CHECK_INTERVAL
        } else {
            BACKGROUND_CHECK_INTERVAL
        };
        // Apply updates only between user-driven jobs, with no open ref menu
        // whose cursor or choices could move underneath the user.
        if self.pending.is_some() || (foreground && egui::Popup::is_any_open(ctx)) {
            return;
        }
        if let Some(receiver) = &self.snapshot {
            match receiver.try_recv() {
                Ok(snapshot) => {
                    self.snapshot = None;
                    // Leave a gap after an expensive scan instead of immediately
                    // starting another one on a very large working tree.
                    if let Some(next) = &mut self.next_check {
                        *next = Instant::now() + interval;
                    }
                    if let Ok(refs) = snapshot.refs
                        && refs != self.refs
                    {
                        let current = &self.refs[self.reference];
                        let name = (self.reference != 0).then_some(current.name.as_str());
                        let reference = refreshed_ref(&refs, name);
                        if refs[reference].target != current.target {
                            // Apply the file state on the next scan once history has caught up.
                            self.next_check = None;
                            self.reload_history(ctx, repo, Some(refs));
                            return;
                        }
                        self.repo_changes_detected = true;
                        self.refs = refs;
                        self.reference = reference;
                    }
                    self.accept_working_snapshot(
                        ctx,
                        snapshot.working_files,
                        snapshot.working_preview,
                    );
                    if self.pending.is_some() {
                        return;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => self.snapshot = None,
            }
        }
        let now = Instant::now();
        if let Some(next) = self.next_check
            && let Some(wait) = next.checked_duration_since(now)
            && !wait.is_zero()
        {
            ctx.request_repaint_after(wait);
            return;
        }
        self.next_check = Some(now + interval);
        let (sender, receiver) = mpsc::channel();
        self.snapshot = Some(receiver);
        let has_working_tree = self.has_working_tree;
        let watched = if foreground {
            self.working_selection().map(|selection| {
                let previous = self
                    .working_bytes
                    .as_ref()
                    .and_then(|bytes| bytes.as_ref().ok())
                    .cloned();
                (selection, previous)
            })
        } else {
            None
        };
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let refs = repo.refs();
            let working_files = has_working_tree.then(|| {
                let files = repo.working_files()?;
                let stamps = files
                    .iter()
                    .map(|file| repo.working_file_stamp(file))
                    .collect();
                Ok(WorkingSnapshot { files, stamps })
            });
            let working_preview = watched.and_then(|(selection, previous)| {
                let status = working_files.as_ref()?.as_ref().ok()?;
                status.files.contains(&selection.file).then(|| {
                    let bytes = selection.read(&repo, previous.as_deref());
                    (selection, bytes)
                })
            });
            if sender
                .send(Snapshot {
                    refs,
                    working_files,
                    working_preview,
                })
                .is_ok()
            {
                ctx.request_repaint();
            }
        });
    }

    fn accept_working_snapshot(
        &mut self,
        ctx: &egui::Context,
        status: Option<Result<WorkingSnapshot>>,
        preview: Option<(WorkingSelection, WorkingBytes)>,
    ) {
        let status = status.map(|result| {
            result.map(|WorkingSnapshot { files, stamps }| {
                if let Some(old) = &self.working_stamps {
                    self.repo_changes_detected |= *old != stamps
                        || self
                            .working_files
                            .as_ref()
                            .and_then(|files| files.as_ref().ok())
                            .is_some_and(|old| *old != files);
                }
                self.working_stamps = Some(stamps);
                files
            })
        });
        if let Some((selection, bytes)) = &preview
            && self.working_selection().as_ref() == Some(selection)
            && let (Some(Ok(old)), Ok(new)) = (&self.working_bytes, bytes)
        {
            self.repo_changes_detected |= old != new;
        }
        self.apply_working_snapshot(ctx, status, preview);
    }

    pub(super) fn history(&mut self, ctx: &egui::Context, reference: usize, append: bool) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let target = self.refs[reference].target.clone();
        let skip = if append { self.commits.len() } else { 0 };
        self.reference = reference;
        if !append {
            self.show_working_tree = false;
            self.current.active = false;
            self.commits.clear();
            self.selected = None;
            self.set_files(Vec::new());
            self.clear_diff();
        }
        self.work(ctx, LOADING_HISTORY, move || {
            Ok(Loaded::History(repo.history(&target, skip)?, append))
        });
    }
}

fn history_to_selection(
    repo: &Repo,
    target: &str,
    selected: Option<&str>,
    depth: usize,
) -> Result<(Vec<crate::git::Commit>, bool)> {
    let mut history = repo.history(target, 0)?;
    let mut more = history.len() == PAGE_SIZE;
    // Leave one page of headroom for new commits without traversing all of a rewritten history.
    while more
        && history.len() <= depth
        && selected.is_some_and(|id| !history.iter().any(|commit| commit.id == id))
    {
        let page = repo.history(target, history.len())?;
        more = page.len() == PAGE_SIZE;
        history.extend(page);
    }
    Ok((history, more))
}

fn refreshed_ref(refs: &[Ref], reference: Option<&str>) -> usize {
    reference
        .and_then(|name| refs.iter().position(|r| r.name == name))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests;
