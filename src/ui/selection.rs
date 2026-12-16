use super::{RepoView, file_tree::FileRow, jobs::Loaded};
use crate::{
    git::{Comparison, File, Repo, WorkingFile, WorkingSide},
    structural,
};
use eframe::egui;
use std::path::Path;

impl RepoView {
    pub(super) fn choose_commit(&mut self, ctx: &egui::Context, index: usize, parent: usize) {
        self.selected = Some(index);
        self.parent = parent;
        self.set_files(Vec::new());
        self.clear_diff();
        let Some((repo, comparison)) = self.comparison() else {
            return;
        };
        self.work(ctx, "Loading changed files…", move || {
            Ok(Loaded::Files(repo.files(&comparison)?))
        });
    }

    pub(super) fn load_commit_files(&mut self, ctx: &egui::Context, files: Vec<File>) {
        self.set_files(files);
        let Some((repo, comparison)) = self.comparison() else {
            return;
        };
        if let Some(path) = self.remembered_files.get(&comparison)
            && let Some(index) = self.files.iter().position(|file| file.new_path == *path)
            && self.file_matches_search(index)
        {
            self.expand_file_parents(index);
            self.open_commit_file(ctx, repo, comparison, index);
            self.reveal_selected_file = true;
            return;
        }
        let first = self.visible_file_rows().find_map(|row| match row {
            FileRow::File { index, .. } => Some(*index),
            _ => None,
        });
        if let Some(index) = first {
            self.open_commit_file(ctx, repo, comparison, index);
        }
    }

    pub(super) fn expand_file_parents(&mut self, index: usize) {
        for parent in Path::new(&self.files[index].new_path).ancestors().skip(1) {
            self.collapsed_dirs.remove(parent);
        }
    }

    pub(super) fn choose_file(&mut self, ctx: &egui::Context, index: usize) {
        if self.current.active {
            if self.file != Some(index) {
                self.open_current_file(ctx, index);
            }
            return;
        }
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
        self.remembered_files
            .insert(comparison.clone(), self.files[index].new_path.clone());
        if self.file != Some(index) {
            self.open_commit_file(ctx, repo, comparison, index);
        }
    }

    fn open_commit_file(
        &mut self,
        ctx: &egui::Context,
        repo: Repo,
        comparison: Comparison,
        index: usize,
    ) {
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
        self.reveal_selected_file = false;
        self.view = None;
        self.raw = None;
        self.summary.clear_selection();
        self.current.reset_preview();
        self.working_bytes = None;
        self.show_raw = false;
        self.show_all = false;
        self.jump = None;
        self.diff_scroll_steps = 0;
        self.active_change = None;
        self.layout = None;
        self.diff_selection = None;
        self.syntax = Default::default();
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
        if self.raw.is_none()
            && let Some(load) = self.patch_loader()
        {
            self.work(ctx, "Loading Git patch…", move || {
                Ok(Loaded::Patch(load()))
            });
        }
    }

    pub(super) fn patch_loader(
        &self,
    ) -> Option<Box<dyn FnOnce() -> anyhow::Result<String> + Send>> {
        if self.show_working_tree {
            let selection = self.working_selection()?;
            let repo = self.repo.clone()?;
            let bytes = self.working_bytes.clone()?;
            return Some(Box::new(move || {
                repo.working_patch(
                    &selection.file,
                    selection.side,
                    bytes.as_deref().map_err(String::as_str),
                )
            }));
        }
        let file = self.files.get(self.file?)?.clone();
        let (repo, comparison) = self.comparison()?;
        Some(Box::new(move || repo.patch(&comparison, &file)))
    }

    pub(super) fn select_history_commit(&mut self, ctx: &egui::Context, index: usize) {
        let was_working = std::mem::take(&mut self.show_working_tree);
        let was_current = std::mem::take(&mut self.current.active);
        if was_working || was_current || self.selected != Some(index) {
            let parent = if self.selected == Some(index) {
                self.parent
            } else {
                0
            };
            self.choose_commit(ctx, index, parent);
        }
    }
}
