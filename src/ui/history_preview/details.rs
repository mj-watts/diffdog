use super::PreviewResult;
use crate::{
    git::{Commit, short},
    ui::file_tree::{FILE_ROW_HEIGHT, FileRow, file_status, show_directory_row},
};
use eframe::egui::{self, FontId, RichText, ScrollArea, TextFormat, Ui, text::LayoutJob, vec2};
use std::path::Path;

pub(in crate::ui) fn show_commit_preview(
    ui: &mut Ui,
    commit: &Commit,
    changes: Option<&PreviewResult>,
) -> bool {
    let size = ui.available_size_before_wrap();
    ui.set_min_size(size);
    ui.horizontal(|ui| {
        ui.strong("Commit details");
    });
    let open = ui.button("View commit").clicked();
    ScrollArea::vertical()
        .id_salt(("preview-details", &commit.id))
        .max_height((size.y * 0.46).max(60.0))
        .auto_shrink([false, true])
        .show(ui, |ui| {
            commit_metadata(ui, commit);
            ui.separator();
            ui.add(
                egui::Label::new(RichText::new(&commit.subject).strong())
                    .wrap()
                    .selectable(true),
            );
            if !commit.body.trim().is_empty() {
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(commit.body.trim_end())
                        .wrap()
                        .selectable(true),
                );
            }
        });
    ui.separator();
    match changes {
        None => {
            ui.strong("Changed files");
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Loading…");
            });
        }
        Some(Err(error)) => {
            ui.strong("Changed files");
            preview_text(ui, error, 4);
        }
        Some(Ok(changes)) => {
            ui.strong(format!("Changed files ({})", changes.files.len()));
            if commit.parents.len() > 1 {
                ui.weak(format!(
                    "Compared with first parent {}",
                    short(&commit.parents[0])
                ));
            }
            if changes.files.is_empty() {
                ui.weak("No files changed.");
            }
            ScrollArea::both()
                .id_salt(("preview-file-tree", &commit.id))
                .auto_shrink([false, false])
                .show_rows(ui, FILE_ROW_HEIGHT, changes.rows.len(), |ui, range| {
                    for row in &changes.rows[range] {
                        match row {
                            FileRow::Directory { path, depth } => {
                                show_directory_row(ui, path, *depth, false)
                            }
                            FileRow::File { index, depth } => {
                                let file = &changes.files[*index];
                                let name = Path::new(&file.new_path)
                                    .file_name()
                                    .unwrap_or(&file.new_path)
                                    .to_string_lossy();
                                let (badge, status, color) =
                                    file_status(&file.status, ui.visuals().dark_mode);
                                ui.horizontal(|ui| {
                                    ui.set_min_height(FILE_ROW_HEIGHT);
                                    ui.add_space(*depth as f32 * 12.0);
                                    ui.label(
                                        RichText::new(badge).monospace().strong().color(color),
                                    )
                                    .on_hover_text(status);
                                    ui.add(egui::Label::new(name.as_ref()).extend())
                                        .on_hover_text(file.label());
                                });
                            }
                        }
                    }
                });
        }
    }
    open
}

fn commit_metadata(ui: &mut Ui, commit: &Commit) {
    let parents = if commit.parents.is_empty() {
        "No parent in local history".into()
    } else {
        commit.parents.join("\n")
    };
    let width = ui.available_width();
    let fields = [
        ("Commit", commit.id.as_str()),
        ("Parents", &parents),
        (
            "Author",
            &format!("{} <{}>", commit.author, commit.author_email),
        ),
        ("Authored", &commit.date),
        (
            "Committer",
            &format!("{} <{}>", commit.committer, commit.committer_email),
        ),
        ("Committed", &commit.committed_date),
    ];
    egui::Grid::new("commit-metadata")
        .num_columns(2)
        .min_col_width(0.0)
        .spacing(vec2(12.0, 4.0))
        .show(ui, |ui| {
            for (name, value) in fields {
                ui.add(egui::Label::new(RichText::new(name).strong()).extend());
                preview_text_at(ui, value, 3, (width - 83.0).max(40.0));
                ui.end_row();
            }
        });
}

