use super::{
    RepoView,
    history_preview::HistoryPreview,
    jobs::{LOADING_HISTORY, Loaded, REFRESHING},
    working_tree::{WorkingBytes, WorkingSelection},
};
use crate::{
    git::{PAGE_SIZE, Ref, Repo, WorkingFile},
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
    working_files: Option<Result<Vec<WorkingFile>>>,
    working_preview: Option<(WorkingSelection, WorkingBytes)>,
}

impl RepoView {
    pub(super) fn open(&mut self, ctx: &egui::Context, directory: PathBuf) {
        self.repo = None;
        self.refs.clear();
        self.has_working_tree = false;
        self.show_working_tree = false;
        self.working_files = None;
        self.snapshot = None;
        self.next_check = None;
        self.commits.clear();
        self.history_preview = HistoryPreview::default();
        self.keyboard = Some(Target::Open);
        self.reference_cursor = None;
        self.visible_file_rows = 0..0;
        self.reference = 0;
        self.more = false;
        self.selected = None;
        self.files.clear();
        self.clear_diff();
        self.work(ctx, "Opening repository…", move || {
            let repo = Repo::open(&directory)?;
            let has_working_tree = !repo.is_bare()?;
            let refs = repo.refs()?;
            let history = repo.history(&refs[0].target, 0)?;
            Ok(Loaded::Repository(repo, has_working_tree, refs, history))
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
            let selected = selected.as_deref();
            let target = &refs[reference].target;
            let mut history = repo.history(target, 0)?;
            let mut more = history.len() == PAGE_SIZE;
            // Try to keep a commit the user selected on an older page without
            // traversing all of a rewritten history to find it.
            while more
                && history.len() <= previously_loaded
                && selected.is_some_and(|id| !history.iter().any(|c| c.id == id))
            {
                let page = repo.history(target, history.len())?;
                more = page.len() == PAGE_SIZE;
                history.extend(page);
            }
            Ok(Loaded::Refresh(refs, reference, history, more))
        });
    }

    pub(super) fn check_repository(&mut self, ctx: &egui::Context, active: bool) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let interval = if active {
            CHECK_INTERVAL
        } else {
            BACKGROUND_CHECK_INTERVAL
        };
        let focused = ctx.input(|i| i.focused);
        if !focused {
            self.next_check = None;
        }
        // Apply updates only between user-driven jobs, with no open ref menu
        // whose cursor or choices could move underneath the user.
        if self.pending.is_some() || (active && egui::Popup::is_any_open(ctx)) {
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
                        self.refs = refs;
                        self.reference = reference;
                    }
                    self.apply_working_snapshot(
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
        if !focused {
            return;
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
        let watched = if active {
            self.working_selection()
        } else {
            None
        };
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let refs = repo.refs();
            let working_files = has_working_tree.then(|| repo.working_files());
            let working_preview = watched.and_then(|selection| {
                let files = working_files.as_ref()?.as_ref().ok()?;
                files.contains(&selection.file).then(|| {
                    let bytes = selection.read(&repo);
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

    pub(super) fn history(&mut self, ctx: &egui::Context, reference: usize, append: bool) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let target = self.refs[reference].target.clone();
        let skip = if append { self.commits.len() } else { 0 };
        self.reference = reference;
        if !append {
            self.show_working_tree = false;
            self.commits.clear();
            self.selected = None;
            self.files.clear();
            self.clear_diff();
        }
        self.work(ctx, LOADING_HISTORY, move || {
            Ok(Loaded::History(repo.history(&target, skip)?, append))
        });
    }
}

fn refreshed_ref(refs: &[Ref], reference: Option<&str>) -> usize {
    reference
        .and_then(|name| refs.iter().position(|r| r.name == name))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests;
