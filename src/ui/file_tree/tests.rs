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
        group_files(&files, ""),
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
fn virtual_rows_reveal_selection_below_a_fixed_header() {
    let ctx = egui::Context::default();
    let mut visible = Vec::new();
    let mut frame = |reveal| {
        visible.clear();
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(250.0, 240.0),
                )),
                ..Default::default()
            },
            |ui| {
                ui.heading("Fixed header");
                ui.add_space(70.0);
                egui::ScrollArea::vertical()
                    .id_salt("test-files")
                    .show(ui, |ui| {
                        compact_rows(ui, |ui| {
                            show_visible_rows(ui, 1000, reveal, |ui, range| {
                                for index in range {
                                    visible.push(index);
                                    ui.allocate_space(vec2(100.0, FILE_ROW_HEIGHT));
                                }
                            })
                        });
                    });
            },
        )
        .textures_delta
        .clear();
        visible.clone()
    };
    assert!(frame(None).contains(&0));
    frame(Some(500));
    let rows = (0..60)
        .find_map(|_| {
            let visible = frame(None);
            visible.contains(&500).then_some(visible)
        })
        .expect("scroll reaches the revealed row");
    assert!(rows.len() < 20);
}

#[test]
fn compact_directory_rows_toggle_on_click() {
    let ctx = egui::Context::default();
    let mut clicked = false;
    let mut rect = egui::Rect::NOTHING;
    let mut frame = |events| {
        ctx.run_ui(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                compact_rows(ui, |ui| {
                    let path = Path::new("src");
                    clicked = show_directory_row(ui, path, 1, Some(false));
                    rect = ui
                        .ctx()
                        .read_response(ui.make_persistent_id(("directory", path)))
                        .unwrap()
                        .rect;
                    assert_eq!(ui.spacing().item_spacing.y, 1.0);
                });
            },
        )
        .textures_delta
        .clear();
        (clicked, rect)
    };
    let (_, row) = frame(vec![]);
    assert_eq!(row.height(), FILE_ROW_HEIGHT);
    let pos = row.center();
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    assert!(!frame(vec![egui::Event::PointerMoved(pos), button(true)]).0);
    assert!(frame(vec![button(false)]).0);
}

#[test]
fn collapsing_a_directory_hides_only_its_descendants() {
    let rows = [
        FileRow::Directory {
            path: "".into(),
            depth: 0,
        },
        FileRow::Directory {
            path: "src".into(),
            depth: 1,
        },
        FileRow::File { index: 0, depth: 2 },
        FileRow::Directory {
            path: "src/nested".into(),
            depth: 2,
        },
        FileRow::File { index: 1, depth: 3 },
        FileRow::Directory {
            path: "tests".into(),
            depth: 1,
        },
        FileRow::File { index: 2, depth: 2 },
    ];
    let mut collapsed = HashSet::new();
    assert_eq!(visible_rows(&rows, &collapsed).count(), rows.len());
    toggle_directory(&mut collapsed, "src/nested".into());
    toggle_directory(&mut collapsed, "src".into());
    assert_eq!(
        visible_rows(&rows, &collapsed).collect::<Vec<_>>(),
        [&rows[0], &rows[1], &rows[5], &rows[6]]
    );
    toggle_directory(&mut collapsed, "src".into());
    assert_eq!(
        visible_rows(&rows, &collapsed).collect::<Vec<_>>(),
        [&rows[0], &rows[1], &rows[2], &rows[3], &rows[5], &rows[6]]
    );
}

#[test]
fn guides_start_below_chevrons_and_end_at_subtree_boundaries() {
    let guides = |depth, next| guide_segments(depth, next, 240.0, 1.0).collect::<Vec<_>>();
    assert!(guides(0, 1).is_empty()); // Synthetic root.
    assert!(guides(1, 1).is_empty()); // Collapsed folder, then sibling.
    assert_eq!(guides(1, 2), [[vec2(4.5, 13.0), vec2(4.5, 19.0)]]);
    assert_eq!(
        guides(2, 3),
        [
            [vec2(4.5, 0.0), vec2(4.5, 19.0)],
            [vec2(16.5, 13.0), vec2(16.5, 19.0)],
        ]
    );
    assert_eq!(
        guides(3, 2),
        [
            [vec2(4.5, 0.0), vec2(4.5, 19.0)],
            [vec2(16.5, 0.0), vec2(16.5, 18.0)],
        ]
    );
    assert_eq!(guide_segments(20, 20, 60.0, 1.0).count(), 2);
}

#[test]
fn directory_labels_follow_indentation_not_text_width() {
    let mut left = 0.0;
    let mut output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
        ui.allocate_ui(vec2(240.0, 120.0), |ui| {
            ui.set_width(240.0);
            left = ui.next_widget_position().x;
            show_directory_row(ui, Path::new(""), 0, None);
            show_directory_row(ui, Path::new("src"), 1, Some(false));
            show_directory_row(ui, Path::new("long-directory-name"), 1, Some(false));
            show_directory_row(ui, Path::new("src/nested"), 2, Some(false));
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
