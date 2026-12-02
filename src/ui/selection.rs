use super::{RepoView, jobs::Loaded};
use crate::{
    git::{Comparison, Repo, WorkingFile, WorkingSide},
    structural,
};
use eframe::egui;

impl RepoView {
    pub(super) fn choose_commit(&mut self, ctx: &egui::Context, index: usize, parent: usize) {
        self.selected = Some(index);
        self.parent = parent;
        self.files.clear();
        self.clear_diff();
        let Some((repo, comparison)) = self.comparison() else {
            return;
        };
        self.work(ctx, "Loading changed files…", move || {
            Ok(Loaded::Files(repo.files(&comparison)?))
        });
    }

    pub(super) fn choose_file(&mut self, ctx: &egui::Context, index: usize) {
        if self.show_working_tree {
            let side = self
                .working_file(index)
                .map_or(WorkingSide::Unstaged, WorkingFile::default_side);
            self.choose_working_file(ctx, index, side, None);
            return;
        }
        let Some((repo, comparison)) = self.comparison() else {
            return;
        };
        self.clear_diff();
        self.file = Some(index);
        let file = self.files[index].clone();
        let engine = self.engine.clone();
        self.work(ctx, "Comparing revisions…", move || {
            Ok(Loaded::Change(structural::view(
                engine,
                &repo,
                &comparison,
                &file,
            )))
        });
    }

    pub(super) fn clear_diff(&mut self) {
        self.file = None;
        self.view = None;
        self.raw = None;
        self.working_bytes = None;
        self.show_raw = false;
        self.show_all = false;
        self.jump = None;
        self.active_change = None;
        self.layout = None;
    }

    pub(super) fn comparison(&self) -> Option<(Repo, Comparison)> {
        let repo = self.repo.clone()?;
        let commit = self.commits.get(self.selected?)?;
        Some((
            repo,
            Comparison {
                commit: commit.id.clone(),
                parent: commit.parents.get(self.parent).cloned(),
            },
        ))
    }

    pub(super) fn request_patch(&mut self, ctx: &egui::Context) {
        if self.raw.is_some() {
            return;
        }
        if let Some(selection) = self.working_selection() {
            let (Some(repo), Some(bytes)) = (self.repo.clone(), self.working_bytes.clone()) else {
                return;
            };
            self.work(ctx, "Loading Git patch…", move || {
                Ok(Loaded::Patch(repo.working_patch(
                    &selection.file,
                    selection.side,
                    bytes.as_deref().map_err(String::as_str),
                )))
            });
            return;
        }
        let Some(file) = self.file.map(|index| self.files[index].clone()) else {
            return;
        };
        let Some((repo, comparison)) = self.comparison() else {
            return;
        };
        self.work(ctx, "Loading Git patch…", move || {
            Ok(Loaded::Patch(repo.patch(&comparison, &file)))
        });
    }

    pub(super) fn select_history_commit(&mut self, ctx: &egui::Context, index: usize) {
        let was_working = std::mem::take(&mut self.show_working_tree);
        if was_working || self.selected != Some(index) {
            let parent = if self.selected == Some(index) {
                self.parent
            } else {
                0
            };
            self.choose_commit(ctx, index, parent);
        }
    }
}
