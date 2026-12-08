use crate::git::{File, search_path};
use eframe::egui::{self, Color32, RichText, Ui, vec2};
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
};

pub(super) const FILE_ROW_HEIGHT: f32 = 18.0;
const DIRECTORY_ICON_WIDTH: f32 = 9.0;
const INDENT_WIDTH_FRACTION: f32 = 0.33;

pub(super) fn compact_rows(ui: &mut Ui, show: impl FnOnce(&mut Ui)) {
    ui.scope(|ui| {
        let spacing = ui.spacing_mut();
        spacing.item_spacing.y = 1.0;
        spacing.button_padding.y = 0.0;
        spacing.interact_size.y = FILE_ROW_HEIGHT;
        show(ui);
    });
}

// Reserve the full tree height, but only render visible rows and one extra
// row at each edge so Tab and Shift+Tab can reach the next offscreen widget.
pub(super) fn show_visible_rows(
    ui: &mut Ui,
    count: usize,
    reveal: Option<usize>,
    show: impl FnOnce(&mut Ui, std::ops::Range<usize>),
) {
    let spacing = ui.spacing().item_spacing.y;
    let step = FILE_ROW_HEIGHT + spacing;
    let top = ui.next_widget_position().y;
    let clip = ui.clip_rect();
    let columns = ui.max_rect().x_range();
    let first = (((clip.top() - top) / step).floor() as usize)
        .saturating_sub(1)
        .min(count);
    let end = (((clip.bottom() - top) / step).ceil() as usize)
        .saturating_add(1)
        .min(count);
    if let Some(index) = reveal {
        let y = top + index as f32 * step;
        if y < clip.top() || y + FILE_ROW_HEIGHT > clip.bottom() {
            ui.scroll_to_rect(
                egui::Rect::from_x_y_ranges(columns, y..=y + FILE_ROW_HEIGHT),
                None,
            );
        }
    }
    if first < end {
        let rect = egui::Rect::from_x_y_ranges(
            columns,
            top + first as f32 * step..=top + end as f32 * step,
        );
        let mut rows = ui.new_child(egui::UiBuilder::new().id_salt("file-rows").max_rect(rect));
        rows.skip_ahead_auto_ids(first);
        show(&mut rows, first..end);
    }
    ui.allocate_space(vec2(0.0, (count as f32 * step - spacing).max(0.0)));
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum FileRow {
    Directory { path: PathBuf, depth: usize },
    File { index: usize, depth: usize },
}

impl FileRow {
    pub(super) fn depth(&self) -> usize {
        match self {
            Self::Directory { depth, .. } | Self::File { depth, .. } => *depth,
        }
    }
}

#[derive(Default)]
struct Directory<'a> {
    files: Vec<(&'a Path, usize)>,
    children: BTreeMap<&'a std::ffi::OsStr, Directory<'a>>,
}

pub(super) fn group_files(files: &[File], search: &str) -> Vec<FileRow> {
    let mut root = Directory::default();
    let search = search.trim().to_lowercase();
    for (index, file) in files.iter().enumerate() {
        let path = Path::new(&file.new_path);
        if !search.is_empty()
            && !search_path(&file.new_path).contains(&search)
            && (file.old_path == file.new_path || !search_path(&file.old_path).contains(&search))
        {
            continue;
        }
        let mut directory = &mut root;
        if let Some(parent) = path.parent() {
            for part in parent.components() {
                directory = directory.children.entry(part.as_os_str()).or_default();
            }
        }
        directory.files.push((path, index));
    }
    let mut rows = Vec::new();
    if !root.files.is_empty() || !root.children.is_empty() {
        root.flatten(PathBuf::new(), 0, &mut rows);
    }
    rows
}

impl Directory<'_> {
    fn flatten(mut self, path: PathBuf, depth: usize, rows: &mut Vec<FileRow>) {
        rows.push(FileRow::Directory {
            path: path.clone(),
            depth,
        });
        self.files.sort_unstable();
        rows.extend(self.files.into_iter().map(|(_, index)| FileRow::File {
            index,
            depth: depth + 1,
        }));
        for (name, child) in self.children {
            child.flatten(path.join(name), depth + 1, rows);
        }
    }
}

pub(super) fn visible_rows<'a>(
    rows: &'a [FileRow],
    collapsed: &'a HashSet<PathBuf>,
) -> impl Iterator<Item = &'a FileRow> {
    let mut hidden_below = None;
    rows.iter().filter(move |row| {
        let depth = row.depth();
        if hidden_below.is_some_and(|parent| depth > parent) {
            return false;
        }
        hidden_below = match row {
            FileRow::Directory { path, depth } if collapsed.contains(path) => Some(*depth),
            _ => None,
        };
        true
    })
}

pub(super) fn toggle_directory(collapsed: &mut HashSet<PathBuf>, path: PathBuf) {
    if !collapsed.remove(&path) {
        collapsed.insert(path);
    }
}

