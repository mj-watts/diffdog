use super::shell::{TOOLBAR_ICON_SIZE, change_accent, toolbar_icon};
use eframe::egui::{self, Color32, FontId, Rect, Response, Sense, Ui, pos2, vec2};
use std::path::Path;

mod attention;
pub(super) use attention::{Attention, Indicator};

const HEIGHT: f32 = 32.0;
const MIN_WIDTH: f32 = 168.0;
const MAX_WIDTH: f32 = 230.0;
const GAP: f32 = 3.0;

pub(super) struct TabLabel<'a> {
    pub id: u64,
    pub path: Option<&'a Path>,
    pub changes: usize,
    pub indicator: Indicator,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Open,
    FindFiles,
    NewTab,
    NewTabAndOpen,
    Select(usize),
    Close(usize),
    Cycle(isize),
    First,
    Last,
}

#[derive(Default)]
pub(super) struct StripResponse {
    pub action: Option<Action>,
    pub tab_buttons: Vec<egui::Id>,
    pub controls: Vec<egui::Id>,
}

pub(super) fn show<'a>(
    ui: &mut Ui,
    tabs: impl ExactSizeIterator<Item = TabLabel<'a>>,
    active: usize,
    reveal_selected: bool,
    focus_selected: bool,
) -> StripResponse {
    let mut result = StripResponse::default();
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let open = ui
            .allocate_ui_with_layout(
                vec2(TOOLBAR_ICON_SIZE, HEIGHT),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    toolbar_icon(
                        ui,
                        "Open repository in new tab",
                        "Open Repository… (⌘O)",
                        |painter, center, stroke| {
                            let horizontal = vec2(5.5, 0.0);
                            let vertical = vec2(0.0, 5.5);
                            painter
                                .line_segment([center - horizontal, center + horizontal], stroke);
                            painter.line_segment([center - vertical, center + vertical], stroke);
                        },
                    )
                },
            )
            .inner;
        result.controls.push(open.id);
        if open.clicked() {
            result.action = Some(Action::Open);
        }
        let count = tabs.len();
        let width = tab_width(ui.available_width(), count);
        let mut end = None;
        let area = egui::ScrollArea::horizontal()
            .id_salt("repository-tab-scroll")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = GAP;
                    ui.set_min_height(HEIGHT);
                    for (index, tab) in tabs.enumerate() {
                        let selected = index == active;
                        let (body, close) = tab_button(ui, tab, index, width, selected);
                        end = Some(close.rect.right());
                        result.tab_buttons.push(body.id);
                        result.controls.extend([body.id, close.id]);
                        if selected && focus_selected {
                            body.request_focus();
                        }
                        if (selected && reveal_selected)
                            || body.gained_focus()
                            || close.gained_focus()
                        {
                            body.scroll_to_me(None);
                        }
                        if body.clicked() {
                            result.action = Some(Action::Select(index));
                        } else if close.clicked() || body.clicked_by(egui::PointerButton::Middle) {
                            result.action = Some(Action::Close(index));
                        }
                    }
                });
            });
        let mut blank = area.inner_rect;
        blank.min.x = end.map_or(blank.left(), |right| right.max(blank.left()));
        if blank.width() > 0.0 {
            let response = ui.interact(
                blank,
                ui.make_persistent_id("empty-tab-strip"),
                Sense::CLICK,
            );
            if response.double_clicked() {
                result.action = Some(Action::NewTabAndOpen);
            }
        }
    });
    result
}

fn tab_width(available: f32, count: usize) -> f32 {
    let count = count.max(1) as f32;
    ((available - GAP * (count - 1.0)) / count).clamp(MIN_WIDTH, MAX_WIDTH)
}

fn tab_title(path: &Path) -> std::borrow::Cow<'_, str> {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
}

