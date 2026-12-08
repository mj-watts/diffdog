use super::{
    RepoView,
    file_tree::file_status,
    jobs::{LOADING_HISTORY, REFRESHING},
    shell::{change_accent, focus_ring, reveal_tab_focus},
};
use crate::{
    git::FileCounts,
    navigation::{self, Direction, Target},
};
use eframe::egui::{self, Atom, AtomExt, RichText, ScrollArea, Ui, vec2};

impl RepoView {
    pub(super) fn history_panel(&mut self, ui: &mut Ui) {
        if self.pending == Some(REFRESHING) {
            ui.disable();
        }
        ui.heading("History");
        let mut reference = self.reference;
        let dropdown = egui::ComboBox::from_id_salt("reference")
            .width(ui.available_width())
            .truncate()
            .selected_text(&self.refs[self.reference].name)
            .show_ui(ui, |ui| {
                let mut cursor = self
                    .reference_cursor
                    .unwrap_or(reference)
                    .min(self.refs.len() - 1);
                let direction = ui.input_mut(Direction::consume);
                match direction {
                    Some(Direction::Up) => cursor = cursor.saturating_sub(1),
                    Some(Direction::Down) => cursor = (cursor + 1).min(self.refs.len() - 1),
                    _ => {}
                }
                if ui.input_mut(navigation::activate) {
                    reference = cursor;
                    ui.close();
                }
                for (i, item) in self.refs.iter().enumerate() {
                    let row = ui.selectable_label(i == cursor, &item.name);
                    if direction.is_some() && i == cursor {
                        row.scroll_to_me(None);
                    }
                    if row.clicked() {
                        reference = i;
                        ui.close();
                    }
                }
                self.reference_cursor = Some(cursor);
            });
        self.reference_button = Some(dropdown.response.id);
        if dropdown.inner.is_none() {
            self.reference_cursor = None;
        }
        if dropdown.response.clicked() {
            self.keyboard = Some(Target::Reference);
        }
        if self.keyboard.is_none() && dropdown.response.has_focus() {
            self.file_search.remember_target(Target::Reference);
        }
        if self.keyboard == Some(Target::Reference) {
            if self.reveal_focus {
                dropdown.response.request_focus();
                self.reveal_focus = false;
            }
            focus_ring(ui, &dropdown.response);
        }
        if reference != self.reference {
            self.history(ui.ctx(), reference, false);
        }
        if self.more
            && ui
                .add_enabled(
                    self.pending.is_none(),
                    egui::Button::new("Load older commits"),
                )
                .clicked()
        {
            self.history(ui.ctx(), self.reference, true);
        }
        ui.separator();
        let mut selected = None;
        ScrollArea::vertical()
            .id_salt((
                "commit-list",
                (self.reference != 0).then(|| &self.refs[self.reference].name),
            ))
            .animated(false)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.has_working_tree {
                    let (row, _) =
                        history_row(ui, self.current.active, "Current files", None, "", false);
                    let row = row.on_hover_text("Browse files as they are on disk");
                    if self.keyboard.is_none() && row.has_focus() {
                        self.file_search.remember_target(Target::Current);
                    }
                    if self.keyboard == Some(Target::Current) {
                        focus_ring(ui, &row);
                        if self.reveal_focus {
                            row.request_focus();
                            row.scroll_to_me(None);
                            self.reveal_focus = false;
                        }
                    }
                    if row.clicked() {
                        self.keyboard = Some(Target::Current);
                        self.select_current_files(ui.ctx());
                    }
                    let label = match &self.working_files {
                        Some(Ok(files)) => format!("Working tree ({})", files.len()),
                        _ => "Working tree".into(),
                    };
                    let (row, counts_clicked) = ui
                        .add_enabled_ui(self.pending != Some(LOADING_HISTORY), |ui| {
                            let color =
                                change_accent(ui.visuals().dark_mode || self.show_working_tree);
                            history_row(
                                ui,
                                self.show_working_tree,
                                RichText::new(&label).color(color),
                                self.working_counts,
                                " (staged, unstaged, and untracked)",
                                false,
                            )
                        })
                        .inner;
                    let row = row.on_hover_text(
                        "Staged, unstaged, and untracked files in the current checkout",
                    );
                    if self.keyboard.is_none() && row.has_focus() {
                        self.file_search.remember_target(Target::WorkingTree);
                    }
                    if self.keyboard == Some(Target::WorkingTree) {
                        focus_ring(ui, &row);
                        if self.reveal_focus {
                            row.request_focus();
                            row.scroll_to_me(None);
                            self.reveal_focus = false;
                        }
                    }
                    if row.clicked() || counts_clicked {
                        self.keyboard = Some(Target::WorkingTree);
                        self.select_working_tree(ui.ctx());
                    }
                }
                for (i, commit) in self.commits.iter().enumerate() {
                    let (response, counts_clicked) = history_row(
                        ui,
                        !self.show_working_tree && !self.current.active && self.selected == Some(i),
                        commit.subject.as_str(),
                        commit.file_counts,
                        if commit.parents.len() > 1 {
                            " (compared with first parent)"
                        } else {
                            ""
                        },
                        self.commit_is_dimmed(i),
                    );
                    if self.keyboard.is_none() && response.has_focus() {
                        self.file_search.remember_target(Target::Commit(i));
                    }
                    if self.keyboard == Some(Target::Commit(i)) {
                        focus_ring(ui, &response);
                        if self.reveal_focus {
                            response.request_focus();
                            response.scroll_to_me(None);
                            self.reveal_focus = false;
                        }
                    }
                    if response.clicked() || counts_clicked {
                        self.keyboard = Some(Target::Commit(i));
                        selected = Some(i);
                    }
                }
            });
        if let Some(index) = selected {
            self.select_history_commit(ui.ctx(), index);
        }
    }
}