pub(super) fn show_directory_row(
    ui: &mut Ui,
    path: &Path,
    depth: usize,
    collapsed: Option<bool>,
) -> bool {
    let name = path
        .file_name()
        .map_or_else(|| "Repository root".into(), |name| name.to_string_lossy());
    let width = ui.available_width();
    let row = ui
        .horizontal(|ui| {
            ui.set_min_height(FILE_ROW_HEIGHT);
            if depth != 0 {
                ui.add_space(tree_indent(depth - 1, width));
                let (icon, _) = ui.allocate_exact_size(
                    vec2(DIRECTORY_ICON_WIDTH, FILE_ROW_HEIGHT),
                    egui::Sense::hover(),
                );
                let c = icon.center();
                let points = if collapsed == Some(true) {
                    [vec2(-1.5, -3.0), vec2(1.5, 0.0), vec2(-1.5, 3.0)]
                } else {
                    [vec2(-3.0, -1.5), vec2(0.0, 1.5), vec2(3.0, -1.5)]
                };
                ui.painter().line(
                    points.map(|p| c + p).into(),
                    egui::Stroke::new(1.0, ui.visuals().weak_text_color()),
                );
            }
            // Keep the label at its natural width; a full-width add_sized cell centers it.
            ui.add(
                egui::Label::new(RichText::new(name.as_ref()).weak())
                    .selectable(false)
                    .truncate(),
            );
        })
        .response;
    let Some(collapsed) = collapsed.filter(|_| depth != 0) else {
        return false;
    };
    let action = if collapsed { "Expand" } else { "Collapse" };
    let row = ui.interact(
        row.rect,
        ui.make_persistent_id(("directory", path)),
        egui::Sense::click(),
    );
    row.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Button,
            ui.is_enabled(),
            format!("{action} {name}"),
        )
    });
    super::shell::reveal_tab_focus(&row);
    if row.has_focus() {
        super::shell::focus_ring(ui, &row);
    }
    row.on_hover_text(format!("{action} {}", path.display()))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

pub(super) fn paint_tree_guides(ui: &Ui, depth: usize, next_depth: usize) {
    let origin = ui.next_widget_position();
    let stroke = egui::Stroke::new(1.0, ui.visuals().text_color().gamma_multiply(0.14));
    for segment in guide_segments(
        depth,
        next_depth,
        ui.available_width(),
        ui.spacing().item_spacing.y,
    ) {
        ui.painter()
            .line_segment(segment.map(|offset| origin + offset), stroke);
    }
}

fn guide_segments(
    depth: usize,
    next_depth: usize,
    width: f32,
    row_spacing: f32,
) -> impl Iterator<Item = [egui::Vec2; 2]> {
    // The synthetic root has no chevron. Skip capped levels so guides don't
    // overlap each other or the chevrons of deeply nested directories.
    let last_level = if next_depth > depth {
        depth
    } else {
        depth.saturating_sub(1)
    };
    (1..=last_level)
        .map(move |level| (level, tree_indent(level - 1, width)))
        .take_while(move |&(_, indent)| indent < width * INDENT_WIDTH_FRACTION)
        .map(move |(level, indent)| {
            let x = indent + DIRECTORY_ICON_WIDTH / 2.0;
            let top = if level == depth {
                FILE_ROW_HEIGHT / 2.0 + 4.0
            } else {
                0.0
            };
            let bottom = FILE_ROW_HEIGHT + if next_depth > level { row_spacing } else { 0.0 };
            [vec2(x, top), vec2(x, bottom)]
        })
}

pub(super) fn tree_indent(depth: usize, width: f32) -> f32 {
    // Keep names visible even for deep paths in a narrow sidebar.
    (depth as f32 * 12.0).min((width * INDENT_WIDTH_FRACTION).max(0.0))
}

pub(super) fn file_status(status: &str, dark: bool) -> (&'static str, &'static str, Color32) {
    let (badge, label, light, night) = match status.as_bytes().first() {
        Some(b'A') => ("A", "Added", [19, 108, 45], [125, 232, 150]),
        Some(b'M') => ("M", "Modified", [144, 76, 0], [255, 191, 96]),
        Some(b'D') => ("D", "Deleted", [165, 29, 60], [255, 136, 158]),
        Some(b'R') => ("R", "Renamed", [39, 94, 167], [140, 198, 255]),
        Some(b'C') => ("C", "Copied", [0, 108, 110], [119, 224, 221]),
        Some(b'T') => ("T", "File type changed", [110, 56, 164], [210, 169, 255]),
        Some(b'U') => ("U", "Unmerged", [157, 38, 83], [255, 149, 201]),
        Some(b'B') => ("B", "Pairing broken", [130, 72, 33], [245, 171, 132]),
        Some(b'X') => ("X", "Unknown Git status", [85, 85, 85], [183, 183, 183]),
        Some(b'?') => ("?", "Untracked", [85, 85, 85], [183, 183, 183]),
        _ => ("?", "Unknown Git status", [85, 85, 85], [183, 183, 183]),
    };
    let [r, g, b] = if dark { night } else { light };
    (badge, label, Color32::from_rgb(r, g, b))
}

#[cfg(test)]
mod tests;