fn tab_button(
    ui: &mut Ui,
    tab: TabLabel<'_>,
    index: usize,
    width: f32,
    selected: bool,
) -> (Response, Response) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, HEIGHT), Sense::hover());
    let close_rect = Rect::from_min_max(pos2(rect.right() - HEIGHT, rect.top()), rect.max);
    let body_rect = Rect::from_min_max(rect.min, pos2(close_rect.left(), rect.bottom()));
    let body = ui.interact(
        body_rect,
        ui.make_persistent_id(("tab", tab.id)),
        Sense::click(),
    );
    let close = ui.interact(
        close_rect,
        ui.make_persistent_id(("close-tab", tab.id)),
        Sense::click(),
    );
    let title = tab.path.map_or_else(|| "New Tab".into(), tab_title);
    let mut label = if tab.changes == 0 {
        title.to_string()
    } else {
        format!("{title}, {} changed files", tab.changes)
    };
    if tab.indicator.bell > 0.0 {
        label.push_str(", repository changes detected");
    }
    body.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, selected, &label));
    close.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Close {title}"))
    });
    if ui.is_rect_visible(rect) {
        let visuals = ui.visuals();
        let fill = if selected {
            visuals.selection.bg_fill
        } else if body.hovered() || close.hovered() {
            visuals.widgets.hovered.weak_bg_fill
        } else {
            visuals.widgets.inactive.weak_bg_fill
        };
        let fill = fill.lerp_to_gamma(Color32::WHITE, tab.indicator.flash);
        let painter = ui.painter_at(rect);
        let color = if selected {
            visuals.selection.stroke.color
        } else {
            visuals.text_color()
        };
        let color = color.lerp_to_gamma(Color32::from_gray(24), tab.indicator.flash);
        painter.rect_filled(rect, 5, fill);
        if close.hovered() {
            painter.rect_filled(
                close_rect.shrink(4.0),
                4,
                visuals.widgets.hovered.weak_bg_fill,
            );
        }
        let center = close_rect.center();
        let stroke = egui::Stroke::new(
            1.3,
            if close.hovered() {
                visuals
                    .text_color()
                    .lerp_to_gamma(Color32::from_gray(24), tab.indicator.flash)
            } else {
                color
            },
        );
        painter.line_segment([center - vec2(3.5, 3.5), center + vec2(3.5, 3.5)], stroke);
        painter.line_segment([center - vec2(3.5, -3.5), center + vec2(3.5, -3.5)], stroke);
        let mut left = rect.left() + 10.0;
        let mut right = body_rect.right() - 3.0;
        if tab.indicator.bell > 0.0 {
            let bell = color.gamma_multiply(tab.indicator.bell);
            paint_bell(&painter, pos2(right - 7.0, rect.center().y), bell);
            right -= 19.0;
        }
        if index < 9 {
            let shortcut = painter.layout_no_wrap(
                format!("⌘{}", index + 1),
                FontId::proportional(12.0),
                color,
            );
            left += paint_text(&painter, &shortcut, left, rect.center().y) + 7.0;
        }
        let badge = (tab.changes != 0).then(|| {
            let orange = change_accent(visuals.dark_mode || selected)
                .lerp_to_gamma(change_accent(false), tab.indicator.flash);
            painter.layout_no_wrap(tab.changes.to_string(), FontId::proportional(12.0), orange)
        });
        let badge_space = badge.as_ref().map_or(0.0, |badge| badge.size().x + 6.0);
        let title = layout_title(&painter, &title, color, right - left - badge_space);
        let title_width = paint_text(&painter, &title, left, rect.center().y);
        if let Some(badge) = badge {
            paint_text(&painter, &badge, left + title_width + 6.0, rect.center().y);
        }
        for response in [&body, &close] {
            if response.has_focus() {
                super::shell::focus_ring(ui, response);
            }
        }
    }
    let tooltip = match tab.path {
        None => "No repository open".into(),
        Some(path) if tab.changes == 0 => path.display().to_string(),
        Some(path) => format!(
            "{}\n{} changed {}",
            path.display(),
            tab.changes,
            if tab.changes == 1 { "file" } else { "files" }
        ),
    };
    (
        body.on_hover_text(tooltip),
        close.on_hover_text("Close tab"),
    )
}

fn paint_bell(painter: &egui::Painter, center: egui::Pos2, color: Color32) {
    let outline = [
        (-5.0, 3.0),
        (-3.5, 1.0),
        (-3.5, -1.5),
        (-2.5, -3.5),
        (0.0, -4.5),
        (2.5, -3.5),
        (3.5, -1.5),
        (3.5, 1.0),
        (5.0, 3.0),
        (-5.0, 3.0),
    ];
    painter.add(egui::Shape::line(
        outline.map(|(x, y)| center + vec2(x, y)).to_vec(),
        egui::Stroke::new(1.3, color),
    ));
    painter.circle_filled(center + vec2(0.0, 5.0), 1.1, color);
}

fn layout_title(
    painter: &egui::Painter,
    title: &str,
    color: Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    // Directory names can contain newlines; keep the tab label on one line.
    let mut job = egui::text::LayoutJob::simple_singleline(
        title.replace(['\r', '\n'], " "),
        FontId::proportional(14.0),
        color,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
    painter.layout_job(job)
}

fn paint_text(painter: &egui::Painter, text: &std::sync::Arc<egui::Galley>, x: f32, y: f32) -> f32 {
    painter.galley(
        pos2(x, y - text.size().y / 2.0),
        text.clone(),
        Color32::PLACEHOLDER,
    );
    text.size().x
}

#[cfg(test)]
mod tests;
