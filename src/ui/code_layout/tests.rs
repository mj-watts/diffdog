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
        let layout = CodeLayout::new(ui, &rows, 500.0, true);
        layout.paint_titles(ui);
        ScrollArea::vertical().show_viewport(ui, |ui, viewport| layout.paint(ui, viewport, None));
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
        let layout = CodeLayout::new(ui, &rows, 300.0, true);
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
