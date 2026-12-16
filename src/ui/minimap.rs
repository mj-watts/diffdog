use super::code_layout::diff_color;
use eframe::egui::{
    self, Color32, Id, Layout, Rect, ScrollArea, Sense, Ui, UiBuilder, pos2,
    scroll_area::ScrollAreaOutput,
};
use std::ops::Range;

const WIDTH: f32 = 18.0;
const GAP: f32 = 4.0;
pub(super) const RESERVED_WIDTH: f32 = WIDTH + GAP;

#[derive(Default)]
pub(super) struct Changes([Vec<Range<f32>>; 2]);

fn push_span(spans: &mut Vec<Range<f32>>, span: Range<f32>) {
    if let Some(last) = spans.last_mut()
        && span.start <= last.end
    {
        last.end = last.end.max(span.end);
    } else {
        spans.push(span);
    }
}

impl Changes {
    pub(super) fn add(&mut self, before: bool, span: Range<f32>) {
        push_span(&mut self.0[usize::from(!before)], span);
    }
}

pub(super) enum Scroll {
    To(f32),
    By(f32),
}

pub(super) fn show(
    ui: &mut Ui,
    id: Id,
    changes: &Changes,
    mut scroll: ScrollArea,
    request: Option<Scroll>,
    show_content: impl FnOnce(ScrollArea, &mut Ui) -> ScrollAreaOutput<()>,
) {
    let size = ui.available_size_before_wrap();
    if size.x <= RESERVED_WIDTH || size.y <= 0.0 {
        return;
    }
    let (body, _) = ui.allocate_exact_size(size, Sense::hover());
    let map_left = body.right() - WIDTH;
    let code = Rect::from_min_max(body.min, pos2(map_left - GAP, body.bottom()));
    let mut content_ui = ui.new_child(
        UiBuilder::new()
            .id_salt(id.with("content"))
            .max_rect(code)
            .layout(Layout::top_down(egui::Align::Min)),
    );
    content_ui.set_clip_rect(ui.clip_rect().intersect(code));

    let motion_id = id.with("motion");
    let (now, wheel) =
        ui.input(|input| (input.time, input.smooth_scroll_delta() != egui::Vec2::ZERO));
    let mut state = ui
        .ctx()
        .data(|data| data.get_temp::<Motion>(motion_id))
        .unwrap_or_default();
    match request {
        Some(Scroll::To(target)) => {
            if let Some(geometry) = state.geometry {
                state.glide_to(now, target.clamp(0.0, geometry.max_offset()));
            } else {
                state.direct = Some(target);
            }
        }
        Some(Scroll::By(delta)) if let Some(geometry) = state.geometry => {
            // Count each repeat from the pending destination, not the current animation frame.
            let from = state
                .direct
                .or(state.glide.map(|glide| glide.to))
                .unwrap_or(state.offset);
            let target = (from + delta).clamp(0.0, geometry.max_offset());
            if target != from {
                state.glide_to(now, target);
            }
        }
        _ => {}
    }
    if wheel && ui.rect_contains_pointer(code) {
        state.glide = None;
    }
    if let Some(y) = state.direct.take() {
        state.glide = None;
        scroll = scroll.vertical_scroll_offset(y);
    } else if let Some(glide) = state.glide {
        let (y, finished) = glide.offset(now);
        scroll = scroll.vertical_scroll_offset(y);
        if finished {
            state.glide = None;
        } else {
            ui.request_repaint();
        }
    }
    let output = show_content(scroll, &mut content_ui);
    let track = Rect::from_min_max(
        pos2(map_left, output.inner_rect.top()),
        pos2(body.right(), output.inner_rect.bottom()),
    );
    if track.height() <= 0.0 {
        return;
    }
    let geometry = Geometry::new(track.height(), output.content_size.y);
    let max_offset = geometry.max_offset();
    state.geometry = Some(geometry);
    state.offset = output.state.clamped_offset().y;
    let thumb_top = geometry.thumb_top(state.offset);
    let thumb = Rect::from_min_max(
        pos2(track.left(), track.top() + thumb_top),
        pos2(
            track.right(),
            track.top() + thumb_top + geometry.thumb_height,
        ),
    );
    let sense = if max_offset > 0.0 {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let response = ui.interact(track, id, sense);
    if max_offset > 0.0 {
        let drag_id = id.with("grab");
        if response.drag_started_by(egui::PointerButton::Primary) {
            state.glide = None;
            let grab = ui.input(|input| input.pointer.press_origin());
            let grab = grab
                .filter(|pos| thumb.contains(*pos))
                .map_or(geometry.thumb_height / 2.0, |pos| pos.y - thumb.top());
            ui.ctx().data_mut(|d| d.insert_temp(drag_id, grab));
        }
        if let Some(pos) = response.interact_pointer_pos() {
            if response.dragged_by(egui::PointerButton::Primary) {
                if let Some(grab) = ui.ctx().data(|d| d.get_temp::<f32>(drag_id)) {
                    let target = geometry.offset_at(pos.y - track.top() - grab);
                    if (target - state.offset).abs() > 0.1 {
                        state.direct = Some(target);
                        ui.request_repaint();
                    }
                }
            } else if response.clicked_by(egui::PointerButton::Primary) {
                state.glide_to(
                    now,
                    geometry.offset_at(pos.y - track.top() - geometry.thumb_height / 2.0),
                );
                ui.request_repaint();
            }
        }
        if response.drag_stopped() {
            ui.ctx().data_mut(|d| d.remove::<f32>(drag_id));
        }
    }

    ui.ctx().data_mut(|data| data.insert_temp(motion_id, state));

    let painter = ui.painter_at(track);
    let visuals = ui.visuals();
    painter.rect_filled(track, 2.0, visuals.extreme_bg_color);
    for ((before, spans), x) in [(true, &changes.0[0]), (false, &changes.0[1])]
        .into_iter()
        .zip([track.left() + 2.0, track.center().x])
    {
        let color = diff_color(before, visuals.dark_mode).gamma_multiply(0.74);
        paint_marks(&painter, track, geometry, x, spans, color);
    }
    if max_offset > 0.0 {
        let alpha = if response.hovered() || response.dragged() {
            0.53
        } else {
            0.39
        };
        let color = visuals.text_color();
        painter.rect(
            thumb,
            2.0,
            color.gamma_multiply(alpha),
            egui::Stroke::new(1.0, color.gamma_multiply(alpha + 0.15)),
            egui::StrokeKind::Inside,
        );
        response.on_hover_cursor(egui::CursorIcon::ResizeVertical);
    }
}

fn paint_marks(
    painter: &egui::Painter,
    track: Rect,
    geometry: Geometry,
    x: f32,
    spans: &[Range<f32>],
    color: Color32,
) {
    // Merge projected marks too, so even a very large diff paints at most
    // one rectangle per distinguishable interval on each side of the track.
    let mut marks = Vec::new();
    for span in spans {
        push_span(&mut marks, geometry.mark(span));
    }
    for mark in marks {
        painter.rect_filled(
            Rect::from_min_max(
                pos2(x, track.top() + mark.start),
                pos2(x + WIDTH / 2.0 - 2.0, track.top() + mark.end),
            ),
            0.0,
            color,
        );
    }
}

#[derive(Clone, Default)]
struct Motion {
    offset: f32,
    geometry: Option<Geometry>,
    direct: Option<f32>,
    glide: Option<Glide>,
}

impl Motion {
    fn glide_to(&mut self, now: f64, target: f32) {
        self.direct = None;
        self.glide = (target != self.offset).then_some(Glide {
            from: self.offset,
            to: target,
            start: now,
            duration: ((target - self.offset).abs() / 4500.0).clamp(0.12, 0.23),
        });
    }
}

#[derive(Clone, Copy)]
struct Glide {
    from: f32,
    to: f32,
    start: f64,
    duration: f32,
}

impl Glide {
    fn offset(self, now: f64) -> (f32, bool) {
        let t = (((now - self.start) as f32) / self.duration).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - t).powi(3);
        (egui::lerp(self.from..=self.to, eased), t == 1.0)
    }
}

