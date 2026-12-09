use super::RepoView;
use crate::navigation::{Pane, Target};
use eframe::egui::{self, Color32, RichText, Ui, vec2};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

pub(super) fn style_buttons(ctx: &egui::Context) {
    ctx.all_styles_mut(|style| {
        style.spacing.button_padding = vec2(12.0, 4.0);
        let widgets = &mut style.visuals.widgets;
        for state in [
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
            &mut widgets.open,
        ] {
            state.corner_radius = egui::CornerRadius::same(4);
        }
    });
}

pub(super) fn set_ui_font(ctx: &egui::Context) {
    // Read the system font at runtime, rather than distributing Apple's font.
    let Ok(bytes) = std::fs::read("/System/Library/Fonts/SFNS.ttf") else {
        return;
    };
    let mut fonts = egui::FontDefinitions::default();
    let name = "San Francisco".to_owned();
    fonts
        .font_data
        .insert(name.clone(), Arc::new(egui::FontData::from_owned(bytes)));
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .insert(0, name);
    ctx.set_fonts(fonts);
}

pub(super) fn window_focused(ctx: &egui::Context) -> bool {
    // `App::logic` can run while the window is hidden. Only raw window state,
    // not the last painted frame's input, is refreshed in that case.
    ctx.input(|input| input.raw.focused && input.viewport().minimized != Some(true))
}

pub(super) fn pick_repository() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Open a Git repository")
        .pick_folder()
}

impl RepoView {
    pub(super) fn top(&mut self, ui: &mut Ui) {
        let (open, reload) = repository_toolbar(
            ui,
            self.repo.as_ref().unwrap().0.as_path(),
            self.pending.is_none(),
            self.keyboard == Some(Target::Open),
        );
        if open {
            self.open_requested = true;
        }
        if reload {
            self.refresh(ui.ctx());
        }
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
    }

    pub(super) fn pane_frame(
        &self,
        ui: &Ui,
        pane: Pane,
        frame: fn(&egui::Style) -> egui::Frame,
    ) -> egui::Frame {
        let mut frame = frame(ui.style());
        if pane != Pane::Toolbar {
            frame.inner_margin.top = 12;
        }
        if self.keyboard.map(Target::pane) != Some(pane) {
            return frame;
        }
        let visuals = ui.visuals();
        frame.fill(focused_fill(
            frame.fill,
            visuals.selection.bg_fill,
            visuals.dark_mode,
        ))
    }
}

pub(super) fn welcome_screen(ui: &mut Ui, can_open: bool, error: Option<&str>) -> bool {
    let bounds = ui.max_rect();
    egui::Area::new(egui::Id::unique("welcome"))
        .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .constrain_to(bounds)
        .fade_in(false)
        .show(ui.ctx(), |ui| {
            ui.set_max_width((bounds.width() - 24.0).clamp(0.0, 500.0));
            ui.vertical_centered(|ui| {
                ui.heading("Read what changed.");
                ui.label(
                    "Open a local Git repository to browse commits and inspect structural diffs.",
                );
                ui.add_space(10.0);
                let open = ui
                    .add_enabled(can_open, egui::Button::new("Open Repository…"))
                    .clicked();
                if let Some(error) = error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                open
            })
            .inner
        })
        .inner
}

pub(super) fn change_accent(dark_background: bool) -> Color32 {
    if dark_background {
        Color32::from_rgb(255, 178, 98)
    } else {
        Color32::from_rgb(155, 72, 0)
    }
}

/// Blend a pane background slightly toward the theme's primary (selection) color.
fn focused_fill(base: Color32, primary: Color32, dark: bool) -> Color32 {
    base.lerp_to_gamma(primary, if dark { 0.07 } else { 0.05 })
}

pub(super) fn reveal_tab_focus(response: &egui::Response) {
    if response.gained_focus()
        && matches!(
            response.focused_via(),
            Some(egui::FocusDirection::Next | egui::FocusDirection::Previous)
        )
    {
        response.scroll_to_me(None);
    }
}

pub(super) fn focus_ring(ui: &Ui, response: &egui::Response) {
    ui.painter().rect_stroke(
        response.rect,
        4.0,
        egui::Stroke::new(1.2, ui.visuals().selection.bg_fill),
        egui::StrokeKind::Inside,
    );
}

fn repository_toolbar(ui: &mut Ui, path: &Path, can_refresh: bool, focused: bool) -> (bool, bool) {
    ui.horizontal(|ui| {
        let button = ui.button("Open Repository…");
        if focused {
            focus_ring(ui, &button);
        }
        let open = button.clicked();
        let refresh = ui
            .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let refresh = ui.add_enabled_ui(can_refresh, refresh_icon).inner.clicked();
                let path = path.to_string_lossy();
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(RichText::new(path.as_ref()).weak()).truncate())
                        .on_hover_text(path);
                });
                refresh
            })
            .inner;
        (open, refresh)
    })
    .inner
}

pub(super) const TOOLBAR_ICON_SIZE: f32 = 24.0;

pub(super) fn toolbar_icon(
    ui: &mut Ui,
    label: &str,
    tooltip: &str,
    draw: impl FnOnce(&egui::Painter, egui::Pos2, egui::Stroke),
) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(egui::Vec2::splat(TOOLBAR_ICON_SIZE), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    let visuals = ui.visuals();
    let hover = ui.ctx().animate_bool_with_time_and_easing(
        response.id.with("hover"),
        response.hovered(),
        0.15,
        egui::emath::easing::cubic_in_out,
    );
    let center = rect.center();
    let radius = TOOLBAR_ICON_SIZE / 2.0;
    if hover > 0.0 {
        let alpha = (hover * 0.15 * 255.0).round() as u8;
        ui.painter()
            .circle_filled(center, radius, Color32::from_white_alpha(alpha));
    }
    let color = visuals
        .weak_text_color()
        .lerp_to_gamma(visuals.text_color(), hover);
    draw(ui.painter(), center, egui::Stroke::new(1.4, color));
    if response.has_focus() {
        ui.painter().circle_stroke(
            center,
            radius - 0.6,
            egui::Stroke::new(1.2, visuals.selection.bg_fill),
        );
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

fn refresh_icon(ui: &mut Ui) -> egui::Response {
    toolbar_icon(
        ui,
        "Refresh repository",
        "Refresh local branches, tags, and commits (does not fetch)",
        |painter, center, stroke| {
            let point = |degrees: f32| center + egui::Vec2::angled(degrees.to_radians()) * 6.0;
            let arc = (0..=20).map(|i| point(38.0 + i as f32 * 14.0)).collect();
            let end = point(318.0);
            painter.line(arc, stroke);
            painter.line(
                vec![end + vec2(0.3, -3.8), end, end + vec2(-3.8, 0.2)],
                stroke,
            );
        },
    )
}

#[cfg(test)]
mod tests;
