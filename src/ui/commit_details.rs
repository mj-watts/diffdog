use crate::git::{Commit, short};
use eframe::egui::{self, RichText, Ui, vec2};

pub(super) fn show_commit_details(
    ui: &mut Ui,
    commit: &Commit,
    mut parent: usize,
    min_files_height: f32,
) -> usize {
    ui.add(
        egui::Label::new(RichText::new(&commit.subject).heading())
            .wrap()
            .selectable(true),
    );
    if commit.parents.len() > 1 {
        egui::ComboBox::from_id_salt("parent")
            .width(ui.available_width())
            .truncate()
            .selected_text(format!(
                "Compare with parent {} · {}",
                parent + 1,
                short(&commit.parents[parent])
            ))
            .show_ui(ui, |ui| {
                for (i, id) in commit.parents.iter().enumerate() {
                    ui.selectable_value(
                        &mut parent,
                        i,
                        format!("Parent {} · {}", i + 1, short(id)),
                    );
                }
            });
    }
    show_metadata(ui, commit);
    let description = reflow_description(&commit.body);
    if description.is_empty() {
        ui.separator();
    } else {
        show_description(ui, &commit.id, &description, min_files_height);
    }
    parent
}

const DIVIDER_HEIGHT: f32 = 8.0;

fn show_description(ui: &mut Ui, commit: &str, text: &str, min_files_height: f32) {
    let height_id = ui.make_persistent_id(("commit-description-height", commit));
    let galley = ui.painter().layout(
        text.to_owned(),
        egui::TextStyle::Body.resolve(ui.style()),
        ui.visuals().text_color(),
        ui.available_width(),
    );
    let natural_height = galley.size().y;
    let max_height = natural_height.min(
        (ui.available_height()
            - min_files_height
            - DIVIDER_HEIGHT
            - ui.spacing().item_spacing.y * 2.0)
            .max(0.0),
    );
    let height = ui
        .data(|data| data.get_temp::<f32>(height_id))
        .map_or(max_height, |height| height.clamp(0.0, max_height));
    if height >= natural_height {
        ui.add(egui::Label::new(galley).extend().selectable(true));
    } else if height > 0.0 {
        egui::ScrollArea::vertical()
            .id_salt(("commit-description", commit))
            .max_height(height)
            .min_scrolled_height(0.0)
            .auto_shrink([false, false])
            .scroll_source(
                egui::scroll_area::ScrollSource::SCROLL_BAR
                    | egui::scroll_area::ScrollSource::MOUSE_WHEEL,
            )
            .show(ui, |ui| {
                ui.add(egui::Label::new(text).wrap().selectable(true))
            });
    }
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), DIVIDER_HEIGHT));
    let handle = ui
        .interact(rect, height_id.with("divider"), egui::Sense::drag())
        .on_hover_and_drag_cursor(egui::CursorIcon::ResizeVertical);
    let visuals = ui.visuals();
    let stroke = if handle.hovered() || handle.dragged() {
        visuals.widgets.hovered.fg_stroke
    } else {
        visuals.widgets.noninteractive.bg_stroke
    };
    ui.painter().hline(rect.x_range(), rect.center().y, stroke);
    let delta = handle.drag_delta().y;
    if delta != 0.0 {
        let next = (height + delta).clamp(0.0, max_height);
        ui.data_mut(|data| {
            if next < max_height {
                data.insert_temp(height_id, next);
            } else {
                data.remove::<f32>(height_id);
            }
        });
        ui.ctx().request_repaint();
    }
}

