use super::*;
use egui::{Event, Modifiers, PointerButton, RawInput, vec2};

#[test]
fn geometry_keeps_the_thumb_and_change_markers_in_range() {
    let geometry = Geometry::new(100.0, 10_000.0);
    assert_eq!(geometry.thumb_height, 12.0);
    assert_eq!(geometry.thumb_top(9900.0), 88.0);
    assert_eq!(geometry.offset_at(-10.0), 0.0);
    assert_eq!(geometry.offset_at(44.0), 4950.0);
    assert_eq!(geometry.offset_at(100.0), 9900.0);
    assert_eq!(geometry.mark(&(9999.0..10_000.0)), 98.0..100.0);

    let short = Geometry::new(100.0, 20.0);
    assert_eq!(short.max_offset(), 0.0);
    assert_eq!(short.mark(&(10.0..20.0)), 10.0..20.0);
}

#[test]
fn minimap_click_glides_and_drag_scrolls_without_snapping_the_thumb() {
    let ctx = egui::Context::default();
    let screen_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 200.0));
    let id = Id::unique("minimap-test");
    let mut time = 0.0;
    let mut frame = |events| {
        time += 0.05;
        let mut offset = 0.0;
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(screen_rect),
                events,
                time: Some(time),
                ..Default::default()
            },
            |ui| {
                let scroll = ScrollArea::vertical()
                    .id_salt(id)
                    .auto_shrink([false, false])
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
                show(ui, id, &Changes::default(), scroll, None, |scroll, ui| {
                    let output = scroll.show_viewport(ui, |ui, _| ui.set_height(2000.0));
                    offset = output.state.clamped_offset().y;
                    output
                });
            },
        );
        output.textures_delta.clear();
        offset
    };
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    assert_eq!(frame(vec![]), 0.0);
    let center = pos2(290.0, 100.0);
    frame(vec![Event::PointerMoved(center), button(center, true)]);
    frame(vec![button(center, false)]);
    let intermediate = frame(vec![]);
    assert!(intermediate > 0.0 && intermediate < 900.0);
    for _ in 0..3 {
        frame(vec![]);
    }
    assert!((frame(vec![]) - 900.0).abs() < 1.0);

    // Pick up the thumb above its center and keep that grab point while dragging.
    let grab = pos2(290.0, 94.0);
    frame(vec![Event::PointerMoved(grab), button(grab, true)]);
    let end = pos2(260.0, 124.0);
    frame(vec![Event::PointerMoved(end)]);
    assert!((frame(vec![]) - 1200.0).abs() < 1.0);
    frame(vec![button(end, false)]);
    assert!((frame(vec![]) - 1200.0).abs() < 1.0);
}
