use super::{
    RepoView,
    code_layout::{CodeLayout, diff_color},
    jobs::REFRESHING,
    shell::focus_ring,
    working_tree::working_side_label,
};
use crate::{
    git::WorkingSide,
    navigation::Target,
    structural::{Row, View},
};
use anyhow::Result;
use eframe::egui::{self, Atom, RichText, ScrollArea, Ui, vec2};

impl RepoView {
    pub(super) fn jump_change(&mut self, direction: i32) {
        if self.show_raw {
            return;
        }
        let Some(View::Rows { rows, .. }) = &self.view else {
            return;
        };
        if let Some(index) = next_change(rows, self.active_change, direction) {
            self.jump = Some(index);
            self.active_change = Some(index);
        }
    }

    pub(super) fn diff_panel(&mut self, ui: &mut Ui) {
        if self.pending == Some(REFRESHING) {
            ui.disable();
        }
        let Some(index) = self.file else {
            if !self.show_working_tree
                && self.pending.is_none()
                && self.selected.is_some()
                && self.error.is_none()
            {
                ui.label(if self.files.is_empty() {
                    "No files changed in this comparison."
                } else {
                    "Select a file to view its diff."
                });
            }
            return;
        };
        let title = self.files[index].label();
        let title_response = ui
            .add(egui::Label::new(RichText::new(&title).heading()).truncate())
            .on_hover_text(&title);
        if self.keyboard == Some(Target::Diff) {
            focus_ring(ui, &title_response);
        }
        if let Some(selection) = self.working_selection() {
            let mut side = selection.side;
            if selection.file.code(WorkingSide::Staged) != b' '
                && selection.file.code(WorkingSide::Unstaged) != b' '
            {
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut side, WorkingSide::Unstaged, "Unstaged")
                        .on_hover_text("Index → working tree");
                    ui.selectable_value(&mut side, WorkingSide::Staged, "Staged")
                        .on_hover_text("HEAD → index");
                });
            } else {
                ui.weak(working_side_label(&selection.file, side));
            }
            if side != selection.side {
                self.choose_working_file(ui.ctx(), index, side, None);
                return;
            }
        }
        let Some(view) = &self.view else {
            return;
        };
        let forced_patch = matches!(view, View::Raw { .. });
        if !forced_patch {
            let mut show_raw = self.show_raw;
            ui.horizontal(|ui| {
                ui.selectable_value(&mut show_raw, false, "Readable diff");
                ui.selectable_value(&mut show_raw, true, "Git patch");
            });
            if show_raw != self.show_raw {
                self.show_raw = show_raw;
                if show_raw {
                    self.request_patch(ui.ctx());
                }
            }
        }
        ui.separator();
        let id = if self.show_working_tree {
            egui::IdSalt::new((
                "working-diff",
                &self.files[index].new_path,
                self.working_side,
            ))
        } else {
            egui::IdSalt::new(("commit-diff", self.selected, self.parent, index))
        };
        if self.show_raw {
            if let Some(patch) = &self.raw {
                show_patch(ui, id, patch);
            }
            return;
        }
        match self.view.as_ref().unwrap() {
            View::Raw { reason, patch } => {
                ui.label(format!("Git patch · {reason}"));
                show_patch(ui, id, patch);
            }
            View::Notice(message) => {
                ui.label(message);
            }
            View::Rows { label, rows } => {
                let mut navigation = 0i32;
                let has_previous = next_change(rows, self.active_change, -1).is_some();
                let has_next = next_change(rows, self.active_change, 1).is_some();
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(label).strong());
                    if change_button(ui, "Previous", -1.0, has_previous) {
                        navigation = -1;
                    }
                    if change_button(ui, "Next", 1.0, has_next) {
                        navigation = 1;
                    }
                    if ui.checkbox(&mut self.show_all, "Full file").changed() {
                        self.layout = None;
                    }
                });
                if navigation != 0 {
                    self.keyboard = Some(Target::Diff);
                    if let Some(index) = next_change(rows, self.active_change, navigation) {
                        self.jump = Some(index);
                        self.active_change = Some(index);
                    }
                }
                let width = (ui.available_width() - 14.0).max(120.0);
                let dark = ui.visuals().dark_mode;
                if self
                    .layout
                    .as_ref()
                    .is_none_or(|layout| layout.needs_rebuild(width, dark))
                {
                    self.layout = Some(CodeLayout::new(ui, rows, width, self.show_all));
                }
                let layout = self.layout.as_ref().unwrap();
                layout.paint_titles(ui);
                let mut scroll = ScrollArea::vertical()
                    .id_salt(("code-view", id))
                    .auto_shrink([false, false]);
                if let Some(jump) = self.jump.take()
                    && let Some(y) = layout.row_y(jump)
                {
                    // Clamp here: egui only clamps after painting, so an offset past the
                    // end would show one frame of misplaced content before snapping back.
                    scroll = scroll.vertical_scroll_offset(jump_offset(
                        y,
                        layout.height(),
                        ui.available_height(),
                    ));
                }
                scroll.show_viewport(ui, |ui, viewport| {
                    layout.paint(ui, viewport, self.active_change)
                });
            }
        }
    }
}

