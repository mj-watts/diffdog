use super::*;
use crate::{
    git::{Repo, WorkingContent, WorkingFile},
    navigation::Direction,
};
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

fn sample_rows() -> Arc<[Row]> {
    let line = |number, text: &str, changed| Line {
        number,
        text: text.into(),
        changes: if changed { vec![(0, 1)] } else { Vec::new() },
    };
    vec![
        Row {
            old: Some(line(1, "first before", true)),
            new: Some(line(1, "first after", true)),
        },
        Row {
            old: Some(line(2, "unchanged", false)),
            new: Some(line(2, "unchanged", false)),
        },
        Row {
            old: None,
            new: Some(line(3, "inserted", true)),
        },
        Row {
            old: None,
            new: Some(line(4, "also inserted", true)),
        },
    ]
    .into()
}

#[test]
fn chunk_excerpt_contains_only_the_selected_run() {
    let rows = sample_rows();
    let old = OsStr::new("a\nold");
    let new = OsStr::new("a new");
    let patch = chunk_patch(old, new, &rows, 2).unwrap();
    assert_eq!(
        patch,
        "diff --git \"a\\nold\" \"a new\"\n--- \"a\\nold\"\n+++ \"a new\"\n@@ -2,0 +3,2 @@\n+inserted\n+also inserted\n"
    );
    let first = chunk_patch(old, new, &rows, 0).unwrap();
    assert!(first.ends_with("@@ -1,1 +1,1 @@\n-first before\n+first after\n"));
    assert!(chunk_patch(old, new, &rows, 1).is_err());
    assert!(chunk_patch(old, new, &rows, rows.len()).is_err());
}

#[test]
fn shortcut_reviews_file_or_chunk_and_return_sends_only_after_focus() {
    fn frame(view: &mut RepoView, ctx: &egui::Context, events: Vec<egui::Event>) {
        let mut output = ctx.run_ui(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                view.navigate(ui.ctx());
                // Test submission without invoking Claude or contacting the network.
                view.summary_panel_with(ui, |patch| Ok(patch.to_owned()));
            },
        );
        output.textures_delta.clear();
    }
    let key = |key, pressed| egui::Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    for target in [Target::Files, Target::File(0), Target::Diff] {
        let ctx = egui::Context::default();
        let mut view = RepoView::with_engine(Err("unused".into()));
        view.repo = Some(Repo(std::env::current_dir().unwrap()));
        view.show_working_tree = true;
        select(
            &mut view,
            "a.txt",
            WorkingSide::Unstaged,
            b"first after\nunchanged\ninserted\nalso inserted\n",
        );
        view.view = Some(View::Rows {
            label: "test".into(),
            rows: sample_rows(),
        });
        view.keyboard = Some(target);
        let slash = egui::Key::Slash;
        if target == Target::Diff {
            frame(&mut view, &ctx, vec![key(slash, true), key(slash, false)]);
            assert!(matches!(view.summary.draft, Draft::Idle));
        }
        view.arrows.extend(
            [Direction::Down, Direction::Down]
                .into_iter()
                .filter(|_| target == Target::Diff),
        );
        let enter = egui::Key::Enter;
        frame(
            &mut view,
            &ctx,
            vec![key(slash, true), key(slash, false), key(enter, true)],
        );
        assert!(matches!(view.summary.draft, Draft::Preparing(..)));
        // Wait for preparation deterministically, without a live Claude process.
        let Draft::Preparing(revision, receiver) = std::mem::take(&mut view.summary.draft) else {
            unreachable!()
        };
        let patch = receiver
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap()
            .unwrap();
        if target == Target::Diff {
            assert_eq!(view.active_change, Some(2));
            assert!(patch.ends_with("+inserted\n+also inserted\n"));
            assert!(!patch.contains("first after") && !patch.contains("unchanged"));
        } else {
            assert!(patch.contains("first after") && patch.contains("also inserted"));
        }
        view.summary.draft = Draft::Review(revision, patch.clone());
        frame(&mut view, &ctx, vec![key(enter, true)]);
        assert!(view.summary.send_has_focus(&ctx));
        assert!(view.summary.sending.is_empty());
        frame(&mut view, &ctx, vec![key(enter, true)]);
        assert!(view.summary.sending.is_empty(), "held Return must not send");
        frame(&mut view, &ctx, vec![key(enter, false), key(enter, true)]);
        let (summary_key, _) = view.summary_target().unwrap();
        let (_, receiver) = &view.summary.sending[&summary_key];
        assert_eq!(
            receiver
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
                .unwrap(),
            patch
        );
    }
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
