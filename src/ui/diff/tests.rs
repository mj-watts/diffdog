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
fn arrows_glide_half_pages_without_changing_the_selection() {
    let ctx = egui::Context::default();
    let mut view = RepoView::with_engine(Err("unused".into()));
    view.repo = Some(crate::git::Repo(std::env::temp_dir()));
    view.files.push(crate::git::File {
        status: "A".into(),
        old_path: "added.txt".into(),
        new_path: "added.txt".into(),
        old: None,
        new: None,
    });
    view.file = Some(0);
    view.keyboard = Some(Target::Diff);
    view.view = Some(View::Rows {
        label: "Added".into(),
        rows: (1..=100)
            .map(|number| Row {
                old: None,
                new: Some(Line {
                    number,
                    text: format!("added line {number}"),
                    changes: vec![(0, 5)],
                }),
            })
            .collect(),
    });
    let mut render = |time, key, presses| {
        let mut input = egui::RawInput {
            time: Some(time),
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                vec2(640.0, 380.0),
            )),
            events: (0..presses)
                .map(|i| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: i != 0,
                    modifiers: egui::Modifiers::NONE,
                })
                .collect(),
            ..Default::default()
        };
        view.intercept_arrows(&ctx, &mut input);
        let mut output = ctx.run_ui(input, |ui| {
            view.navigate(ui.ctx());
            view.diff_panel(ui, &mut false);
        });
        output.textures_delta.clear();
        assert_eq!(view.active_change, Some(0));
        let mut texts = Vec::new();
        for shape in &output.shapes {
            super::super::test_support::collect_text(&shape.shape, &mut texts);
        }
        texts
            .into_iter()
            .find(|text| text.galley.text() == "added line 10")
            .unwrap()
            .pos
            .y
    };
    let start = render(0.0, egui::Key::ArrowDown, 1);
    assert_eq!(render(0.1, egui::Key::ArrowDown, 1), start);
    let midway = render(0.15, egui::Key::ArrowDown, 0);
    let down = render(0.4, egui::Key::ArrowDown, 0);
    assert!(down < midway && midway < start);
    // After the headers, roughly 300 px of the 380 px window is scrollable.
    assert!((125.0..=175.0).contains(&(start - down)));
    assert_eq!(render(0.5, egui::Key::ArrowUp, 1), down);
    let midway = render(0.55, egui::Key::ArrowUp, 0);
    assert!(down < midway && midway < start);
    assert_eq!(render(0.8, egui::Key::ArrowUp, 0), start);
    assert_eq!(render(0.9, egui::Key::ArrowUp, 4), start);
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
