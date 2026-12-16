use super::{
    RepoView,
    code_layout::{CodeLayout, diff_color},
    jobs::{REFRESHING, UPDATING_WORKING_DIFF},
    minimap,
    shell::focus_ring,
    working_tree::working_side_label,
};
use crate::{
    git::WorkingSide,
    image_preview::{Preview, Side},
    navigation::Target,
    structural::{Row, View},
};
use anyhow::Result;
use eframe::egui::{self, Atom, RichText, ScrollArea, Ui, vec2};
use std::{
    ffi::OsString,
    sync::{Arc, mpsc},
};

type SyntaxSpans = [Vec<Vec<crate::syntax::Span>>; 2];

#[derive(Default)]
pub(super) enum SyntaxCache {
    #[default]
    Empty,
    Loading(mpsc::Receiver<SyntaxSpans>),
    Ready(SyntaxSpans),
}

impl SyntaxCache {
    fn start(&mut self, ctx: &egui::Context, paths: [OsString; 2], rows: Arc<[Row]>) {
        let (sender, receiver) = mpsc::channel();
        *self = Self::Loading(receiver);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let [old, new] = paths;
            let _ = sender.send([
                crate::syntax::highlight(&old, rows.iter().filter_map(|row| row.old.as_ref())),
                crate::syntax::highlight(&new, rows.iter().filter_map(|row| row.new.as_ref())),
            ]);
            ctx.request_repaint();
        });
    }

    fn poll(&mut self) -> bool {
        let Self::Loading(receiver) = self else {
            return false;
        };
        match receiver.try_recv() {
            Ok(spans) => *self = Self::Ready(spans),
            Err(mpsc::TryRecvError::Disconnected) => *self = Self::Ready(Default::default()),
            Err(mpsc::TryRecvError::Empty) => return false,
        }
        true
    }
}

impl RepoView {
    pub(super) fn jump_change(&mut self, direction: i32, scroll_at_boundary: bool) {
        if self.show_raw {
            return;
        }
        let Some(View::Rows { rows, .. }) = &self.view else {
            return;
        };
        if let Some(index) = next_change(rows, self.active_change, direction) {
            self.jump = Some(index);
            self.active_change = Some(index);
            self.diff_scroll_steps = 0;
        } else if scroll_at_boundary {
            self.diff_scroll_steps += direction;
        }
    }

    pub(super) fn diff_panel(&mut self, ui: &mut Ui, colour_syntax: &mut bool) {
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
                if self.pending == Some(UPDATING_WORKING_DIFF) {
                    ui.disable();
                }
                let readable_label = if matches!(view, View::Images(_)) {
                    "Image preview"
                } else {
                    "Readable diff"
                };
                ui.selectable_value(&mut show_raw, false, readable_label);
                ui.selectable_value(&mut show_raw, true, "Git patch");
            });
            if show_raw != self.show_raw {
                self.show_raw = show_raw;
                self.diff_selection = None;
                if show_raw {
                    self.request_patch(ui.ctx());
                }
            }
        }
        ui.add_enabled_ui(self.pending != Some(UPDATING_WORKING_DIFF), |ui| {
            self.summary_panel(ui);
        });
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
            View::Images(preview) => show_images(ui, id, preview),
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
                    ui.checkbox(colour_syntax, "Colour syntax");
                    if ui.checkbox(&mut self.show_all, "Full file").changed() {
                        self.layout = None;
                        self.diff_selection = None;
                    }
                });
                if navigation != 0 {
                    self.keyboard = Some(Target::Diff);
                    if let Some(index) = next_change(rows, self.active_change, navigation) {
                        self.jump = Some(index);
                        self.active_change = Some(index);
                    }
                }
                let empty_spans = SyntaxSpans::default();
                let syntax = if *colour_syntax {
                    if matches!(self.syntax, SyntaxCache::Empty) {
                        let file = &self.files[index];
                        let old = self.working_selection().map_or_else(
                            || file.old_path.clone(),
                            |selection| selection.file.old_path(selection.side).to_owned(),
                        );
                        self.syntax
                            .start(ui.ctx(), [old, file.new_path.clone()], rows.clone());
                    }
                    if self.syntax.poll() {
                        self.layout = None;
                    }
                    Some(match &self.syntax {
                        SyntaxCache::Ready(spans) => spans,
                        _ => &empty_spans,
                    })
                } else {
                    None
                };
                let width = CodeLayout::available_width(ui);
                let dark = ui.visuals().dark_mode;
                if self
                    .layout
                    .as_ref()
                    .is_none_or(|layout| layout.needs_rebuild(width, dark, syntax.is_some()))
                {
                    self.layout = Some(CodeLayout::build(ui, rows, width, self.show_all, syntax));
                }
                let layout = self.layout.as_ref().unwrap();
                layout.paint_titles(ui);
                let viewport = ui.available_height();
                let delta = std::mem::take(&mut self.diff_scroll_steps) as f32 * viewport / 2.0;
                let scroll = self
                    .jump
                    .take()
                    .and_then(|jump| layout.row_y(jump))
                    .map(|y| {
                        // egui clamps after painting, so clamp before showing the scroll area.
                        let target = jump_offset(y, layout.height(), viewport) + delta;
                        minimap::Scroll::To(
                            target.clamp(0.0, (layout.height() - viewport).max(0.0)),
                        )
                    })
                    .or_else(|| (delta != 0.0).then_some(minimap::Scroll::By(delta)));
                if layout.show(
                    ui,
                    ui.make_persistent_id(("code-view", id)),
                    scroll,
                    self.active_change,
                    rows,
                    &mut self.diff_selection,
                ) {
                    self.keyboard = Some(Target::Diff);
                }
            }
        }
    }
}

