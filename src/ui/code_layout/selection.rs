use super::{CodeLayout, DisplayRow, GUTTER, text::source_byte};
use crate::structural::Row;
use eframe::egui::{self, Pos2, Rect, Ui, pos2, text::CCursor, text_selection::CCursorRange};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    Before,
    After,
}

impl Side {
    fn index(self) -> usize {
        usize::from(self == Self::After)
    }
}

#[derive(Clone, Copy, Ord, PartialOrd, Eq, PartialEq)]
struct Point {
    row: usize,
    character: usize,
}

#[derive(Clone, Copy)]
pub(in crate::ui) struct Selection {
    side: Side,
    anchor: Point,
    end: Point,
}

impl Selection {
    fn bounds(self) -> (Point, Point) {
        (self.anchor.min(self.end), self.anchor.max(self.end))
    }

    pub(super) fn range(self, row: usize, side: Side, count: usize) -> Option<CCursorRange> {
        let (start, end) = self.bounds();
        if self.side != side || !(start.row..=end.row).contains(&row) {
            return None;
        }
        let lo = if row == start.row { start.character } else { 0 }.min(count);
        let hi = if row == end.row { end.character } else { count }.min(count);
        (lo < hi).then(|| CCursorRange::two(CCursor::new(lo), CCursor::new(hi)))
    }

    fn copy(self, layout: &CodeLayout, rows: &[Row]) -> Option<String> {
        let (start, end) = self.bounds();
        if start == end {
            return None;
        }
        let mut text = String::new();
        let mut first = true;
        for index in layout.lines.iter().filter_map(|row| row.index) {
            if !(start.row..=end.row).contains(&index) {
                continue;
            }
            let row = &rows[index];
            let line = match self.side {
                Side::Before => &row.old,
                Side::After => &row.new,
            };
            if let Some(line) = line {
                if !first {
                    text.push('\n');
                }
                first = false;
                let from = if index == start.row {
                    source_byte(&line.text, start.character)
                } else {
                    0
                };
                let to = if index == end.row {
                    source_byte(&line.text, end.character)
                } else {
                    line.text.len()
                };
                text.push_str(&line.text[from..to]);
            }
        }
        (!text.is_empty()).then_some(text)
    }
}

impl DisplayRow {
    fn cell(&self, side: Side) -> Option<&super::Cell> {
        match side {
            Side::Before => self.old.as_ref(),
            Side::After => self.new.as_ref(),
        }
    }
}

impl CodeLayout {
    fn selection_point(&self, rect: Rect, pointer: Pos2, side: Side, drag: bool) -> Option<Point> {
        let y = pointer.y - rect.top();
        let x = self.pane_origins(rect.left())[side.index()] + GUTTER;
        let index = self.lines.partition_point(|row| row.y + row.height <= y);
        let row = self.lines.get(index);
        let row = if drag {
            row.filter(|row| row.cell(side).is_some()).or_else(|| {
                let before = self.lines[..index]
                    .iter()
                    .rev()
                    .find(|row| row.cell(side).is_some());
                let after = self.lines[index..]
                    .iter()
                    .find(|row| row.cell(side).is_some());
                match (before, after) {
                    (Some(before), Some(after)) if y - (before.y + before.height) > after.y - y => {
                        Some(after)
                    }
                    (Some(before), _) => Some(before),
                    (_, after) => after,
                }
            })?
        } else {
            row.filter(|row| y >= row.y && pointer.x >= x)?
        };
        let cell = row.cell(side)?;
        let origin = pos2(x, rect.top() + row.y + 2.0);
        let mut relative = pointer - origin;
        if drag && y < row.y {
            relative.x = f32::NEG_INFINITY;
        } else if drag && y >= row.y + row.height {
            relative.x = f32::INFINITY;
        }
        let cursor = cell.galley.cursor_from_pos(relative);
        Some(Point {
            row: row.index?,
            character: cursor.index.0,
        })
    }

    pub(super) fn interact_selection(
        &self,
        ui: &mut Ui,
        id: egui::Id,
        rect: Rect,
        rows: &[Row],
        selection: &mut Option<Selection>,
    ) {
        let hit = rect.intersect(ui.clip_rect());
        if !hit.is_positive() || !ui.is_enabled() {
            return;
        }
        let primary = egui::PointerButton::Primary;
        let side_at = |pos: Pos2| {
            if pos.x < rect.left() + self.width / 2.0 {
                Side::Before
            } else {
                Side::After
            }
        };
        let response = ui.interact(hit, id, egui::Sense::click_and_drag());
        if response.hovered()
            && ui.input(|i| i.pointer.hover_pos()).is_some_and(|pos| {
                self.selection_point(rect, pos, side_at(pos), false)
                    .is_some()
            })
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }
        if response.drag_started_by(primary) {
            *selection = ui.input(|i| i.pointer.press_origin()).and_then(|origin| {
                let side = side_at(origin);
                self.selection_point(rect, origin, side, false)
                    .map(|anchor| Selection {
                        side,
                        anchor,
                        end: anchor,
                    })
            });
            if selection.is_some() {
                response.request_focus();
            }
        } else if response.clicked_by(primary) || response.lost_focus() {
            *selection = None;
        }
        if (response.dragged_by(primary) || response.drag_stopped_by(primary))
            && let Some(selection) = selection
            && let Some(pointer) = ui.input(|i| i.pointer.interact_pos())
        {
            if let Some(end) = self.selection_point(rect, pointer, selection.side, true) {
                selection.end = end;
            }
            if response.dragged_by(primary) {
                let overshoot = pointer.y - pointer.y.clamp(hit.top(), hit.bottom());
                if overshoot != 0.0 {
                    ui.scroll_with_delta(egui::vec2(0.0, (-overshoot * 0.3).clamp(-32.0, 32.0)));
                }
            }
        }
        if response.has_focus()
            && let Some(selection) = *selection
            && ui.input_mut(|i| {
                i.consume_key(egui::Modifiers::COMMAND, egui::Key::C)
                    || i.events.iter().any(|e| matches!(e, egui::Event::Copy))
            })
            && let Some(text) = selection.copy(self, rows)
        {
            ui.ctx().copy_text(text);
        }
    }
}