fn preview_text(ui: &mut Ui, text: &str, max_rows: usize) {
    preview_text_at(ui, text, max_rows, ui.available_width());
}

fn preview_text_at(ui: &mut Ui, text: &str, max_rows: usize, width: f32) {
    // Bound work before laying out exceptionally long commit messages or paths.
    let mut end = text.len().min(4096);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut layout = LayoutJob::default();
    layout.wrap.max_width = width;
    layout.wrap.max_rows = max_rows;
    let format = TextFormat {
        font_id: FontId::proportional(13.0),
        color: ui.visuals().text_color(),
        ..Default::default()
    };
    layout.append(&text[..end], 0.0, format.clone());
    if end != text.len() {
        layout.append("…", 0.0, format);
    }
    let galley = ui.painter().layout_job(layout);
    ui.add(egui::Label::new(galley).extend());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        git::File,
        ui::{history_preview::PreviewFiles, test_support::collect_text},
    };

    #[test]
    fn hover_preview_shows_commit_details_and_changed_file_statuses() {
        let commit = Commit {
            id: "abcd1234".repeat(5),
            parents: vec!["1234abcd".repeat(5), "aaaa0000".repeat(5)],
            author: "Review Author".into(),
            author_email: "author@example.invalid".into(),
            date: "2026-01-01T00:00:00Z".into(),
            committer: "Review Committer".into(),
            committer_email: "committer@example.invalid".into(),
            committed_date: "2026-01-02T00:00:00Z".into(),
            subject: "Review subject".into(),
            body: "A useful description of the change.".into(),
        };
        let file = |status: &str, path: &str| File {
            status: status.into(),
            old_path: path.into(),
            new_path: path.into(),
            old: None,
            new: None,
        };
        let files = Ok(PreviewFiles::new(vec![
            file("M", "src/modified.rs"),
            file("A", "src/added.rs"),
            file("D", "src/deleted.rs"),
            file("A", &format!("src/{}.rs", "long-file-name-".repeat(24))),
        ]));
        let mut output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
            let preview = ui.allocate_ui_with_layout(
                vec2(600.0, 650.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_max_size(vec2(600.0, 650.0));
                    show_commit_preview(ui, &commit, Some(&files))
                },
            );
            assert!(!preview.inner);
            assert!(
                preview.response.rect.width() <= 603.0 && preview.response.rect.height() <= 653.0,
                "Unexpected preview size: {:?}",
                preview.response.rect
            );
        });
        output.textures_delta.clear();
        let mut texts = Vec::new();
        for shape in &output.shapes {
            collect_text(&shape.shape, &mut texts);
        }
        for expected in [
            "Review subject",
            "A useful description",
            "author@example.invalid",
            "committer@example.invalid",
            "first parent 1234abcd",
            "Changed files (4)",
            "Repository root",
            "src",
            "modified.rs",
            "added.rs",
            "deleted.rs",
            "M",
            "A",
            "D",
        ] {
            assert!(
                texts
                    .iter()
                    .any(|text| text.galley.text().contains(expected)),
                "Missing {expected}"
            );
        }
        let x = |starts: &str| {
            texts
                .iter()
                .find(|text| text.galley.text().starts_with(starts))
                .unwrap()
                .pos
                .x
        };
        assert_eq!(x("Commit"), x("Authored"));
        assert_eq!(x("abcd1234"), x("Review Author"));
        let y = |starts: &str| {
            texts
                .iter()
                .find(|text| text.galley.text().starts_with(starts))
                .unwrap()
                .pos
                .y
        };
        assert_eq!(x("Changed files"), x("Commit details"));
        assert!(y("Changed files") > y("A useful description"));
    }
}
