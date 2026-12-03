use super::{
    RepoView,
    commit_details::show_commit_details,
    file_tree::{
        FILE_ROW_HEIGHT, FileRow, compact_rows, file_status, show_directory_row, show_visible_rows,
        toggle_directory, tree_indent, visible_rows,
    },
    jobs::REFRESHING,
    shell::{change_accent, focus_ring},
    working_tree::working_status,
};
use crate::navigation::Target;
use eframe::egui::{self, Atom, AtomExt, RichText, ScrollArea, Ui, vec2};
use std::path::Path;

impl RepoView {
    fn commit_header(&mut self, ui: &mut Ui) -> Option<egui::Response> {
        let index = self.selected?;
        let (title, parent) = show_commit_details(ui, &self.commits[index], self.parent);
        if parent != self.parent {
            self.choose_commit(ui.ctx(), index, parent);
        }
        Some(title)
    }

    pub(super) fn files_panel(&mut self, ui: &mut Ui) {
        if self.pending == Some(REFRESHING) {
            ui.disable();
        }
        let commit = (!self.show_working_tree)
            .then(|| {
                self.selected
                    .and_then(|index| self.commits.get(index))
                    .map(|commit| commit.id.clone())
            })
            .flatten();
        ScrollArea::vertical()
            .id_salt(("file-pane", commit))
            .auto_shrink([false, false])
            .show(ui, |ui| self.show_files_content(ui));
    }

    fn show_files_content(&mut self, ui: &mut Ui) {
        let title = if self.show_working_tree {
            let title = ui.heading(
                RichText::new("Working tree").color(change_accent(ui.visuals().dark_mode)),
            );
            ui.weak(&self.refs[0].name);
            Some(title)
        } else {
            self.commit_header(ui)
        };
        if self.keyboard == Some(Target::Files)
            && let Some(title) = title
        {
            focus_ring(ui, &title);
            if std::mem::take(&mut self.reveal_focus) {
                title.scroll_to_me(None);
            }
        }
        ui.separator();
        if self.files.is_empty() {
            if self.show_working_tree {
                match &self.working_files {
                    None => {
                        ui.weak("Checking for uncommitted changes…");
                    }
                    Some(Ok(_)) => {
                        ui.weak("No uncommitted changes.");
                    }
                    Some(Err(error)) => {
                        ui.colored_label(
                            ui.visuals().error_fg_color,
                            format!("Could not read working tree: {error:#}"),
                        );
                    }
                }
            }
            return;
        }
        compact_rows(ui, |ui| self.show_file_tree(ui));
    }

    fn show_file_tree(&mut self, ui: &mut Ui) {
        let mut selected = None;
        let mut full_file = None;
        let mut toggle = None;
        let rows: Vec<_> = visible_rows(&self.file_rows, &self.collapsed_dirs).collect();
        let reveal = if std::mem::take(&mut self.reveal_selected_file) {
            self.file
        } else if self.reveal_focus
            && let Some(Target::File(index)) = self.keyboard
        {
            Some(index)
        } else {
            None
        };
        let reveal = reveal.and_then(|index| {
            rows.iter()
                .position(|row| matches!(row, FileRow::File { index: i, .. } if *i == index))
        });
        show_visible_rows(ui, rows.len(), reveal, |ui, range| {
            for row in &rows[range] {
                match row {
                    FileRow::Directory { path, depth } => {
                        if show_directory_row(ui, path, *depth, self.collapsed_dirs.contains(path))
                        {
                            toggle = Some(path.clone());
                        }
                    }
                    FileRow::File { index, depth } => {
                        let file = &self.files[*index];
                        let name = Path::new(&file.new_path)
                            .file_name()
                            .unwrap_or(&file.new_path)
                            .to_string_lossy();
                        let (badge, status, color) =
                            file_status(&file.status, ui.visuals().dark_mode);
                        let tooltip = if self.show_working_tree {
                            self.working_files
                                .as_ref()
                                .and_then(|files| files.as_ref().ok())
                                .and_then(|files| files.get(*index))
                                .map_or_else(|| file.label(), working_status)
                        } else {
                            format!("{status} ({}) · {}", file.status, file.label())
                        };
                        let width = ui.available_width();
                        ui.horizontal(|ui| {
                            ui.add_space(tree_indent(*depth, width));
                            let response = ui
                                .add(
                                    egui::Button::selectable(
                                        self.file == Some(*index),
                                        (
                                            RichText::new(badge).monospace().strong().color(color),
                                            name.as_ref().atom_shrink(true),
                                            Atom::grow(),
                                        ),
                                    )
                                    .truncate()
                                    .min_size(vec2(ui.available_width(), FILE_ROW_HEIGHT)),
                                )
                                .on_hover_text(tooltip);
                            if self.keyboard == Some(Target::File(*index)) {
                                focus_ring(ui, &response);
                                self.reveal_focus = false;
                            }
                            if response.clicked() {
                                self.keyboard = Some(Target::File(*index));
                                selected = Some(*index);
                            }
                            response.context_menu(|ui| {
                                if ui.button("Open Full File").clicked() {
                                    full_file = Some(*index);
                                    ui.close();
                                }
                            });
                        });
                    }
                }
            }
        });
        if let Some(path) = toggle {
            toggle_directory(&mut self.collapsed_dirs, path);
            if let Some(Target::File(index)) = self.keyboard
                && !visible_rows(&self.file_rows, &self.collapsed_dirs)
                    .any(|row| matches!(row, FileRow::File { index: i, .. } if *i == index))
            {
                self.keyboard = Some(Target::Files);
            }
            ui.ctx().request_repaint();
        }
        if let Some(index) = selected
            && (!self.show_working_tree || self.file != Some(index))
        {
            self.choose_file(ui.ctx(), index);
        }
        if let Some(index) = full_file {
            self.open_full_file(ui.ctx(), index);
        }
    }
}
