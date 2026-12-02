use super::{
    RepoView,
    file_tree::{FILE_ROW_HEIGHT, FileRow, directory_row, file_status, tree_indent},
    jobs::REFRESHING,
    shell::focus_ring,
    working_tree::working_status,
};
use crate::{git::short, navigation::Target};
use eframe::egui::{self, Atom, AtomExt, RichText, ScrollArea, Ui, vec2};
use std::path::Path;

impl RepoView {
    fn commit_header(&mut self, ui: &mut Ui) -> Option<egui::Response> {
        let index = self.selected?;
        let commit = &self.commits[index];
        let title = ui.add(
            egui::Label::new(RichText::new(&commit.subject).heading())
                .wrap()
                .selectable(true),
        );
        let mut parent = self.parent;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(short(&commit.id)).monospace())
                .on_hover_text(&commit.id);
            ui.label(RichText::new(format!("{} · {}", commit.author, commit.date)).weak());
        });
        if commit.parents.len() > 1 {
            egui::ComboBox::from_id_salt("parent")
                .width(ui.available_width())
                .truncate()
                .selected_text(format!(
                    "Parent {} · {}",
                    self.parent + 1,
                    short(&commit.parents[self.parent])
                ))
                .show_ui(ui, |ui| {
                    for (i, id) in commit.parents.iter().enumerate() {
                        ui.selectable_value(
                            &mut parent,
                            i,
                            format!("Parent {} · {}", i + 1, short(id)),
                        );
                    }
                });
        } else if let Some(id) = commit.parents.first() {
            ui.label(RichText::new(format!("vs {}", short(id))).weak())
                .on_hover_text(id);
        } else {
            ui.label(RichText::new("No parent in local history").weak());
        }
        if parent != self.parent {
            self.choose_commit(ui.ctx(), index, parent);
        }
        Some(title)
    }

    pub(super) fn files_panel(&mut self, ui: &mut Ui) {
        if self.pending == Some(REFRESHING) {
            ui.disable();
        }
        let title = if self.show_working_tree {
            let title = ui.heading("Working tree");
            ui.weak(&self.refs[0].name);
            Some(title)
        } else {
            self.commit_header(ui)
        };
        if self.keyboard == Some(Target::Files)
            && let Some(title) = title
        {
            focus_ring(ui, &title);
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
        let mut selected = self.file;
        let mut full_file = None;
        let mut scroll = ScrollArea::vertical()
            .id_salt((
                "file-list",
                if self.show_working_tree {
                    None
                } else {
                    Some((self.selected, self.parent))
                },
            ))
            .auto_shrink([false, false]);
        if self.reveal_focus
            && let Some(Target::File(index)) = self.keyboard
            && let Some(row) = self
                .file_rows
                .iter()
                .position(|row| matches!(row, FileRow::File { index: i, .. } if *i == index))
            && !self.visible_file_rows.contains(&row)
        {
            scroll = scroll.vertical_scroll_offset(
                row as f32 * (FILE_ROW_HEIGHT + ui.spacing().item_spacing.y),
            );
        }
        scroll.show_rows(ui, FILE_ROW_HEIGHT, self.file_rows.len(), |ui, range| {
            self.visible_file_rows = range.clone();
            for row in &self.file_rows[range] {
                match row {
                    FileRow::Directory { path, depth } => directory_row(ui, path, *depth),
                    FileRow::File { index, depth } => {
                        let file = &self.files[*index];
                        let name = Path::new(&file.new_path)
                            .file_name()
                            .unwrap_or(&file.new_path)
                            .to_string_lossy();
                        let (badge, status, color) =
                            file_status(&file.status, ui.visuals().dark_mode);
                        let tooltip = if self.show_working_tree {
                            self.working_file(*index)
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
                                if self.reveal_focus {
                                    response.scroll_to_me(None);
                                    self.reveal_focus = false;
                                }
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
        if selected != self.file
            && let Some(index) = selected
        {
            self.choose_file(ui.ctx(), index);
        }
        if let Some(index) = full_file {
            self.open_full_file(ui.ctx(), index);
        }
    }
}