fn reflow_description(body: &str) -> String {
    body.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn show_metadata(ui: &mut Ui, commit: &Commit) {
    let parents = if commit.parents.is_empty() {
        "None in local history".into()
    } else {
        commit.parents.join("\n")
    };
    let author = format!("{} <{}>", commit.author, commit.author_email);
    let committer = format!("{} <{}>", commit.committer, commit.committer_email);
    let width = ui.available_width();
    egui::Grid::new("commit-metadata")
        .num_columns(2)
        .min_col_width(0.0)
        .spacing(vec2(8.0, 2.0))
        .show(ui, |ui| {
            for (label, value) in [
                ("Commit", commit.id.as_str()),
                ("Parents", &parents),
                ("Author", &author),
                ("Authored", &commit.date),
                ("Committer", &committer),
                ("Committed", &commit.committed_date),
            ] {
                let response = ui.label(RichText::new(label).small().strong());
                let column = (width - 73.0_f32.max(response.rect.width() + 12.0)).max(16.0);
                let format = egui::TextFormat {
                    font_id: egui::TextStyle::Small.resolve(ui.style()),
                    color: ui.visuals().weak_text_color(),
                    ..Default::default()
                };
                let mut job = egui::text::LayoutJob::simple_format(value.to_owned(), format);
                job.wrap.max_width = column;
                job.wrap.break_anywhere = true;
                let galley = ui.painter().layout_job(job);
                ui.add(egui::Label::new(galley).extend().selectable(true));
                ui.end_row();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::test_support::collect_text;

    #[test]
    fn divider_resizes_only_the_description_and_stops_at_its_full_height() {
        let ctx = egui::Context::default();
        let mut divider = egui::Rect::NOTHING;
        let mut frame = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(260.0, 500.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    ui.heading("Fixed title");
                    let id = ui.make_persistent_id(("commit-description-height", "test"));
                    show_description(ui, "test", &"Description text. ".repeat(18), 80.0);
                    divider = ui.ctx().read_response(id.with("divider")).unwrap().rect;
                    ui.label("File list");
                },
            );
            output.textures_delta.clear();
            let y = |needle| {
                let mut texts = Vec::new();
                for shape in &output.shapes {
                    collect_text(&shape.shape, &mut texts);
                }
                texts
                    .into_iter()
                    .find(|t| t.galley.text() == needle)
                    .unwrap()
                    .pos
                    .y
            };
            (divider, y("Fixed title"), y("File list"))
        };
        let (full, title, files) = frame(vec![]);
        let start = full.center();
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(start), button(start, true)]);
        let up = start - vec2(0.0, 45.0);
        frame(vec![egui::Event::PointerMoved(up)]);
        let (shrunk, fixed_title, moved_files) = frame(vec![]);
        assert!(shrunk.center().y < full.center().y - 40.0);
        assert_eq!(fixed_title, title);
        assert!(moved_files < files - 40.0);
        let down = start + vec2(0.0, 60.0);
        frame(vec![egui::Event::PointerMoved(down)]);
        let (restored, fixed_title, restored_files) = frame(vec![button(down, false)]);
        assert_eq!(
            (restored, fixed_title, restored_files),
            (full, title, files)
        );
    }

    #[test]
    fn commit_details_show_the_message_and_all_metadata_in_the_file_pane() {
        let commit = Commit {
            id: "abcd1234".repeat(5),
            parents: vec!["aaaa0000".repeat(5), "bbbb0000".repeat(5)],
            author: "Review Author".into(),
            author_email: "author@example.invalid".into(),
            date: "2026-01-01T00:00:00Z".into(),
            committer: "Review Committer".into(),
            committer_email: "committer@example.invalid".into(),
            committed_date: "2026-01-02T00:00:00Z".into(),
            subject: "Review subject".into(),
            body: "A useful description\r\n  of the change.\n\n".into(),
            file_counts: None,
            changed_paths: None,
        };
        let mut size = egui::Vec2::ZERO;
        let mut output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
            let sidebar = ui.allocate_ui(vec2(220.0, 700.0), |ui| {
                ui.set_width(220.0);
                assert_eq!(show_commit_details(ui, &commit, 1, 60.0), 1);
                ui.label("changed-file.txt");
            });
            size = sidebar.response.rect.size();
        });
        output.textures_delta.clear();
        assert!(size.x <= 221.0, "Sidebar grew to {}", size.x);
        let mut texts = Vec::new();
        for shape in &output.shapes {
            collect_text(&shape.shape, &mut texts);
        }
        let description = "A useful description of the change.";
        for expected in [
            commit.subject.as_str(),
            description,
            &commit.id,
            &commit.parents[0],
            &commit.author_email,
            &commit.committer_email,
            &commit.date,
            &commit.committed_date,
        ] {
            assert!(
                texts
                    .iter()
                    .any(|text| text.galley.text().contains(expected)),
                "Missing {expected}"
            );
        }
        let y = |needle: &str| {
            texts
                .iter()
                .find(|text| text.galley.text().contains(needle))
                .unwrap()
                .pos
                .y
        };
        assert!(y(description) < y("changed-file.txt"));
    }
}
