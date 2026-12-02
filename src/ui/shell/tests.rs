use super::*;
use crate::ui::test_support::collect_text;
use eframe::egui::{FontId, pos2};

#[test]
fn plus_and_refresh_have_matching_size_and_right_alignment() {
    use crate::ui::tab_strip;
    let ctx = egui::Context::default();
    ctx.run_ui(egui::RawInput::default(), |ui| {
        let frame = egui::Frame::side_top_panel(ui.style());
        let plus = egui::Panel::top("tabs")
            .frame(frame)
            .show(ui, |ui| {
                let strip = tab_strip::show(ui, std::iter::empty(), 0, false, false);
                ui.ctx().read_response(strip.controls[0]).unwrap().rect
            })
            .inner;
        let refresh = egui::Panel::top("toolbar")
            .frame(frame)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.button("Open Repository…").clicked();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_enabled_ui(true, refresh_icon).inner.rect
                    })
                    .inner
                })
                .inner
            })
            .inner;
        assert_eq!(plus.size(), refresh.size());
        assert_eq!(plus.center().x, refresh.center().x);
    })
    .textures_delta
    .clear();
}

#[test]
fn main_pane_headings_share_a_padded_top_edge() {
    let app = RepoView::with_engine(Err("Not needed by this fixture".into()));
    let ctx = egui::Context::default();
    ctx.run_ui(egui::RawInput::default(), |ui| {
        let history_frame = app.pane_frame(ui, Pane::History, egui::Frame::side_top_panel);
        let files_frame = app.pane_frame(ui, Pane::Files, egui::Frame::side_top_panel);
        let diff_frame = app.pane_frame(ui, Pane::Diff, egui::Frame::central_panel);
        let pane_top = ui.available_rect_before_wrap().top();
        let history_top = egui::Panel::left("test-history")
            .frame(history_frame)
            .show(ui, |ui| ui.heading("History").rect.top())
            .inner;
        let files_top = egui::Panel::left("test-files")
            .frame(files_frame)
            .show(ui, |ui| {
                ui.add(
                    egui::Label::new(RichText::new("Commit subject").heading())
                        .wrap()
                        .selectable(true),
                )
                .rect
                .top()
            })
            .inner;
        let diff_top = egui::CentralPanel::default()
            .frame(diff_frame)
            .show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new("README.md").heading()).truncate())
                    .rect
                    .top()
            })
            .inner;
        assert!((history_top - files_top).abs() < 0.5);
        assert!((history_top - diff_top).abs() < 0.5);
        assert!(history_top - pane_top >= 12.0);
    })
    .textures_delta
    .clear();
}

#[test]
fn button_style_adds_padding_and_reduces_rounding_in_both_themes() {
    let ctx = egui::Context::default();
    style_buttons(&ctx);
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        let style = ctx.style_of(theme);
        assert_eq!(style.spacing.button_padding, vec2(12.0, 4.0));
        assert_eq!(
            style.visuals.widgets.inactive.corner_radius,
            egui::CornerRadius::same(4)
        );
        assert_eq!(
            style.visuals.widgets.hovered.corner_radius,
            style.visuals.widgets.inactive.corner_radius
        );
    }
}

#[test]
fn welcome_actions_are_vertically_centered() {
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(pos2(0.0, 0.0), vec2(950.0, 640.0));
    let input = || egui::RawInput {
        screen_rect: Some(screen),
        ..Default::default()
    };
    for _ in 0..2 {
        let mut output = ctx.run_ui(input(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| assert!(!welcome_screen(ui, true, None)));
        });
        output.textures_delta.clear();
        let mut texts = Vec::new();
        for shape in &output.shapes {
            collect_text(&shape.shape, &mut texts);
        }
        if let (Some(heading), Some(button)) = (
            texts
                .iter()
                .find(|t| t.galley.text() == "Read what changed."),
            texts.iter().find(|t| t.galley.text() == "Open Repository…"),
        ) {
            let center_y = (heading.pos.y + button.pos.y + button.galley.size().y) * 0.5;
            assert!((center_y - screen.center().y).abs() <= 8.0);
            return;
        }
    }
    panic!("Welcome actions were not rendered");
}

#[test]
fn system_sans_renders_ui_text_without_changing_the_code_font() {
    if !Path::new("/System/Library/Fonts/SFNS.ttf").is_file() {
        return;
    }
    let sample = |system: bool| {
        let ctx = egui::Context::default();
        if system {
            set_ui_font(&ctx);
        }
        let mut widths = [0.0; 2];
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            for (width, font) in widths
                .iter_mut()
                .zip([FontId::proportional(14.0), FontId::monospace(14.0)])
            {
                let galley = ui.painter().layout_no_wrap(
                    "Commit details WWWiii".into(),
                    font,
                    Color32::WHITE,
                );
                *width = galley.size().x;
            }
        });
        output.textures_delta.clear();
        widths
    };
    let default = sample(false);
    let system = sample(true);
    assert!(system[0] > 0.0 && system[0] != default[0]);
    assert_eq!(system[1], default[1]);
}

#[test]
fn only_the_focused_pane_is_tinted_slightly_toward_the_primary_color() {
    let mut app = RepoView::with_engine(Err("unused".into()));
    let mut output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
        let base = egui::Frame::side_top_panel(ui.style()).fill;
        let primary = ui.visuals().selection.bg_fill;
        for (target, focused) in [
            (Target::Commit(0), Pane::History),
            (Target::File(1), Pane::Files),
            (Target::Diff, Pane::Diff),
            (Target::Open, Pane::Toolbar),
        ] {
            app.keyboard = Some(target);
            for pane in [Pane::Toolbar, Pane::History, Pane::Files, Pane::Diff] {
                let fill = app.pane_frame(ui, pane, egui::Frame::side_top_panel).fill;
                if pane == focused {
                    assert_ne!(fill, base);
                    let distance = |a: Color32, b: Color32| {
                        (0..3).map(|i| a[i].abs_diff(b[i]) as u32).sum::<u32>()
                    };
                    assert!(
                        distance(fill, primary) < distance(base, primary),
                        "tint must move toward the primary color"
                    );
                    assert!(distance(fill, base) <= 24, "tint must stay subtle");
                } else {
                    assert_eq!(fill, base);
                }
            }
        }
        app.keyboard = None;
        assert_eq!(
            app.pane_frame(ui, Pane::History, egui::Frame::side_top_panel)
                .fill,
            base
        );
    });
    output.textures_delta.clear();
}
