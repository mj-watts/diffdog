use super::*;
use crate::structural::Line;
use eframe::egui::Color32;

#[test]
fn git_patch_can_copy_a_text_selection_instead_of_the_whole_patch() {
    let ctx = egui::Context::default();
    let patch = Ok("@@ -1 +1 @@\n-old text\n+new text\n".to_owned());
    let frame = |events| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(600.0, 260.0),
                )),
                events,
                ..Default::default()
            },
            |ui| show_patch(ui, egui::IdSalt::new("test patch"), &patch),
        );
        output.textures_delta.clear();
        output
    };
    let output = frame(vec![]);
    let mut texts = Vec::new();
    for shape in &output.shapes {
        super::super::test_support::collect_text(&shape.shape, &mut texts);
    }
    let line = texts
        .into_iter()
        .find(|line| line.galley.text() == "+new text")
        .unwrap();
    let cursor_pos = |index: usize| {
        line.pos
            + line
                .galley
                .pos_from_cursor(egui::text::CCursor::new(index))
                .center()
                .to_vec2()
    };
    let (start, end) = (cursor_pos(1), cursor_pos(4));
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    frame(vec![egui::Event::PointerMoved(start), button(start, true)]);
    frame(vec![egui::Event::PointerMoved(end)]);
    frame(vec![button(end, false)]);
    let output = frame(vec![egui::Event::Copy]);
    assert!(
        output
            .platform_output
            .commands
            .iter()
            .any(|command| matches!(command, egui::OutputCommand::CopyText(text) if text == "new")),
        "{:?}",
        output.platform_output.commands
    );
}

#[test]
fn image_diff_uploads_each_side_once() {
    let preview = Preview(std::array::from_fn(|_| Side::Image {
        pixels: Arc::new(egui::ColorImage::filled([16, 16], Color32::RED)),
        texture: Default::default(),
    }));
    let ctx = egui::Context::default();
    let render = || {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(640.0, 480.0),
                )),
                ..Default::default()
            },
            |ui| show_images(ui, egui::IdSalt::new("test"), &preview),
        )
    };
    let mut first = render();
    let textures = preview.0.each_ref().map(|side| match side {
        Side::Image { texture, .. } => texture.get().expect("rendered texture").id(),
        _ => unreachable!(),
    });
    assert_ne!(textures[0], textures[1]);
    let mut second = render();
    for texture in textures {
        assert!(
            first
                .textures_delta
                .set
                .iter()
                .any(|(id, _)| *id == texture)
        );
        assert!(
            !second
                .textures_delta
                .set
                .iter()
                .any(|(id, _)| *id == texture)
        );
    }
    first.textures_delta.clear();
    second.textures_delta.clear();
}

#[test]
fn change_jumps_never_scroll_past_the_content() {
    assert_eq!(jump_offset(10.0, 2000.0, 500.0), 0.0);
    assert_eq!(jump_offset(800.0, 2000.0, 500.0), 766.0);
    assert_eq!(jump_offset(1900.0, 2000.0, 500.0), 1500.0);
    assert_eq!(jump_offset(300.0, 200.0, 500.0), 0.0);
}

#[test]
fn change_navigation_reports_availability_in_each_direction() {
    let line = |changed| Line {
        number: 1,
        text: "x".into(),
        changes: if changed { vec![(0, 1)] } else { Vec::new() },
    };
    let rows: Vec<_> = [false, true, true, false, true, false]
        .into_iter()
        .map(|changed| Row {
            old: Some(line(changed)),
            new: None,
        })
        .collect();
    assert_eq!(next_change(&rows, None, 1), Some(1));
    assert_eq!(next_change(&rows, None, -1), Some(4));
    assert_eq!(next_change(&rows, Some(1), -1), None);
    assert_eq!(next_change(&rows, Some(1), 1), Some(4));
    assert_eq!(next_change(&rows, Some(4), 1), None);

    let arrow_colors = |enabled| {
        let mut colors = Vec::new();
        let mut output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
            assert!(!change_button(ui, "Next", 1.0, enabled));
        });
        output.textures_delta.clear();
        fn collect(shape: &egui::Shape, colors: &mut Vec<Color32>) {
            match shape {
                egui::Shape::LineSegment { stroke, .. } => colors.push(stroke.color),
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, colors)),
                _ => {}
            }
        }
        for shape in &output.shapes {
            collect(&shape.shape, &mut colors);
        }
        colors
    };
    let (enabled, disabled) = (arrow_colors(true), arrow_colors(false));
    assert!(!enabled.is_empty() && !disabled.is_empty());
    assert_ne!(enabled[0], disabled[0], "Disabled arrows should be faded");
}