#[derive(Clone, Copy)]
struct Geometry {
    track: f32,
    content: f32,
    thumb_height: f32,
}

impl Geometry {
    fn new(track: f32, content: f32) -> Self {
        // Use the viewport height as the minimum scale so short files occupy
        // only the top part of the ruler, just like they do in the source pane.
        let content = content.max(track);
        let thumb_height = (track * track / content).clamp(track.min(12.0), track);
        Self {
            track,
            content,
            thumb_height,
        }
    }

    fn max_offset(self) -> f32 {
        self.content - self.track
    }

    fn thumb_top(self, offset: f32) -> f32 {
        if self.max_offset() > 0.0 {
            (self.track - self.thumb_height) * (offset / self.max_offset()).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    fn offset_at(self, top: f32) -> f32 {
        let travel = self.track - self.thumb_height;
        if travel > 0.0 {
            self.max_offset() * (top / travel).clamp(0.0, 1.0)
        } else if top > 0.0 {
            self.max_offset()
        } else {
            0.0
        }
    }

    fn mark(self, span: &Range<f32>) -> Range<f32> {
        let min_height = self.track.min(2.0);
        let scale = self.track / self.content;
        let top = (span.start * scale)
            .floor()
            .clamp(0.0, self.track - min_height);
        let bottom = (span.end * scale)
            .ceil()
            .clamp(top + min_height, self.track);
        top..bottom
    }
}

#[cfg(test)]
mod tests;