fn show_images(ui: &mut Ui, id: egui::IdSalt, preview: &Preview) {
    let height = (ui.available_height() - 64.0).max(96.0);
    ScrollArea::vertical()
        .id_salt(("image-preview", id))
        .show(ui, |ui| {
            ui.columns_const::<2, _>(|columns| {
                for ((column, title), side) in
                    columns.iter_mut().zip(["Before", "After"]).zip(&preview.0)
                {
                    column.vertical_centered(|ui| {
                        ui.strong(title);
                        match side {
                            Side::Missing => {
                                ui.weak("No file in this revision");
                            }
                            Side::Unavailable(reason) => {
                                ui.weak("Image preview unavailable").on_hover_text(reason);
                            }
                            Side::Image { pixels, texture } => {
                                let [width, height_px] = pixels.resolution();
                                ui.weak(format!("{width} × {height_px} px"));
                                if width.max(height_px) > ui.ctx().input(|i| i.max_texture_side) {
                                    ui.weak("Image exceeds the display’s texture limit");
                                    return;
                                }
                                let texture = texture.get_or_init(|| {
                                    ui.ctx().load_texture(
                                        title,
                                        Arc::clone(pixels),
                                        egui::TextureOptions::LINEAR,
                                    )
                                });
                                let size = texture.resolution_vec2();
                                let scale = (ui.available_width() / size.x)
                                    .min(height / size.y)
                                    .clamp(0.0, 2.0);
                                ui.image((texture.id(), size * scale));
                            }
                        }
                    });
                }
            });
        });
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
    let id = ui.make_persistent_id(("raw-patch", id));
    let row_height = ui.text_style_height(&egui::TextStyle::Monospace);
    let stride = row_height + ui.spacing().item_spacing.y;
    let mut changes = minimap::Changes::default();
    for (index, line) in lines.iter().enumerate() {
        if let Some(before) = patch_change(line) {
            changes.add(before, index as f32 * stride..(index + 1) as f32 * stride);
        }
    }
    let scroll = ScrollArea::both()
        .id_salt(id)
        .auto_shrink([false, false])
        .scroll_source(
            egui::scroll_area::ScrollSource::SCROLL_BAR
                | egui::scroll_area::ScrollSource::MOUSE_WHEEL,
        );
    minimap::show(ui, id, &changes, scroll, None, |scroll, ui| {
        scroll.show_rows(ui, row_height, lines.len(), |ui, range| {
            for line in &lines[range] {
                let mut text = RichText::new(*line).monospace();
                if let Some(before) = patch_change(line) {
                    text = text.color(diff_color(before, dark));
                } else if line.starts_with("@@") {
                    text = text.strong();
                }
                ui.add(egui::Label::new(text).extend().selectable(true));
            }
        })
    });
}

fn patch_change(line: &str) -> Option<bool> {
    if line.starts_with('-') && !line.starts_with("--- ") {
        Some(true)
    } else if line.starts_with('+') && !line.starts_with("+++ ") {
        Some(false)
    } else {
        None
    }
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