/// egui's `ComboBox` stores its popup state under the button id with this suffix.
pub(super) fn reference_popup_id(button: egui::Id) -> egui::Id {
    button.with("popup")
}

fn history_row(
    ui: &mut Ui,
    selected: bool,
    subject: impl Into<RichText>,
    counts: Option<FileCounts>,
    counts_context: &str,
    dimmed: bool,
) -> (egui::Response, bool) {
    ui.scope(|ui| {
        if dimmed {
            ui.multiply_opacity(0.58);
        }
        if counts.is_some() {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.spacing_mut().button_padding.y = 3.0;
        }
        let response = title_row(
            ui,
            selected,
            subject,
            if counts.is_some() { 22.0 } else { 26.0 },
        );
        reveal_tab_focus(&response);
        let counts_clicked = counts.is_some_and(|counts| {
            ui.add_space(1.0);
            let clicked = show_counts(ui, counts, counts_context);
            ui.add_space(3.0);
            clicked
        });
        (response, counts_clicked)
    })
    .inner
}

fn title_row(
    ui: &mut Ui,
    selected: bool,
    subject: impl Into<RichText>,
    height: f32,
) -> egui::Response {
    ui.add(
        egui::Button::selectable(
            selected,
            (
                subject
                    .into()
                    .atom_shrink(true)
                    .atom_align(egui::Align2::LEFT_TOP),
                Atom::grow(),
            ),
        )
        .wrap()
        .min_size(vec2(ui.available_width(), height)),
    )
}

