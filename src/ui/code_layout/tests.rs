use super::*;
use crate::ui::test_support::collect_text;
use eframe::egui::ScrollArea;

#[test]
fn pane_titles_align_with_code_and_only_changed_gutters_are_colored() {
    let line = |number, text: &str, changed| Line {
        number,
        text: text.into(),
        changes: if changed {
            vec![(0, text.len())]
        } else {
            Vec::new()
        },
    };
    let rows = [
        Row {
            old: Some(line(12, "before code", true)),
            new: Some(line(41, "after code", false)),
        },
        Row {
            old: Some(line(13, "unchanged old", false)),
            new: Some(line(42, "added code", true)),
        },
        Row {
            old: None,
            new: Some(line(43, "only here", true)),
        },
    ];
    let mut expected = [Color32::TRANSPARENT; 3];
    let mut output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
        let dark = ui.visuals().dark_mode;
        expected = [
            diff_color(true, dark),
            diff_color(false, dark),
            ui.visuals().weak_text_color(),
        ];
        let layout = CodeLayout::build(ui, &rows, 500.0, true, None);
        layout.paint_titles(ui);
        ScrollArea::vertical().show_viewport(ui, |ui, viewport| {
            let (rect, _) =
                ui.allocate_exact_size(vec2(layout.width, layout.height), egui::Sense::hover());
            layout.paint(ui, rect, viewport, None, None);
        });
    });
    output.textures_delta.clear();
    let mut texts = Vec::new();
    for shape in &output.shapes {
        collect_text(&shape.shape, &mut texts);
    }
    let find = |contents| {
        texts
            .iter()
            .find(|text| text.galley.text() == contents)
            .unwrap()
    };
    assert_eq!(find("Before").pos.x, find("before code").pos.x);
    assert_eq!(find("After").pos.x, find("after code").pos.x);
    let gutter_x = find("Before").pos.x - 12.0;
    assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
        egui::Shape::Circle(circle) if (circle.center.x - gutter_x).abs() < 1.0 && circle.fill == expected[2])));
    for (contents, color) in [
        ("12", expected[0]),
        ("42", expected[1]),
        ("13", expected[2]),
        ("41", expected[2]),
    ] {
        assert_eq!(find(contents).fallback_color, color);
    }
}

#[test]
fn readable_diff_drag_copies_original_text_from_only_one_side() {
    let ctx = egui::Context::default();
    let line = |number, text: &str| Line {
        number,
        text: text.into(),
        changes: Vec::new(),
    };
    let rows = [
        Row {
            old: Some(line(1, "x\tcafé")),
            new: Some(line(1, "after")),
        },
        Row {
            old: None,
            new: Some(line(2, "inserted row")),
        },
        Row {
            old: Some(line(2, "final")),
            new: Some(line(3, "different")),
        },
    ];
    let mut selection = None;
    let mut frame = |events| {
        let mut points = [pos2(0.0, 0.0); 2];
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    pos2(0.0, 0.0),
                    vec2(600.0, 260.0),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                let layout =
                    CodeLayout::build(ui, &rows, CodeLayout::available_width(ui), true, None);
                let origin = ui.next_widget_position();
                let first = &layout.lines[0].old.as_ref().unwrap().galley;
                let after_x = layout.pane_origins(origin.x)[1];
                points = [
                    origin
                        + vec2(
                            GUTTER + first.pos_from_cursor(egui::text::CCursor::new(1)).left(),
                            9.0,
                        ),
                    pos2(after_x + 60.0, origin.y + layout.lines[2].y + 9.0),
                ];
                layout.show(
                    ui,
                    egui::Id::unique("diff selection test"),
                    None,
                    None,
                    &rows,
                    &mut selection,
                );
            },
        );
        output.textures_delta.clear();
        (points, output.platform_output.commands)
    };
    let ([start, end], _) = frame(vec![]);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    frame(vec![egui::Event::PointerMoved(start), button(start, true)]);
    frame(vec![egui::Event::PointerMoved(end)]);
    frame(vec![button(end, false)]);
    let (_, commands) = frame(vec![egui::Event::Copy]);
    assert!(commands.iter().any(|command| matches!(command, egui::OutputCommand::CopyText(text) if text == "\tcafé\nfinal")), "{commands:?}");
}

