use super::*;

#[test]
fn tabs_share_width_and_use_directory_name() {
    assert_eq!(tab_width(700.0, 3), MAX_WIDTH);
    assert_eq!(tab_width(603.0, 3), 199.0);
    assert_eq!(tab_width(500.0, 12), MIN_WIDTH);
    assert_eq!(tab_title(Path::new("/repos/one/project")), "project");
}

#[test]
fn strip_renders_in_tab_order_and_close_is_a_separate_click_target() {
    let ctx = egui::Context::default();
    let mut response = StripResponse::default();
    let mut frame = |time, events| {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 600.0))),
                time: Some(time),
                events,
                ..Default::default()
            },
            |ui| {
                response = show(
                    ui,
                    [
                        TabLabel {
                            id: 1,
                            path: Some(Path::new("repo-a")),
                            changes: 0,
                            indicator: Indicator::default(),
                        },
                        TabLabel {
                            id: 2,
                            path: Some(Path::new("repo-b")),
                            changes: 3,
                            indicator: Indicator {
                                flash: 0.5,
                                bell: 1.0,
                            },
                        },
                    ]
                    .into_iter(),
                    0,
                    false,
                    false,
                );
            },
        )
        .textures_delta
        .clear();
        (
            response.action,
            response.tab_buttons.clone(),
            response.controls.clone(),
        )
    };
    let (_, tabs, controls) = frame(0.0, vec![]);
    let body = |index: usize| ctx.read_response(tabs[index]).unwrap().rect;
    assert_eq!(body(0).width(), body(1).width());
    assert!(body(0).right() < body(1).left());
    let close = ctx
        .read_response(*controls.last().unwrap())
        .unwrap()
        .rect
        .center();
    let mut click = |time, pos| {
        frame(
            time,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        frame(
            time + 0.01,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .0
    };
    assert_eq!(click(1.0, body(1).center()), Some(Action::Select(1)));
    assert_eq!(click(1.1, body(1).center()), Some(Action::Select(1)));
    assert_eq!(click(2.0, close), Some(Action::Close(1)));
    let blank = pos2(close.x + 100.0, close.y);
    assert_eq!(click(3.0, blank), None);
    assert_eq!(click(3.1, blank), Some(Action::NewTabAndOpen));
}

#[test]
fn long_titles_are_truncated_with_an_ellipsis() {
    egui::Context::default()
        .run_ui(egui::RawInput::default(), |ui| {
            let title = layout_title(
                ui.painter(),
                "a-very-long-repository-directory-name",
                Color32::WHITE,
                70.0,
            );
            assert!(title.elided);
            assert!(title.rows[0].glyphs.iter().any(|glyph| glyph.chr == '…'));
        })
        .textures_delta
        .clear();
}