fn show_counts(ui: &mut Ui, counts: FileCounts, context: &str) -> bool {
    let FileCounts {
        modified,
        added,
        deleted,
    } = counts;
    let response = ui
        .horizontal_top(|ui| {
            // Size this row to the small labels, not a standard control.
            ui.spacing_mut().interact_size.y = 0.0;
            ui.add_space(ui.spacing().button_padding.x);
            let dark = ui.visuals().dark_mode;
            for (status, count) in [("M", modified), ("A", added), ("D", deleted)] {
                let (badge, _, color) = file_status(status, dark);
                ui.label(
                    RichText::new(format!("{badge} {count}"))
                        .small()
                        .color(color.gamma_multiply(0.75)),
                );
            }
        })
        .response
        .interact(egui::Sense::CLICK);
    response
        .on_hover_text(format!(
            "{modified} modified · {added} added · {deleted} deleted{context}"
        ))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::test_support::collect_text;

    #[test]
    fn nonmatching_commit_rows_paint_muted_text() {
        let mut output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
            history_row(ui, false, "Matching commit", None, "", false);
            history_row(ui, false, "Nonmatching commit", None, "", true);
        });
        output.textures_delta.clear();
        let mut texts = Vec::new();
        for shape in &output.shapes {
            collect_text(&shape.shape, &mut texts);
        }
        let color = |subject| {
            let shape = texts
                .iter()
                .find(|text| text.galley.text() == subject)
                .unwrap();
            shape.override_text_color.unwrap_or(shape.fallback_color)
        };
        assert!(color("Nonmatching commit").a() < color("Matching commit").a());
    }

    #[test]
    fn tab_focus_scrolls_the_commit_list() {
        use crate::git::{Commit, Ref, Repo};

        let ctx = egui::Context::default();
        let mut view = RepoView::with_engine(Err("unused".into()));
        view.repo = Some(Repo(".".into()));
        view.refs = vec![Ref {
            name: "Current checkout".into(),
            target: "a".repeat(40),
        }];
        view.commits = (0..20)
            .map(|i| Commit {
                id: format!("{i:040x}"),
                parents: Vec::new(),
                author: String::new(),
                author_email: String::new(),
                date: String::new(),
                committer: String::new(),
                committer_email: String::new(),
                committed_date: String::new(),
                subject: format!("Commit {i:02}"),
                body: String::new(),
                file_counts: None,
                changed_paths: None,
            })
            .collect();
        view.keyboard = Some(Target::Commit(0));
        view.reveal_focus = true;
        let mut frame = |tab, index| {
            let mut focus = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(200.0, 150.0),
                    )),
                    events: if tab {
                        vec![egui::Event::Key {
                            key: egui::Key::Tab,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        }]
                    } else {
                        Vec::new()
                    },
                    ..Default::default()
                },
                |ui| {
                    view.navigate(ui.ctx());
                    view.history_panel(ui);
                    focus = ctx
                        .memory(|memory| memory.focused())
                        .and_then(|id| ctx.read_response(id));
                },
            );
            output.textures_delta.clear();
            if !tab {
                let rect = focus.expect("commit focus").rect;
                let mut texts = Vec::new();
                for shape in &output.shapes {
                    collect_text(&shape.shape, &mut texts);
                }
                assert!(
                    rect.bottom() <= 150.0
                        && texts
                            .iter()
                            .any(|text| text.galley.text() == format!("Commit {index:02}")
                                && rect.contains(text.pos)),
                    "focused commit {index} not in view"
                );
            }
        };
        frame(false, 0);
        for i in 1..14 {
            frame(true, i);
            frame(false, i);
        }
    }

    #[test]
    fn working_tree_history_row_shows_counts_from_the_latest_snapshot() {
        use crate::git::{Ref, WorkingFile};

        let ctx = egui::Context::default();
        let mut view = RepoView::with_engine(Err("No engine needed".into()));
        view.has_working_tree = true;
        view.refs.push(Ref {
            name: "HEAD".into(),
            target: "HEAD".into(),
        });
        let files = [
            (*b"MM", "edited"),
            (*b"AM", "staged"),
            (*b"??", "new"),
            (*b" D", "removed"),
        ]
        .into_iter()
        .map(|([index, worktree], path)| WorkingFile {
            index,
            worktree,
            path: path.into(),
            original: None,
        })
        .collect();
        let render = |view: &mut RepoView| {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| view.history_panel(ui));
            output.textures_delta.clear();
            let mut texts = Vec::new();
            for shape in &output.shapes {
                collect_text(&shape.shape, &mut texts);
            }
            texts
                .into_iter()
                .map(|text| text.galley.text().to_owned())
                .collect::<Vec<_>>()
        };

        view.apply_working_snapshot(&ctx, Some(Ok(files)), None);
        let texts = render(&mut view);
        for label in ["Working tree (4)", "M 1", "A 2", "D 1"] {
            assert!(
                texts.iter().any(|text| text == label),
                "Missing {label}: {texts:?}"
            );
        }

        view.apply_working_snapshot(&ctx, Some(Ok(Vec::new())), None);
        let texts = render(&mut view);
        for label in ["Working tree (0)", "M 0", "A 0", "D 0"] {
            assert!(
                texts.iter().any(|text| text == label),
                "Missing {label}: {texts:?}"
            );
        }

        view.apply_working_snapshot(&ctx, Some(Err(anyhow::anyhow!("Status unavailable"))), None);
        let texts = render(&mut view);
        assert!(texts.iter().any(|text| text == "Working tree"));
        assert!(!texts.iter().any(|text| text == "M 0"));
    }

    #[test]
    fn history_rows_show_left_aligned_wrapping_subjects() {
        let mut output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
            ui.allocate_ui(vec2(210.0, 120.0), |ui| {
                ui.set_width(210.0);
                let (short, _) = history_row(ui, true, "Short", None, "", false);
                let (long, _) = history_row(ui, false, "This long commit subject wraps instead of being truncated when the history sidebar is narrow", None, "", false);
                assert!(long.rect.height() > short.rect.height());
                assert_eq!(short.rect.width(), long.rect.width());
            });
        });
        output.textures_delta.clear();
        let mut texts = Vec::new();
        for shape in &output.shapes {
            collect_text(&shape.shape, &mut texts);
        }
        let find = |prefix: &str| {
            texts
                .iter()
                .find(|text| text.galley.text().starts_with(prefix))
                .unwrap()
                .pos
        };
        assert_eq!(find("Short").x, find("This long commit subject").x);
        assert_eq!(texts.len(), 2);
    }
}
