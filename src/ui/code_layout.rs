mod text;

use crate::structural::{Line, Row};
use eframe::egui::{self, Color32, FontId, Galley, Ui, pos2, vec2};
use std::sync::Arc;
use text::{code_job, full_code_job};

const GUTTER: f32 = 43.0;
const MIN_ROW: f32 = 21.0;

pub(super) struct CodeLayout {
    width: f32,
    dark: bool,
    lines: Vec<DisplayRow>,
    height: f32,
}
struct DisplayRow {
    index: Option<usize>,
    y: f32,
    height: f32,
    old: Option<Cell>,
    new: Option<Cell>,
    gap: usize,
}
struct Cell {
    number: usize,
    changed: bool,
    galley: Arc<Galley>,
}

impl CodeLayout {
    pub(super) fn new(ui: &Ui, rows: &[Row], width: f32, full: bool) -> Self {
        Self::build(ui, rows, width, full, None)
    }

    pub(super) fn build(
        ui: &Ui,
        rows: &[Row],
        width: f32,
        full: bool,
        syntax: Option<&[Vec<Vec<crate::syntax::Span>>; 2]>,
    ) -> Self {
        let mut lines = Vec::new();
        let mut height = 0.0;
        let mut gap = 0;
        let code_width = (width / 2.0 - GUTTER - 8.0).max(16.0);
        let dark = ui.visuals().dark_mode;
        let flush_gap = |lines: &mut Vec<_>, height: &mut f32, gap: &mut usize| {
            if *gap > 0 {
                lines.push(DisplayRow {
                    index: None,
                    y: *height,
                    height: MIN_ROW,
                    old: None,
                    new: None,
                    gap: *gap,
                });
                *height += MIN_ROW;
                *gap = 0;
            }
        };
        for (i, row) in rows.iter().enumerate() {
            if !full
                && !rows[i.saturating_sub(4)..(i + 5).min(rows.len())]
                    .iter()
                    .any(Row::changed)
            {
                gap += 1;
                continue;
            }
            flush_gap(&mut lines, &mut height, &mut gap);
            let cell = |line: &Line, before: bool| {
                let normal = ui.visuals().text_color();
                let changed = diff_color(before, dark);
                let job = if let Some(syntax) = syntax {
                    let spans = syntax[usize::from(!before)]
                        .get(line.number - 1)
                        .map_or(&[][..], Vec::as_slice);
                    full_code_job(line, code_width, normal, spans, before, dark)
                } else {
                    code_job(line, code_width, normal, changed)
                };
                Cell {
                    number: line.number,
                    changed: !line.changes.is_empty(),
                    galley: ui.painter().layout_job(job),
                }
            };
            let old = row.old.as_ref().map(|line| cell(line, true));
            let new = row.new.as_ref().map(|line| cell(line, false));
            let row_height = old
                .iter()
                .chain(new.iter())
                .map(|cell| cell.galley.size().y + 4.0)
                .fold(MIN_ROW, f32::max);
            lines.push(DisplayRow {
                index: Some(i),
                y: height,
                height: row_height,
                old,
                new,
                gap: 0,
            });
            height += row_height;
        }
        flush_gap(&mut lines, &mut height, &mut gap);
        Self {
            width,
            dark,
            lines,
            height,
        }
    }

    pub(super) fn needs_rebuild(&self, width: f32, dark: bool) -> bool {
        (self.width - width).abs() >= 0.5 || self.dark != dark
    }

    pub(super) fn row_y(&self, index: usize) -> Option<f32> {
        self.lines
            .iter()
            .find(|line| line.index == Some(index))
            .map(|line| line.y)
    }

    pub(super) fn height(&self) -> f32 {
        self.height
    }

    fn pane_origins(&self, left: f32) -> [f32; 2] {
        [left, left + self.width / 2.0]
    }

    pub(super) fn paint_titles(&self, ui: &mut Ui) {
        let (rect, _) = ui.allocate_exact_size(vec2(self.width, 24.0), egui::Sense::hover());
        let painter = ui.painter_at(rect);
        for (title, x) in ["Before", "After"]
            .into_iter()
            .zip(self.pane_origins(rect.left()))
        {
            painter.text(
                pos2(x + GUTTER, rect.center().y),
                egui::Align2::LEFT_CENTER,
                title,
                FontId::proportional(13.0),
                ui.visuals().text_color(),
            );
        }
    }

    pub(super) fn paint(&self, ui: &mut Ui, viewport: egui::Rect, active: Option<usize>) {
        let (rect, _) = ui.allocate_exact_size(vec2(self.width, self.height), egui::Sense::hover());
        let colors = ui.visuals();
        let painter = ui.painter_at(rect);
        let start = self
            .lines
            .partition_point(|line| line.y + line.height < viewport.min.y);
        let [left, middle] = self.pane_origins(rect.left());
        for row in &self.lines[start..] {
            if row.y > viewport.max.y {
                break;
            }
            let y = rect.top() + row.y;
            let top = pos2(rect.left(), y);
            let row_rect = egui::Rect::from_min_size(top, vec2(self.width, row.height));
            if active.is_some() && row.index == active {
                painter.rect_filled(row_rect, 0.0, colors.widgets.active.weak_bg_fill);
            }
            if row.gap > 0 {
                let color = colors.weak_text_color();
                for x in [9.0, 13.0, 17.0] {
                    painter.circle_filled(top + vec2(x, row.height / 2.0), 1.0, color);
                }
                painter.text(
                    top + vec2(24.0, row.height / 2.0),
                    egui::Align2::LEFT_CENTER,
                    format!("{} aligned rows hidden", row.gap),
                    FontId::proportional(12.0),
                    color,
                );
                continue;
            }
            for (cell, x, before) in [(&row.old, left, true), (&row.new, middle, false)] {
                if let Some(cell) = cell {
                    painter.text(
                        pos2(x + GUTTER - 8.0, y + 2.0),
                        egui::Align2::RIGHT_TOP,
                        cell.number.to_string(),
                        FontId::monospace(12.0),
                        if cell.changed {
                            diff_color(before, self.dark)
                        } else {
                            colors.weak_text_color()
                        },
                    );
                    let cell_clip = egui::Rect::from_min_size(
                        pos2(x + GUTTER, y),
                        vec2(self.width / 2.0 - GUTTER - 5.0, row.height),
                    );
                    painter.with_clip_rect(cell_clip).galley(
                        pos2(x + GUTTER, y + 2.0),
                        cell.galley.clone(),
                        colors.text_color(),
                    );
                } else {
                    painter.circle_filled(
                        pos2(x + GUTTER - 12.0, y + 9.0),
                        1.4,
                        colors.weak_text_color(),
                    );
                }
            }
        }
        painter.vline(
            middle,
            rect.y_range(),
            ui.visuals().widgets.noninteractive.bg_stroke,
        );
    }
}

pub(super) fn diff_color(before: bool, dark: bool) -> Color32 {
    let rgb = Color32::from_rgb;
    match (before, dark) {
        (true, true) => rgb(255, 149, 151),
        (false, true) => rgb(151, 235, 154),
        (true, false) => rgb(153, 32, 50),
        (false, false) => rgb(16, 105, 48),
    }
}

#[cfg(test)]
mod tests;