fn jump_offset(row_y: f32, content_height: f32, viewport_height: f32) -> f32 {
    (row_y - 34.0).clamp(0.0, (content_height - viewport_height).max(0.0))
}

fn change_button(ui: &mut Ui, label: &str, direction: f32, enabled: bool) -> bool {
    ui.add_enabled_ui(enabled, |ui| change_button_inner(ui, label, direction))
        .inner
}

fn change_button_inner(ui: &mut Ui, label: &str, direction: f32) -> bool {
    let icon = egui::IdSalt::new("change-arrow");
    let button = egui::Button::new((Atom::custom(icon, vec2(11.0, 11.0)), label)).atom_ui(ui);
    if let Some(rect) = button.rect(icon) {
        let center = rect.center();
        let color = ui.style().interact(&button.response).text_color();
        let stroke = egui::Stroke::new(1.35, color);
        let tip = center + vec2(0.0, 4.0 * direction);
        let elbow = center + vec2(0.0, 0.5 * direction);
        ui.painter()
            .line_segment([center - vec2(0.0, 4.0 * direction), tip], stroke);
        ui.painter().line(
            vec![elbow - vec2(3.5, 0.0), tip, elbow + vec2(3.5, 0.0)],
            stroke,
        );
    }
    let hint = if ui.is_enabled() {
        format!("{label} change")
    } else {
        format!("No {} change", label.to_lowercase())
    };
    button
        .response
        .on_hover_text(hint.clone())
        .on_disabled_hover_text(hint)
        .clicked()
}

fn show_patch(ui: &mut Ui, id: egui::IdSalt, patch: &Result<String>) {
    let patch = match patch {
        Ok(patch) => patch,
        Err(error) => {
            ui.colored_label(ui.visuals().error_fg_color, format!("{error:#}"));
            return;
        }
    };
    if ui.button("Copy patch").clicked() {
        ui.ctx().copy_text(patch.clone());
    }
    if patch.is_empty() {
        ui.label("Git did not produce a patch for this selection.");
        return;
    }
    let lines = patch.lines().collect::<Vec<_>>();
    let dark = ui.visuals().dark_mode;
    ScrollArea::both()
        .id_salt(("raw-patch", id))
        .auto_shrink([false, false])
        .show_rows(ui, 17.0, lines.len(), |ui, range| {
            for line in &lines[range] {
                let mut text = RichText::new(*line).monospace();
                if line.starts_with(['+', '-'])
                    && !line.starts_with("+++ ")
                    && !line.starts_with("--- ")
                {
                    text = text.color(diff_color(line.starts_with('-'), dark));
                } else if line.starts_with("@@") {
                    text = text.strong();
                }
                ui.add(egui::Label::new(text).extend());
            }
        });
}

fn next_change(rows: &[Row], current: Option<usize>, direction: i32) -> Option<usize> {
    if direction > 0 {
        (current.map_or(0, |i| i + 1)..rows.len()).find(|&i| starts_change(rows, i))
    } else {
        (0..current.unwrap_or(rows.len()))
            .rev()
            .find(|&i| starts_change(rows, i))
    }
}

fn starts_change(rows: &[Row], i: usize) -> bool {
    rows[i].changed() && (i == 0 || !rows[i - 1].changed())
}

#[cfg(test)]
mod tests;