#[test]
fn syntax_mode_shades_contiguous_changes_across_wrapping_and_blank_lines() {
    let line = |number, text: &str, changes| Line {
        number,
        text: text.into(),
        changes,
    };
    let rows = [
        Row {
            old: None,
            new: Some(line(
                1,
                "let named_value = call(first_arg, second_arg);",
                vec![(0, 3)],
            )),
        },
        Row {
            old: None,
            new: Some(line(2, "", vec![])),
        },
        Row {
            old: Some(line(1, "same", vec![])),
            new: Some(line(3, "same", vec![])),
        },
        Row {
            old: Some(line(2, "call(old);", vec![(5, 8)])),
            new: Some(line(4, "call(new);", vec![(5, 8)])),
        },
    ];
    let mut expected = Vec::new();
    let mut output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
        let dark = ui.visuals().dark_mode;
        let layout = CodeLayout::build(ui, &rows, 300.0, true, Some(&[vec![], vec![]]));
        let isolated = layout.lines[0].new.as_ref().unwrap();
        assert!(isolated.galley.rows.len() > 1);
        assert!(
            isolated
                .galley
                .job
                .sections
                .iter()
                .all(|s| s.format.background == Color32::TRANSPARENT)
        );
        let paired = layout.lines[3].new.as_ref().unwrap();
        assert!(
            paired
                .galley
                .job
                .sections
                .iter()
                .any(|s| s.format.background != Color32::TRANSPARENT)
        );

        let origin = ui.next_widget_position();
        let after = diff_color(false, dark).gamma_multiply(0.035);
        let before = diff_color(true, dark).gamma_multiply(0.035);
        let expected_rect = |x: f32, top, bottom| {
            egui::Rect::from_min_max(
                origin + vec2(x + GUTTER, top),
                origin + vec2(x + 150.0, bottom),
            )
        };
        expected.push((expected_rect(0.0, layout.lines[3].y, layout.height), before));
        expected.push((expected_rect(150.0, 0.0, layout.lines[2].y), after));
        expected.push((
            expected_rect(150.0, layout.lines[3].y, layout.height),
            after,
        ));
        let viewport = egui::Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, layout.height));
        layout.paint(
            ui,
            egui::Rect::from_min_size(origin, viewport.size()),
            viewport,
            None,
            None,
        );
    });
    output.textures_delta.clear();
    let tints: Vec<_> = output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Rect(rect) if expected.iter().any(|&(_, tint)| rect.fill == tint) => {
                Some((rect.rect, rect.fill))
            }
            _ => None,
        })
        .collect();
    assert_eq!(tints, expected);
}

#[test]
fn syntax_mode_does_not_mark_unpaired_lines_without_changes() {
    let rows = [Row {
        old: None,
        new: Some(Line {
            number: 1,
            text: "unaligned source".into(),
            changes: vec![],
        }),
    }];
    let mut output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
        let layout = CodeLayout::build(ui, &rows, 300.0, true, Some(&[vec![], vec![]]));
        assert!(!layout.lines[0].new.as_ref().unwrap().changed);
    });
    output.textures_delta.clear();
}

#[test]
fn syntax_coloring_is_independent_of_showing_hidden_context() {
    let rows: Vec<_> = (1..=20)
        .map(|number| Row {
            old: None,
            new: Some(Line {
                number,
                text: "let item = 1;".into(),
                changes: if number == 10 { vec![(11, 12)] } else { vec![] },
            }),
        })
        .collect();
    let token_color = [180, 160, 220];
    let syntax = [
        vec![],
        (0..20)
            .map(|_| {
                vec![crate::syntax::Span {
                    bytes: 0..3,
                    dark: token_color,
                    light: token_color,
                }]
            })
            .collect(),
    ];
    let mut output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
        let compact = CodeLayout::build(ui, &rows, 500.0, false, Some(&syntax));
        let full = CodeLayout::build(ui, &rows, 500.0, true, Some(&syntax));
        assert!(compact.row_y(0).is_none());
        assert_eq!(full.row_y(0), Some(0.0));
        assert!(compact.needs_rebuild(500.0, ui.visuals().dark_mode, false));
        for layout in [compact, full] {
            let row = layout
                .lines
                .iter()
                .find(|row| row.index == Some(9))
                .unwrap();
            let cell = row.new.as_ref().unwrap();
            assert_eq!(
                cell.galley.job.sections[0].format.color,
                Color32::from_rgb(180, 160, 220)
            );
        }
    });
    output.textures_delta.clear();
}

#[test]
fn wrapped_code_still_has_one_source_number() {
    let text = "let name = \"a long source line that should wrap several times before it ends\";";
    let rows = [Row {
        old: Some(Line {
            number: 42,
            text: text.into(),
            changes: vec![(4, 8)],
        }),
        new: Some(Line {
            number: 45,
            text: "let id = 1;".into(),
            changes: vec![(4, 6)],
        }),
    }];
    let context = egui::Context::default();
    let mut output = context.run_ui(egui::RawInput::default(), |ui| {
        let layout = CodeLayout::build(ui, &rows, 300.0, true, None);
        assert_eq!(layout.lines.len(), 1);
        let row = &layout.lines[0];
        let old_cell = row.old.as_ref().unwrap();
        assert!(old_cell.galley.rows.len() > 1);
        assert_eq!(old_cell.number, 42);
        assert_eq!(row.new.as_ref().unwrap().number, 45);
        assert!(row.height > MIN_ROW);
    });
    output.textures_delta.clear();
}
