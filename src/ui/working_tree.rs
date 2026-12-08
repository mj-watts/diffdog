use super::{
    RepoView,
    file_tree::{FileRow, file_status},
    jobs::{LOADING_HISTORY, Loaded, UPDATING_WORKING_DIFF},
};
use crate::{
    git::{FileCounts, Repo, WorkingContent, WorkingFile, WorkingSide},
    navigation::Target,
    structural,
};
use anyhow::Result;
use eframe::egui;
use std::sync::Arc;

pub(super) type WorkingBytes = Result<Arc<WorkingContent>, String>;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct WorkingSelection {
    pub(super) file: WorkingFile,
    pub(super) side: WorkingSide,
}

impl WorkingSelection {
    pub(super) fn read(&self, repo: &Repo, previous: Option<&WorkingContent>) -> WorkingBytes {
        repo.working_content(&self.file, self.side, previous)
            .map(Arc::new)
            .map_err(|error| format!("{error:#}"))
    }
}

impl RepoView {
    pub(super) fn working_file(&self, index: usize) -> Option<&WorkingFile> {
        self.working_files.as_ref()?.as_ref().ok()?.get(index)
    }

    pub(super) fn working_selection(&self) -> Option<WorkingSelection> {
        if !self.show_working_tree {
            return None;
        }
        Some(WorkingSelection {
            file: self.working_file(self.file?)?.clone(),
            side: self.working_side,
        })
    }

    pub(super) fn select_working_tree(&mut self, ctx: &egui::Context) {
        if self.show_working_tree || self.pending == Some(LOADING_HISTORY) {
            return;
        }
        self.show_working_tree = true;
        self.current.active = false;
        // Discard pending results for the previous commit's panes.
        self.serial += 1;
        self.pending = None;
        self.error = None;
        self.set_files(Vec::new());
        self.clear_diff();
        self.next_check = None;
        let previous = self
            .working_files
            .as_ref()
            .and_then(|files| files.as_ref().ok())
            .and_then(|files| self.remembered_working_selection(files));
        let restoring = previous.is_some();
        self.rebuild_working_files(ctx, previous, None);
        if restoring && let Some(index) = self.file {
            self.expand_file_parents(index);
            self.reveal_selected_file = true;
        }
    }

    fn remembered_working_selection(&self, files: &[WorkingFile]) -> Option<WorkingSelection> {
        let (path, side) = self.remembered_working_file.as_ref()?;
        let file = files
            .iter()
            .find(|file| &file.path == path && file.code(*side) != b' ')
            .or_else(|| files.iter().find(|file| &file.path == path))?;
        Some(WorkingSelection {
            file: file.clone(),
            side: *side,
        })
    }

    pub(super) fn apply_working_snapshot(
        &mut self,
        ctx: &egui::Context,
        status: Option<Result<Vec<WorkingFile>>>,
        preview: Option<(WorkingSelection, WorkingBytes)>,
    ) {
        let mut previous = self.working_selection();
        let mut restored = false;
        if self.show_working_tree
            && previous.is_none()
            && let Some(Ok(files)) = &status
        {
            previous = self.remembered_working_selection(files);
            restored = previous.is_some();
        }
        let changed = match (&self.working_files, &status) {
            (Some(Ok(old)), Some(Ok(new))) => old != new,
            (None, None) | (Some(Err(_)), Some(Err(_))) => false,
            _ => true,
        };
        if changed {
            self.working_counts = match &status {
                Some(Ok(files)) => Some(FileCounts::for_working_tree(files)),
                _ => None,
            };
        }
        self.working_files = status;
        if !self.show_working_tree {
            return;
        }
        if changed || restored {
            self.rebuild_working_files(ctx, previous, preview);
            if restored && let Some(index) = self.file {
                self.expand_file_parents(index);
                self.reveal_selected_file = true;
            }
        } else if let Some((selection, bytes)) = preview
            && Some(&selection) == previous.as_ref()
        {
            self.update_working_diff(ctx, selection, bytes);
        }
    }

