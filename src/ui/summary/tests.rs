use super::*;
use crate::git::{WorkingContent, WorkingFile};
use std::sync::Arc;

fn select(view: &mut RepoView, path: &str, side: WorkingSide, after: &[u8]) {
    view.clear_diff();
    let file = WorkingFile {
        index: b'M',
        worktree: b'M',
        path: path.into(),
        original: None,
    };
    view.files = vec![file.row()];
    view.working_files = Some(Ok(vec![file]));
    view.file = Some(0);
    view.working_side = side;
    view.working_bytes = Some(Ok(Arc::new(WorkingContent {
        before: Some(b"before".as_slice().into()),
        after: Some(after.into()),
        ..Default::default()
    })));
}

#[test]
fn summaries_follow_the_file_and_side_and_survive_navigation_during_send() {
    let mut view = RepoView::with_engine(Err("Not needed".into()));
    view.show_working_tree = true;
    select(&mut view, "a", WorkingSide::Unstaged, b"first");
    let (key, revision) = view.summary_target().unwrap();
    let (tx, rx) = mpsc::channel();
    view.summary.sending.insert(key, (revision, rx));

    select(&mut view, "b", WorkingSide::Unstaged, b"first");
    let (key, _) = view.summary_target().unwrap();
    tx.send(Ok("A summary".into())).unwrap();
    view.summary.collect(&key);
    assert!(!view.summary.saved.contains_key(&key));

    select(&mut view, "a", WorkingSide::Staged, b"first");
    let (key, _) = view.summary_target().unwrap();
    assert!(!view.summary.sending.contains_key(&key));

    select(&mut view, "a", WorkingSide::Unstaged, b"first");
    let (key, current) = view.summary_target().unwrap();
    view.summary.collect(&key);
    assert_eq!(view.summary.saved[&key].text, "A summary");
    assert_eq!(view.summary.saved[&key].revision, current);

    select(&mut view, "a", WorkingSide::Unstaged, b"second");
    let (key, current) = view.summary_target().unwrap();
    assert_ne!(view.summary.saved[&key].revision, current);
    assert_eq!(view.summary.saved[&key].text, "A summary");
}

#[test]
fn a_failed_regeneration_keeps_the_previous_summary() {
    let mut view = RepoView::with_engine(Err("Not needed".into()));
    view.show_working_tree = true;
    select(&mut view, "a", WorkingSide::Unstaged, b"edited");
    let (key, revision) = view.summary_target().unwrap();
    view.summary.saved.insert(
        key,
        Saved {
            revision,
            text: "Previous".into(),
        },
    );
    let (key, revision) = view.summary_target().unwrap();
    let (tx, rx) = mpsc::channel();
    view.summary.sending.insert(key, (revision, rx));
    tx.send(Err(anyhow::anyhow!("Failed"))).unwrap();
    let (key, _) = view.summary_target().unwrap();
    view.summary.collect(&key);
    assert!(matches!(view.summary.draft, Draft::Error(_)));
    assert_eq!(view.summary.saved[&key].text, "Previous");
}

#[test]
fn summary_renders_large_white_prose_with_a_width_cap() {
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1_100.0, 600.0),
            )),
            ..Default::default()
        },
        |ui| {
            show_summary(
                ui,
                &format!("{}\n\nSecond paragraph.", "A concise summary. ".repeat(12)),
            );
        },
    );
    output.textures_delta.clear();
    let mut texts = Vec::new();
    for shape in &output.shapes {
        super::super::test_support::collect_text(&shape.shape, &mut texts);
    }
    let first = texts
        .iter()
        .find(|text| text.galley.job.text.starts_with("A concise summary."))
        .unwrap();
    let second = texts
        .iter()
        .find(|text| text.galley.job.text == "Second paragraph.")
        .unwrap_or_else(|| {
            panic!(
                "layout: {:?}",
                texts
                    .iter()
                    .map(|t| (
                        &t.galley.job.text,
                        t.galley.rect,
                        t.galley.job.wrap.max_width
                    ))
                    .collect::<Vec<_>>()
            )
        });
    assert!(first.galley.rows.len() > 1);
    assert!(first.galley.rect.width() <= 580.0);
    assert_eq!(first.galley.job.sections[0].format.font_id.size, 16.0);
    assert!(
        first.fallback_color == Color32::WHITE
            || first.galley.job.sections[0].format.color == Color32::WHITE
    );
    assert!(second.pos.y >= first.pos.y + first.galley.rect.height() + 8.0);
}

#[test]
fn formats_wrapped_prose_and_stray_bullets_as_paragraphs() {
    assert_eq!(
        paragraphs("First sentence.\nContinued.\n\nNext paragraph."),
        ["First sentence. Continued.", "Next paragraph."]
    );
    assert_eq!(paragraphs("- First.\n- Second."), ["First.", "Second."]);
}
