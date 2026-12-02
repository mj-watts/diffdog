use super::*;
use crate::structural::Line;
use eframe::egui::Color32;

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
