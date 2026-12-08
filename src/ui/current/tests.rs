use super::*;
use std::{
    fs,
    process::Command,
    time::{Duration, Instant},
};

#[test]
fn current_file_survives_refresh_and_restores_from_session() -> Result<()> {
    let dir = tempfile::tempdir()?;
    crate::process::run(
        Command::new("/usr/bin/git")
            .args(["init", "-q"])
            .current_dir(dir.path()),
        4096,
    )?;
    let path = dir.path().join("Readme.MD");
    fs::write(&path, "# First heading\n")?;
    let ctx = egui::Context::default();
    let wait = |view: &mut RepoView| {
        let deadline = Instant::now() + Duration::from_secs(5);
        while view.pending.is_some() {
            view.receive(&ctx);
            assert!(
                Instant::now() < deadline,
                "job timed out: {:?}",
                view.pending
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(view.error.is_none(), "{:?}", view.error);
    };
    let assert_file = |view: &RepoView, expected| {
        assert!(view.current.active && !view.show_working_tree);
        assert_eq!(view.current.path.as_deref(), Some(OsStr::new("Readme.MD")));
        assert!(
            matches!(&view.current.preview, Some(Ok(Preview::Text { text, markdown: Some(_), .. })) if text == expected)
        );
    };
    let mut view = RepoView::with_engine(Err("unused".into()));
    view.open(&ctx, dir.path().to_owned());
    wait(&mut view);
    view.select_current_files(&ctx);
    wait(&mut view);
    assert_eq!(view.files.len(), 1);
    view.choose_file(&ctx, 0);
    wait(&mut view);
    assert_file(&view, "# First heading\n");
    fs::write(&path, "# Updated heading\n")?;
    view.refresh(&ctx);
    wait(&mut view);
    assert_file(&view, "# Updated heading\n");
    let saved = view.saved_selection();
    view.select_working_tree(&ctx);
    assert!(!view.current.active && view.show_working_tree);
    view.open_restoring(&ctx, dir.path().to_owned(), Some(saved));
    wait(&mut view);
    assert_file(&view, "# Updated heading\n");
    Ok(())
}

#[test]
fn markdown_renders_a_heading_and_prose_instead_of_source_syntax() {
    let ctx = egui::Context::default();
    let text = "# Rendered Heading\n\nSome readable text.\n\n```rust\nlet count = 3;\nlet next = 4;\n```\n";
    let markdown = Markdown::parse(text);
    let mut cache = CommonMarkCache::default();
    let render = || egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(580.0, 460.0),
        )),
        ..Default::default()
    };
    let mut output = ctx.run_ui(render(), |ui| {
        markdown.show(ui, egui::Id::unique("markdown-test"), &mut cache, text);
    });
    output.textures_delta.clear();
    let mut texts = Vec::new();
    for shape in &output.shapes {
        crate::ui::test_support::collect_text(&shape.shape, &mut texts);
    }
    let heading = texts
        .iter()
        .find(|text| text.galley.text() == "Rendered Heading")
        .expect("rendered heading");
    let body = texts
        .iter()
        .find(|text| text.galley.text() == "Some readable text.")
        .expect("rendered prose");
    assert!(
        heading.galley.job.sections[0].format.font_id.size
            > body.galley.job.sections[0].format.font_id.size
    );
    assert!(body.galley.job.sections[0].format.font_id.size >= 17.0);
    assert!(texts.iter().any(|text| text.galley.text() == "Copy"));
    let code = texts
        .iter()
        .find(|text| text.galley.text() == "let count = 3;\nlet next = 4;")
        .expect("rendered code");
    let sections = &code.galley.job.sections;
    assert!(
        sections
            .iter()
            .all(|section| section.format.line_height == Some(21.0))
    );
    assert!(
        sections
            .windows(2)
            .any(|pair| pair[0].format.color != pair[1].format.color)
    );
}

#[test]
fn source_uses_syntax_colours_without_changing_original_bytes() {
    let text = "const price: number = 12; // café\r\n\r\n";
    let spans = syntax::highlight_source(OsStr::new("example.ts"), text.lines());
    let mut output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
        let job = source_job(ui, text, &spans, None);
        assert_eq!(job.text, text);
        assert!(
            job.sections
                .windows(2)
                .any(|pair| pair[0].format.color != pair[1].format.color)
        );
    });
    output.textures_delta.clear();
}
