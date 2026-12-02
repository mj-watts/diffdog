use crate::git::File;
use eframe::egui::{self, Color32, RichText, Ui, vec2};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub(super) const FILE_ROW_HEIGHT: f32 = 26.0;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum FileRow {
    Directory { path: PathBuf, depth: usize },
    File { index: usize, depth: usize },
}

#[derive(Default)]
struct Directory<'a> {
    files: Vec<(&'a Path, usize)>,
    children: BTreeMap<&'a std::ffi::OsStr, Directory<'a>>,
}

pub(super) fn group_files(files: &[File]) -> Vec<FileRow> {
    let mut root = Directory::default();
    for (index, file) in files.iter().enumerate() {
        let path = Path::new(&file.new_path);
        let mut directory = &mut root;
        if let Some(parent) = path.parent() {
            for part in parent.components() {
                directory = directory.children.entry(part.as_os_str()).or_default();
            }
        }
        directory.files.push((path, index));
    }
    let mut rows = Vec::new();
    if !files.is_empty() {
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

pub(super) fn directory_row(ui: &mut Ui, path: &Path, depth: usize) {
    show_directory_row(ui, path, depth, true);
}

pub(super) fn show_directory_row(ui: &mut Ui, path: &Path, depth: usize, truncate: bool) {
    let name = path
        .file_name()
        .map_or_else(|| "Repository root".into(), |name| name.to_string_lossy());
    let width = ui.available_width();
    ui.horizontal(|ui| {
        ui.set_min_height(FILE_ROW_HEIGHT);
        if depth != 0 {
            ui.add_space(if truncate {
                tree_indent(depth - 1, width)
            } else {
                (depth - 1) as f32 * 12.0
            });
            let (icon, _) =
                ui.allocate_exact_size(vec2(9.0, FILE_ROW_HEIGHT), egui::Sense::hover());
            let c = icon.center();
            ui.painter().line(
                vec![
                    c + vec2(-3.0, -1.5),
                    c + vec2(0.0, 1.5),
                    c + vec2(3.0, -1.5),
                ],
                egui::Stroke::new(1.0, ui.visuals().weak_text_color()),
            );
        }
        // Keep the label at its natural width; a full-width add_sized cell centers it.
        let label = egui::Label::new(RichText::new(name.as_ref()).weak());
        ui.add(if truncate {
            label.truncate()
        } else {
            label.extend()
        })
        .on_hover_text(if depth == 0 {
            name
        } else {
            path.to_string_lossy()
        });
    });
}

pub(super) fn tree_indent(depth: usize, width: f32) -> f32 {
    // Keep names visible even for deep paths in a narrow sidebar.
    (depth as f32 * 12.0).min((width * 0.33).max(0.0))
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
mod tests {
    use super::*;
    use crate::ui::test_support::collect_text;

    #[test]
    fn changed_files_group_by_directory_with_renames_under_the_destination() {
        let file = |old: &str, new: &str| File {
            status: "M".into(),
            old_path: old.into(),
            new_path: new.into(),
            old: None,
            new: None,
        };
        let files = [
            file("src/z.rs", "src/z.rs"),
            file("previous/tool.rs", "src/a.rs"),
            file("README.md", "README.md"),
            file("test/fixtures/log.txt", "test/fixtures/log.txt"),
        ];
        assert_eq!(
            group_files(&files),
            [
                FileRow::Directory {
                    path: "".into(),
                    depth: 0
                },
                FileRow::File { index: 2, depth: 1 },
                FileRow::Directory {
                    path: "src".into(),
                    depth: 1
                },
                FileRow::File { index: 1, depth: 2 },
                FileRow::File { index: 0, depth: 2 },
                FileRow::Directory {
                    path: "test".into(),
                    depth: 1
                },
                FileRow::Directory {
                    path: "test/fixtures".into(),
                    depth: 2
                },
                FileRow::File { index: 3, depth: 3 }
            ]
        );
    }

    #[test]
    fn directory_labels_follow_indentation_not_text_width() {
        let mut left = 0.0;
        let mut output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
            ui.allocate_ui(vec2(240.0, 120.0), |ui| {
                ui.set_width(240.0);
                left = ui.next_widget_position().x;
                directory_row(ui, Path::new(""), 0);
                directory_row(ui, Path::new("src"), 1);
                directory_row(ui, Path::new("long-directory-name"), 1);
                directory_row(ui, Path::new("src/nested"), 2);
            });
        });
        output.textures_delta.clear();
        let mut texts = Vec::new();
        for shape in &output.shapes {
            collect_text(&shape.shape, &mut texts);
        }
        let x = |name| {
            texts
                .iter()
                .find(|text| text.galley.text() == name)
                .unwrap()
                .pos
                .x
        };
        assert!((x("Repository root") - left).abs() < 1.0);
        assert_eq!(x("src"), x("long-directory-name"));
        assert!((x("nested") - x("src") - 12.0).abs() < 1.0);
    }

    #[test]
    fn status_colors_remain_distinct_in_both_themes() {
        for dark in [false, true] {
            let statuses = ["M", "A", "D", "R100", "C85", "T", "U", "B", "X"]
                .map(|status| file_status(status, dark));
            assert_eq!(
                statuses.map(|(badge, _, _)| badge),
                ["M", "A", "D", "R", "C", "T", "U", "B", "X"]
            );
            assert_eq!(statuses[3].1, "Renamed");
            for pair in statuses.windows(2) {
                assert_ne!(pair[0].2, pair[1].2);
            }
        }
    }
}
