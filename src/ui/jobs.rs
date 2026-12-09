use super::{RepoView, current, working_tree::WorkingBytes};
use crate::{
    git::{Commit, File, PAGE_SIZE, Ref, Repo},
    navigation::Target,
    structural::View,
};
use anyhow::Result;
use eframe::egui;

pub(super) const REFRESHING: &str = "Refreshing repository…";
pub(super) const LOADING_HISTORY: &str = "Loading history…";
pub(super) const UPDATING_WORKING_DIFF: &str = "Updating working diff…";

pub(super) enum Loaded {
    Repository(Repo, bool, Vec<Ref>, usize, Vec<Commit>, bool),
    Refresh(Vec<Ref>, usize, Vec<Commit>, bool),
    History(Vec<Commit>, bool),
    Files(Vec<File>),
    CurrentFiles(Vec<File>),
    CurrentFile(Result<current::Preview>),
    FileHistory(Result<Vec<Commit>>),
    Change(View),
    WorkingChange(WorkingBytes, View, Option<Result<String>>),
    Patch(Result<String>),
}

impl RepoView {
    pub(super) fn work(
        &mut self,
        ctx: &egui::Context,
        label: &'static str,
        task: impl FnOnce() -> Result<Loaded> + Send + 'static,
    ) {
        self.serial += 1;
        let serial = self.serial;
        self.pending = Some(label);
        self.error = None;
        let tx = self.sender.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = task();
            let _ = tx.send((serial, result));
            ctx.request_repaint();
        });
    }

    pub(super) fn receive(&mut self, ctx: &egui::Context) {
        if let Some(action) = &self.local_file_action {
            match action.try_recv() {
                Ok(result) => {
                    self.local_file_action = None;
                    if let Err(error) = result {
                        self.error = Some(format!("{error:#}"));
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.local_file_action = None,
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        while let Ok((serial, result)) = self.receiver.try_recv() {
            if serial != self.serial {
                continue;
            }
            self.pending = None;
            match result {
                Ok(Loaded::Repository(repo, has_working_tree, refs, reference, history, more)) => {
                    self.repo = Some(repo);
                    self.has_working_tree = has_working_tree;
                    self.refs = refs;
                    self.reference = reference;
                    self.more = more;
                    self.commits = history;
                    self.restore_selection(ctx);
                }
                Ok(Loaded::Refresh(refs, reference, history, more)) => {
                    self.repo_changes_detected |= refs != self.refs;
                    let selection = self.selected.map(|i| &self.commits[i]);
                    let keep = selection.and_then(|old| {
                        history
                            .iter()
                            .position(|c| c.id == old.id && c.parents == old.parents)
                    });
                    if let Some(Target::Commit(index)) = self.keyboard {
                        self.keyboard = self
                            .commits
                            .get(index)
                            .and_then(|old| history.iter().position(|c| c.id == old.id))
                            .map(Target::Commit)
                            .or(Some(Target::Reference));
                    }
                    self.refs = refs;
                    self.reference = reference;
                    self.commits = history;
                    self.more = more;
                    self.refresh_history_search();
                    if self.current.active {
                        self.selected = keep.or_else(|| (!self.commits.is_empty()).then_some(0));
                        if keep.is_none() {
                            self.parent = 0;
                        }
                        self.reload_current_files(ctx);
                    } else if let Some(index) = keep {
                        self.selected = Some(index);
                    } else if self.show_working_tree {
                        self.selected = (!self.commits.is_empty()).then_some(0);
                    } else if self.commits.is_empty() {
                        self.selected = None;
                        self.set_files(Vec::new());
                        self.clear_diff();
                    } else {
                        self.choose_commit(ctx, 0, 0);
                    }
                }
                Ok(Loaded::History(history, append)) => {
                    self.more = history.len() == PAGE_SIZE;
                    self.commits.extend(history);
                    self.refresh_history_search();
                    if !append && !self.commits.is_empty() {
                        self.choose_commit(ctx, 0, 0);
                    }
                }
                Ok(Loaded::Files(files)) => self.load_commit_files(ctx, files),
                Ok(Loaded::CurrentFiles(files)) => self.load_current_files(ctx, files),
                Ok(Loaded::CurrentFile(preview)) => self.current.preview = Some(preview),
                Ok(Loaded::FileHistory(history)) => self.current.history = Some(history),
                Ok(Loaded::Change(view)) => self.view = Some(view),
                Ok(Loaded::WorkingChange(bytes, view, patch)) => {
                    if matches!(view, View::Raw { .. }) {
                        self.show_raw = false;
                    }
                    self.working_bytes = Some(bytes);
                    self.view = Some(view);
                    self.raw = patch;
                    self.summary.clear_selection();
                    self.layout = None;
                    self.diff_selection = None;
                    self.syntax = Default::default();
                    self.jump = None;
                    self.active_change = None;
                }
                Ok(Loaded::Patch(patch)) => self.raw = Some(patch),
                Err(error) => self.error = Some(format!("{error:#}")),
            }
        }
    }
}