    fn rebuild_working_files(
        &mut self,
        ctx: &egui::Context,
        previous: Option<WorkingSelection>,
        preview: Option<(WorkingSelection, WorkingBytes)>,
    ) {
        let focused = if let Some(Target::File(index)) = self.keyboard {
            self.files.get(index).map(|file| file.new_path.clone())
        } else {
            None
        };
        let files = self
            .working_files
            .as_ref()
            .and_then(|result| result.as_ref().ok())
            .map_or_else(Vec::new, |files| {
                files.iter().map(WorkingFile::row).collect()
            });
        self.set_files(files);
        let kept = previous.as_ref().and_then(|old| {
            let files = self.working_files.as_ref()?.as_ref().ok()?;
            files
                .iter()
                .position(|file| file == &old.file)
                .or_else(|| {
                    files
                        .iter()
                        .position(|file| file.path == old.file.path && file.code(old.side) != b' ')
                })
                .or_else(|| files.iter().position(|file| file.path == old.file.path))
        });
        let index = kept.or_else(|| {
            self.file_rows.iter().find_map(|row| match row {
                FileRow::File { index, .. } => Some(*index),
                _ => None,
            })
        });
        if let Some(path) = focused {
            self.keyboard = Some(
                self.files
                    .iter()
                    .position(|file| file.new_path == path)
                    .or(index)
                    .map_or(Target::Files, Target::File),
            );
        } else if self.keyboard == Some(Target::Diff) && index.is_none() {
            self.keyboard = Some(Target::Files);
        }
        let Some(index) = index else {
            self.clear_diff();
            if self.working_files.as_ref().is_some_and(Result::is_ok) {
                self.remembered_working_file = None;
            }
            return;
        };
        let file = self.working_file(index).expect("displayed working file");
        let side = previous
            .as_ref()
            .filter(|old| kept.is_some() && file.code(old.side) != b' ')
            .map_or_else(|| file.default_side(), |old| old.side);
        let selected = WorkingSelection {
            file: file.clone(),
            side,
        };
        let bytes = preview.and_then(|(selection, bytes)| (selection == selected).then_some(bytes));
        if previous.as_ref() == Some(&selected) && self.working_bytes.is_some() {
            self.file = Some(index);
            if let Some(bytes) = bytes {
                self.update_working_diff(ctx, selected, bytes);
            }
        } else {
            self.choose_working_file(ctx, index, side, bytes);
        }
    }

    pub(super) fn choose_working_file(
        &mut self,
        ctx: &egui::Context,
        index: usize,
        side: WorkingSide,
        bytes: Option<WorkingBytes>,
    ) {
        let (Some(file), Some(repo)) = (self.working_file(index).cloned(), self.repo.clone())
        else {
            return;
        };
        self.clear_diff();
        self.file = Some(index);
        self.working_side = side;
        self.remembered_working_file = Some((file.path.clone(), side));
        let selection = WorkingSelection { file, side };
        let engine = self.engine.clone();
        self.work(ctx, "Comparing working changes…", move || {
            let bytes = bytes.unwrap_or_else(|| selection.read(&repo, None));
            Ok(render_working_diff(engine, &repo, &selection, bytes, false))
        });
    }

    fn update_working_diff(
        &mut self,
        ctx: &egui::Context,
        selection: WorkingSelection,
        bytes: WorkingBytes,
    ) {
        if self.working_bytes.as_ref() == Some(&bytes) {
            return;
        }
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let engine = self.engine.clone();
        let show_raw = self.show_raw;
        // Keep the current view and its bytes together until the replacement is ready.
        self.work(ctx, UPDATING_WORKING_DIFF, move || {
            Ok(render_working_diff(
                engine, &repo, &selection, bytes, show_raw,
            ))
        });
    }
}

fn render_working_diff(
    engine: Result<structural::Engine, String>,
    repo: &Repo,
    selection: &WorkingSelection,
    bytes: WorkingBytes,
    show_raw: bool,
) -> Loaded {
    let content = bytes.as_deref().map_err(String::as_str);
    let view = structural::working_view(engine, repo, &selection.file, selection.side, content);
    let patch = (show_raw && !matches!(view, structural::View::Raw { .. }))
        .then(|| repo.working_patch(&selection.file, selection.side, content));
    Loaded::WorkingChange(bytes, view, patch)
}

pub(super) fn working_side_label(file: &WorkingFile, side: WorkingSide) -> &'static str {
    if file.conflicted() {
        "Merge conflict"
    } else if file.index == b'?' {
        "Untracked"
    } else if side == WorkingSide::Staged {
        "Staged · HEAD → index"
    } else {
        "Unstaged · index → working tree"
    }
}

pub(super) fn working_status(file: &WorkingFile) -> String {
    if file.conflicted() || file.index == b'?' {
        return format!(
            "{} · {}",
            working_side_label(file, file.default_side()),
            file.label()
        );
    }
    let mut details = file.label();
    for (side, label) in [
        (WorkingSide::Staged, "Staged"),
        (WorkingSide::Unstaged, "Unstaged"),
    ] {
        let code = file.code(side);
        if code != b' ' {
            let (_, status, _) = file_status(&(code as char).to_string(), false);
            details.push_str(&format!("\n{label}: {status}"));
        }
    }
    details
}
