use super::RepoView;
use crate::{
    git::{Comparison, WorkingSide},
    navigation::Target,
};
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(super) struct Selection {
    pub reference: Option<String>,
    pub comparison: Option<Comparison>,
    pub history_depth: usize,
    pub file: Option<OsString>,
    pub working_side: Option<WorkingSide>,
    #[serde(default)]
    pub current_files: bool,
    #[serde(default)]
    pub file_query: String,
    pub remembered_working_file: Option<(OsString, WorkingSide)>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub(super) struct Session {
    pub tabs: Vec<SavedTab>,
    pub active: usize,
    #[serde(default)]
    pub colour_syntax: bool,
}

#[derive(Debug, Deserialize, Serialize)]
pub(super) struct SavedTab {
    pub directory: Option<OsString>,
    pub selection: Selection,
}

impl RepoView {
    pub(super) fn saved_selection(&self) -> Selection {
        if let Some(selection) = &self.startup_selection {
            return selection.clone();
        }
        let comparison = self.comparison().map(|(_, comparison)| comparison);
        let file = self
            .file
            .and_then(|index| self.files.get(index))
            .map(|file| file.new_path.clone());
        let (file, working_side) = if self.current.active {
            (self.current.path.clone(), None)
        } else if self.show_working_tree {
            self.remembered_working_file
                .as_ref()
                .map_or((file, Some(self.working_side)), |(path, side)| {
                    (Some(path.clone()), Some(*side))
                })
        } else {
            (
                file.or_else(|| self.remembered_files.get(comparison.as_ref()?).cloned()),
                None,
            )
        };
        Selection {
            reference: (self.reference != 0)
                .then(|| {
                    self.refs
                        .get(self.reference)
                        .map(|reference| reference.name.clone())
                })
                .flatten(),
            comparison,
            history_depth: self.commits.len(),
            file,
            working_side,
            current_files: self.current.active,
            file_query: self.saved_file_query(),
            remembered_working_file: if self.show_working_tree {
                None
            } else {
                self.remembered_working_file.clone()
            },
        }
    }

    pub(super) fn restore_selection(&mut self, ctx: &egui::Context) {
        let saved = self.startup_selection.take().unwrap_or_default();
        self.remembered_working_file = saved.remembered_working_file;
        self.restore_file_query(saved.file_query);
        let found = saved.comparison.as_ref().and_then(|comparison| {
            let index = self
                .commits
                .iter()
                .position(|commit| commit.id == comparison.commit)?;
            let parent = comparison
                .parent
                .as_ref()
                .and_then(|parent| {
                    self.commits[index]
                        .parents
                        .iter()
                        .position(|id| id == parent)
                })
                .unwrap_or(0);
            Some((index, parent))
        });
        if saved.current_files && self.has_working_tree {
            let (index, parent) = found.unwrap_or((0, 0));
            self.selected = self.commits.get(index).map(|_| index);
            self.parent = parent;
            self.current.path = saved.file;
            self.keyboard = Some(Target::Current);
            self.reveal_focus = true;
            self.select_current_files(ctx);
        } else if let Some(side) = saved.working_side
            && self.has_working_tree
        {
            let (index, parent) = found.unwrap_or((0, 0));
            self.selected = self.commits.get(index).map(|_| index);
            self.parent = parent;
            self.remembered_working_file = saved.file.map(|file| (file, side));
            self.select_working_tree(ctx);
        } else if !self.commits.is_empty() {
            let (index, parent) = found.unwrap_or((0, 0));
            if let Some((comparison, file)) =
                saved.comparison.zip(saved.file).filter(|_| found.is_some())
            {
                self.remembered_files.insert(comparison, file);
            }
            if found.is_some() {
                self.keyboard = Some(Target::Commit(index));
                self.reveal_focus = true;
            }
            self.choose_commit(ctx, index, parent);
        }
    }
}

impl Session {
    const KEY: &str = "diffdog.repository-session.v1";

    pub fn read(storage: &dyn eframe::Storage) -> Option<Self> {
        serde_json::from_str(&storage.get_string(Self::KEY)?).ok()
    }

    pub fn write(&self, storage: &mut dyn eframe::Storage) {
        if let Ok(json) = serde_json::to_string(self) {
            storage.set_string(Self::KEY, json);
        }
    }
}
