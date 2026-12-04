use super::{
    RepoView,
    commit_details::show_commit_details,
    file_tree::{
        FILE_ROW_HEIGHT, FileRow, compact_rows, file_status, paint_tree_guides, show_directory_row,
        show_visible_rows, toggle_directory, tree_indent, visible_rows,
    },
    jobs::REFRESHING,
    shell::{change_accent, focus_ring, reveal_tab_focus},
    working_tree::working_status,
};
use crate::navigation::Target;
use eframe::egui::{self, Atom, AtomExt, RichText, ScrollArea, Ui, vec2};
use std::path::Path;

impl RepoView {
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
        if self.show_working_tree {
            ui.heading(RichText::new("Working tree").color(change_accent(ui.visuals().dark_mode)));
            ui.weak(&self.refs[0].name);
            ui.separator();
        } else if let Some(index) = self.selected {
            let parent =
                show_commit_details(ui, &self.commits[index], self.parent, FILE_ROW_HEIGHT * 4.0);
            if parent != self.parent {
                self.choose_commit(ui.ctx(), index, parent);
            }
        }
        let list = ScrollArea::vertical()
            .id_salt(("file-pane", commit))
            // Update the virtual row range before the next Tab event.
            .animated(false)
            .auto_shrink([false, false])
            .show(ui, |ui| self.show_files_content(ui));
        if self.keyboard == Some(Target::Files) {
            ui.painter().rect_stroke(
                list.inner_rect,
                4.0,
                egui::Stroke::new(1.2, ui.visuals().selection.bg_fill),
                egui::StrokeKind::Inside,
            );
        }
    }

    fn show_files_content(&mut self, ui: &mut Ui) {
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
        let mut toggle = None;
        let rows: Vec<_> = visible_rows(&self.file_rows, &self.collapsed_dirs).collect();
        let reveal_selected = std::mem::take(&mut self.reveal_selected_file);
        let reveal = if self.reveal_focus
            && let Some(Target::File(index)) = self.keyboard
        {
            Some(index)
        } else if reveal_selected {
            self.file
        } else {
            None
        };
        let reveal = reveal.and_then(|index| {
            rows.iter()
                .position(|row| matches!(row, FileRow::File { index: i, .. } if *i == index))
        });
        show_visible_rows(ui, rows.len(), reveal, |ui, range| {
            for index in range {
                let row = rows[index];
                let next_depth = rows.get(index + 1).map_or(0, |row| row.depth());
                paint_tree_guides(ui, row.depth(), next_depth);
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
                            reveal_tab_focus(&response);
                            let keyboard_row = self.keyboard == Some(Target::File(*index));
                            if keyboard_row
                                && self.reveal_focus
                                && ui.clip_rect().contains_rect(response.rect)
                            {
                                response.request_focus();
                                self.reveal_focus = false;
                            }
                            if keyboard_row || response.has_focus() {
                                focus_ring(ui, &response);
                            }
                            if response.clicked() {
                                self.keyboard = Some(Target::File(*index));
                                selected = Some(*index);
                            }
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        git::{File, Repo},
        ui::{file_tree::group_files, test_support::collect_text},
    };

    #[test]
    fn tab_and_shift_tab_follow_file_rows_past_the_viewport_edge() {
        let ctx = egui::Context::default();
        let mut view = RepoView::with_engine(Err("unused".into()));
        view.repo = Some(Repo(".".into()));
        view.files = (0..40)
            .map(|index| {
                let path = format!("file-{index:02}.txt");
                File {
                    status: "M".into(),
                    old_path: path.clone().into(),
                    new_path: path.into(),
                    old: None,
                    new: None,
                }
            })
            .collect();
        view.file_rows = group_files(&view.files);
        view.keyboard = Some(Target::File(0));
        view.reveal_focus = true;

        let mut frame = |tab: Option<egui::Modifiers>, expected: Option<usize>| {
            let mut clip = egui::Rect::NOTHING;
            let mut focused = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(220.0, 125.0),
                    )),
                    events: tab
                        .into_iter()
                        .map(|modifiers| egui::Event::Key {
                            key: egui::Key::Tab,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers,
                        })
                        .collect(),
                    ..Default::default()
                },
                |ui| {
                    view.navigate(ui.ctx());
                    view.files_panel(ui);
                    clip = ui.max_rect();
                    focused = ctx
                        .memory(|m| m.focused())
                        .and_then(|id| ctx.read_response(id));
                },
            );
            output.textures_delta.clear();
            if let Some(index) = expected {
                let mut texts = Vec::new();
                for shape in &output.shapes {
                    collect_text(&shape.shape, &mut texts);
                }
                let name = format!("file-{index:02}.txt");
                let text = texts
                    .into_iter()
                    .find(|text| text.galley.text() == name)
                    .unwrap_or_else(|| panic!("{name} not rendered"));
                let focused = focused.expect("file focus");
                assert!(
                    focused.rect.contains(text.pos),
                    "wrong row focused for {name}: {:?}, text {:?}",
                    focused.rect,
                    text.pos
                );
                assert!(
                    clip.expand(1.0).contains_rect(focused.rect),
                    "{name} not visible: {:?}, {clip:?}",
                    focused.rect
                );
            }
        };
        frame(None, Some(0));
        for index in 1..24 {
            frame(Some(egui::Modifiers::NONE), None);
            frame(None, Some(index));
        }
        for index in (0..23).rev() {
            frame(Some(egui::Modifiers::SHIFT), None);
            frame(None, None); // egui applies reverse focus at the start of the next frame.
            frame(None, Some(index));
        }
    }
}
