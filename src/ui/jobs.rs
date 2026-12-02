use super::{
    RepoView,
    file_tree::{FileRow, group_files},
    history_preview::HistoryPreview,
    working_tree::WorkingBytes,
};
use crate::{
    git::{Commit, File, PAGE_SIZE, Ref, Repo},
    navigation::Target,
    structural::View,
};
use anyhow::Result;
use eframe::egui;

pub(super) const REFRESHING: &str = "Refreshing repository…";
pub(super) const LOADING_HISTORY: &str = "Loading history…";

pub(super) enum Loaded {
    Repository(Repo, bool, Vec<Ref>, Vec<Commit>),
    Refresh(Vec<Ref>, usize, Vec<Commit>, bool),
    History(Vec<Commit>, bool),
    Files(Vec<File>),
    Change(View),
    WorkingChange(WorkingBytes, View),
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
        while let Ok((serial, result)) = self.receiver.try_recv() {
            if serial != self.serial {
                continue;
            }
            self.pending = None;
            match result {
                Ok(Loaded::Repository(repo, has_working_tree, refs, history)) => {
                    self.repo = Some(repo);
                    self.has_working_tree = has_working_tree;
                    self.refs = refs;
                    self.more = history.len() == PAGE_SIZE;
                    self.commits = history;
                    if !self.commits.is_empty() {
                        self.choose_commit(ctx, 0, 0);
                    }
                }
                Ok(Loaded::Refresh(refs, reference, history, more)) => {
                    self.history_preview = HistoryPreview::default();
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
                    if let Some(index) = keep {
                        self.selected = Some(index);
                    } else if self.show_working_tree {
                        self.selected = (!self.commits.is_empty()).then_some(0);
                    } else if self.commits.is_empty() {
                        self.selected = None;
                        self.files.clear();
                        self.clear_diff();
                    } else {
                        self.choose_commit(ctx, 0, 0);
                    }
                }
                Ok(Loaded::History(history, append)) => {
                    self.more = history.len() == PAGE_SIZE;
                    self.commits.extend(history);
                    if !append && !self.commits.is_empty() {
                        self.choose_commit(ctx, 0, 0);
                    }
                }
                Ok(Loaded::Files(files)) => {
                    self.file_rows = group_files(&files);
                    self.files = files;
                    if let Some(index) = self.file_rows.iter().find_map(|row| match row {
                        FileRow::File { index, .. } => Some(*index),
                        FileRow::Directory { .. } => None,
                    }) {
                        self.choose_file(ctx, index);
                    }
                }
                Ok(Loaded::Change(view)) => self.view = Some(view),
                Ok(Loaded::WorkingChange(bytes, view)) => {
                    if matches!(view, View::Raw { .. }) {
                        self.show_raw = false;
                    }
                    self.working_bytes = Some(bytes);
                    self.view = Some(view);
                    if self.show_raw {
                        self.request_patch(ctx);
                    }
                }
                Ok(Loaded::Patch(patch)) => self.raw = Some(patch),
                Err(error) => self.error = Some(format!("{error:#}")),
            }
        }
    }
}
