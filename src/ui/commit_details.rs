use crate::git::{Commit, short};
use eframe::egui::{self, RichText, Ui, vec2};

pub(super) fn show_commit_details(
    ui: &mut Ui,
    commit: &Commit,
    mut parent: usize,
) -> (egui::Response, usize) {
    let title = ui.add(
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
    if !description.is_empty() {
        ui.add_space(3.0);
        ui.add(egui::Label::new(description).wrap().selectable(true));
    }
    (title, parent)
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
        };
        let mut size = egui::Vec2::ZERO;
        let mut output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
            let sidebar = ui.allocate_ui(vec2(220.0, 700.0), |ui| {
                ui.set_width(220.0);
                assert_eq!(show_commit_details(ui, &commit, 1).1, 1);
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
