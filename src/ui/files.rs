use super::{
    RepoView,
    commit_details::show_commit_details,
    editor::{self, FileAction},
    file_tree::{
        FILE_ROW_HEIGHT, FileRow, compact_rows, file_status, group_files, paint_tree_guides,
        show_directory_row, show_visible_rows, toggle_directory, tree_indent, visible_rows,
    },
    jobs::REFRESHING,
    shell::{change_accent, focus_ring, reveal_tab_focus},
    working_tree::working_status,
};
use crate::{git::File, navigation::Target};
use eframe::egui::{self, Atom, AtomExt, RichText, ScrollArea, Ui, vec2};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::LazyLock,
};

#[derive(Default)]
pub(super) struct FileSearch {
    query: String,
    rows: Vec<FileRow>,
    dimmed_commits: Vec<bool>,
    input_id: Option<egui::Id>,
    focus_requested: bool,
    return_target: Option<Target>,
}

impl FileSearch {
    fn active(&self) -> bool {
        !self.query.trim().is_empty()
    }

    pub(super) fn remember_target(&mut self, target: Target) {
        self.return_target = Some(target);
    }

    pub(super) fn has_focus(&self, ctx: &egui::Context) -> bool {
        self.input_id
            .is_some_and(|id| ctx.memory(|m| m.has_focus(id)))
    }
}

impl RepoView {
    pub(super) fn set_files(&mut self, files: Vec<File>) {
        self.file_rows = group_files(&files, "");
        self.files = files;
        self.refresh_file_search();
    }

    pub(super) fn saved_file_query(&self) -> String {
        self.file_search.query.clone()
    }

    pub(super) fn restore_file_query(&mut self, query: String) {
        self.file_search.query = query;
        self.refresh_file_search();
        self.refresh_history_search();
    }

    pub(super) fn file_matches_search(&self, index: usize) -> bool {
        !self.file_search.active()
            || self
                .file_search
                .rows
                .iter()
                .any(|row| matches!(row, FileRow::File { index: found, .. } if *found == index))
    }

    pub(super) fn commit_is_dimmed(&self, index: usize) -> bool {
        self.file_search
            .dimmed_commits
            .get(index)
            .copied()
            .unwrap_or(false)
    }

    pub(super) fn refresh_history_search(&mut self) {
        let query = self.file_search.query.trim().to_lowercase();
        self.file_search.dimmed_commits.clear();
        if query.is_empty() {
            return;
        }
        self.file_search.dimmed_commits = self
            .commits
            .iter()
            .map(|commit| {
                commit
                    .changed_paths
                    .as_ref()
                    .is_some_and(|paths| !paths.iter().any(|path| path.contains(&query)))
            })
            .collect();
    }

    fn refresh_file_search(&mut self) {
        self.file_search.rows = if self.file_search.active() {
            group_files(&self.files, &self.file_search.query)
        } else {
            Vec::new()
        };
    }

    pub(super) fn visible_file_rows(&self) -> impl Iterator<Item = &FileRow> {
        static EXPANDED: LazyLock<HashSet<PathBuf>> = LazyLock::new(HashSet::new);
        let (rows, collapsed) = if self.file_search.active() {
            (&self.file_search.rows, &*EXPANDED)
        } else {
            (&self.file_rows, &self.collapsed_dirs)
        };
        visible_rows(rows, collapsed)
    }

    pub(super) fn pause_pane_navigation(&mut self) {
        if let Some(target) = self.keyboard.take() {
            self.file_search.remember_target(target);
        }
        self.summary.cancel_auto_focus();
    }

    pub(super) fn focus_file_search(&mut self, ctx: &egui::Context) {
        self.pause_pane_navigation();
        if let Some(id) = self.file_search.input_id {
            ctx.memory_mut(|m| m.request_focus(id));
        } else {
            self.file_search.focus_requested = true;
        }
        ctx.request_repaint();
    }

    pub(super) fn intercept_search_escape(
        &mut self,
        ctx: &egui::Context,
        raw: &mut egui::RawInput,
    ) {
        let Some(id) = self
            .file_search
            .input_id
            .filter(|id| ctx.memory(|m| m.has_focus(*id)))
        else {
            return;
        };
        let mut escaped = false;
        raw.events.retain(|event| {
            if matches!(event, egui::Event::Key { key: egui::Key::Escape, pressed: true, modifiers, .. } if modifiers.is_none()) {
                escaped = true;
                false
            } else {
                true
            }
        });
        if !escaped {
            return;
        }
        ctx.memory_mut(|m| m.surrender_focus(id));
        let target = match self.file_search.return_target {
            Some(Target::File(index)) if !self.visible_files().any(|i| i == index) => self
                .file
                .filter(|index| self.visible_files().any(|i| i == *index))
                .or_else(|| self.visible_files().next())
                .map_or(Target::Files, Target::File),
            Some(Target::Commit(index)) if index >= self.commits.len() => self
                .selected
                .filter(|index| *index < self.commits.len())
                .map_or(Target::Reference, Target::Commit),
            target => target.unwrap_or(Target::Files),
        };
        self.keyboard = Some(target);
        self.reveal_focus = true;
        ctx.request_repaint();
    }

    fn file_search_bar(&mut self, ui: &mut Ui) -> bool {
        let id = ui.make_persistent_id("file-search-input");
        if std::mem::take(&mut self.file_search.focus_requested) {
            ui.memory_mut(|m| m.request_focus(id));
        }
        let (search, clear) = ui
            .horizontal(|ui| {
                let icon_width = ui.spacing().interact_size.y.max(24.0);
                let text_width =
                    (ui.available_width() - icon_width - ui.spacing().item_spacing.x).max(0.0);
                let search = ui
                    .add_sized(
                        [text_width, icon_width],
                        egui::TextEdit::singleline(&mut self.file_search.query)
                            .id(id)
                            .hint_text("Search files by name or path…")
                            .desired_width(text_width),
                    )
                    .on_hover_text("Find files (⌘F)");
                let enabled = !self.file_search.query.is_empty();
                let clear = ui
                    .scope(|ui| {
                        ui.spacing_mut().button_padding.x = 0.0;
                        ui.add_enabled(
                            enabled,
                            egui::Button::new("×").min_size(vec2(icon_width, icon_width)),
                        )
                    })
                    .inner
                    .on_hover_text("Clear file search");
                clear.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, enabled, "Clear file search")
                });
                (search, clear.clicked())
            })
            .inner;
        self.file_search.input_id = Some(search.id);
        if search.gained_focus() || clear {
            self.pause_pane_navigation();
        }
        if clear {
            self.file_search.query.clear();
            search.request_focus();
        }
        let changed = search.changed() || clear;
        if changed {
            self.refresh_file_search();
            self.refresh_history_search();
            ui.ctx().request_repaint();
        }
        let submit = !clear
            && self.pending != Some(REFRESHING)
            && (search.has_focus() || search.lost_focus())
            && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if submit {
            let first = self.visible_file_rows().find_map(|row| match row {
                FileRow::File { index, .. } => Some(*index),
                _ => None,
            });
            if let Some(index) = first {
                search.surrender_focus();
                self.keyboard = Some(Target::File(index));
                self.reveal_focus = true;
                self.choose_file(ui.ctx(), index);
            }
        }
        changed
    }

    pub(super) fn files_panel(&mut self, ui: &mut Ui) {
        let search_changed = self.file_search_bar(ui);
        ui.separator();
        if self.pending == Some(REFRESHING) {
            ui.disable();
        }
        let commit = (!self.show_working_tree && !self.current.active)
            .then(|| {
                self.selected
                    .and_then(|index| self.commits.get(index))
                    .map(|commit| commit.id.clone())
            })
            .flatten();
        if self.current.active {
            ui.heading("Current files");
            ui.weak("Tracked and non-ignored files on disk");
            ui.separator();
        } else if self.show_working_tree {
            ui.heading(RichText::new("Working tree").color(change_accent(ui.visuals().dark_mode)));
            ui.weak(&self.refs[0].name);
            ui.separator();
        } else if let Some(index) = self.selected {
            let parent =
                show_commit_details(ui, &self.commits[index], self.parent, FILE_ROW_HEIGHT * 4.0);
            if parent != self.parent {
                self.choose_commit(ui.ctx(), index, parent);
            }
        }
        let mut list = ScrollArea::vertical()
            .id_salt(("file-pane", self.current.active, commit))
            // Update the virtual row range before the next Tab event.
            .animated(false)
            .auto_shrink([false, false]);
        if search_changed {
            list = list.vertical_scroll_offset(0.0);
        }
        let list = list.show(ui, |ui| self.show_files_content(ui));
        if self.keyboard == Some(Target::Files) {
            ui.painter().rect_stroke(
                list.inner_rect,
                4.0,
                egui::Stroke::new(1.2, ui.visuals().selection.bg_fill),
                egui::StrokeKind::Inside,
            );
        }
    }

    fn show_files_content(&mut self, ui: &mut Ui) {
        if self.files.is_empty() {
            if self.current.active && self.pending.is_none() && self.error.is_none() {
                ui.weak("No current files.");
            } else if self.show_working_tree {
                match &self.working_files {
                    None => {
                        ui.weak("Checking for uncommitted changes…");
                    }
                    Some(Ok(_)) => {
                        ui.weak("No uncommitted changes.");
                    }
                    Some(Err(error)) => {
                        ui.colored_label(
                            ui.visuals().error_fg_color,
                            format!("Could not read working tree: {error:#}"),
                        );
                    }
                }
            }
            return;
        }
        if self.file_search.active() && self.file_search.rows.is_empty() {
            ui.weak("No files match your search.");
            return;
        }
        compact_rows(ui, |ui| self.show_file_tree(ui));
    }

    fn show_file_tree(&mut self, ui: &mut Ui) {
        let mut selected = None;
        let mut toggle = None;
        let mut file_action = None;
        // Borrow the backing fields directly so row widgets can also update selection.
        let searching = self.file_search.active();
        let rows: Vec<_> = if searching {
            self.file_search.rows.iter().collect()
        } else {
            visible_rows(&self.file_rows, &self.collapsed_dirs).collect()
        };
        let reveal_selected = std::mem::take(&mut self.reveal_selected_file);
        let reveal = if self.reveal_focus
            && let Some(Target::File(index)) = self.keyboard
        {
            Some(index)
        } else if reveal_selected {
            self.file
        } else {
            None
        };
        let reveal = reveal.and_then(|index| {
            rows.iter()
                .position(|row| matches!(row, FileRow::File { index: i, .. } if *i == index))
        });
        show_visible_rows(ui, rows.len(), reveal, |ui, range| {
            for index in range {
                let row = rows[index];
                let next_depth = rows.get(index + 1).map_or(0, |row| row.depth());
                paint_tree_guides(ui, row.depth(), next_depth);
                match row {
                    FileRow::Directory { path, depth } => {
                        let collapsed = (!searching).then(|| self.collapsed_dirs.contains(path));
                        if show_directory_row(ui, path, *depth, collapsed) {
                            toggle = Some(path.clone());
                        }
                    }
                    FileRow::File { index, depth } => {
                        let file = &self.files[*index];
                        let name = Path::new(&file.new_path)
                            .file_name()
                            .unwrap_or(&file.new_path)
                            .to_string_lossy();
                        let (badge, status, color) =
                            file_status(&file.status, ui.visuals().dark_mode);
                        let tooltip = if self.current.active {
                            file.label()
                        } else if self.show_working_tree {
                            self.working_files
                                .as_ref()
                                .and_then(|files| files.as_ref().ok())
                                .and_then(|files| files.get(*index))
                                .map_or_else(|| file.label(), working_status)
                        } else {
                            format!("{status} ({}) · {}", file.status, file.label())
                        };
                        let width = ui.available_width();
                        ui.horizontal(|ui| {
                            ui.add_space(tree_indent(*depth, width));
                            let is_selected = self.file == Some(*index);
                            let name = name.as_ref().atom_shrink(true);
                            let button = if self.current.active {
                                egui::Button::selectable(is_selected, (name, Atom::grow()))
                            } else {
                                let badge = RichText::new(badge).monospace().strong().color(color);
                                egui::Button::selectable(is_selected, (badge, name, Atom::grow()))
                            };
                            let response = ui
                                .add(
                                    button
                                        .truncate()
                                        .min_size(vec2(ui.available_width(), FILE_ROW_HEIGHT)),
                                )
                                .on_hover_text(tooltip);
                            reveal_tab_focus(&response);
                            let keyboard_row = self.keyboard == Some(Target::File(*index));
                            if keyboard_row
                                && self.reveal_focus
                                && ui.clip_rect().y_range().contains(response.rect.top())
                                && ui.clip_rect().y_range().contains(response.rect.bottom())
                            {
                                response.request_focus();
                                self.reveal_focus = false;
                            }
                            if response.has_focus() && self.keyboard.is_none() {
                                self.file_search.return_target = Some(Target::File(*index));
                            }
                            if keyboard_row || response.has_focus() {
                                focus_ring(ui, &response);
                            }
                            if response.clicked() {
                                self.keyboard = Some(Target::File(*index));
                                selected = Some(*index);
                            }
                            response.context_menu(|ui| {
                                let root = self
                                    .repo
                                    .as_ref()
                                    .filter(|_| self.has_working_tree)
                                    .map(|repo| repo.0.as_path());
                                let path = root
                                    .and_then(|root| editor::available_path(root, &file.new_path));
                                let editable = root
                                    .zip(path.as_deref())
                                    .is_some_and(|(root, path)| editor::can_edit(root, path));
                                let reveal = ui.add_enabled(
                                    path.is_some(),
                                    egui::Button::new("Show in Finder"),
                                );
                                let edit = ui.add_enabled(
                                    editable,
                                    egui::Button::new(editor::edit_label(ui.ctx())),
                                );
                                let choose = ui.add_enabled(
                                    editable,
                                    egui::Button::new("Open in Editor (Choose…)"),
                                );
                                let action = if reveal.clicked() {
                                    Some((FileAction::Reveal, false))
                                } else if edit.clicked() || choose.clicked() {
                                    Some((FileAction::Edit, choose.clicked()))
                                } else {
                                    None
                                };
                                if let Some((action, choose)) = action {
                                    file_action = Some((action, choose, file.new_path.clone()));
                                    ui.close();
                                }
                            });
                        });
                    }
                }
            }
        });
        if let Some((action, choose, path)) = file_action
            && let Some(repo) = &self.repo
        {
            let command = (if choose {
                editor::choose_editor(ui.ctx())
            } else {
                Ok(true)
            })
            .and_then(|open| {
                open.then(|| editor::command(ui.ctx(), action, &repo.0, &path))
                    .transpose()
            });
            match command {
                Ok(Some(command)) => {
                    let (sender, receiver) = std::sync::mpsc::channel();
                    self.local_file_action = Some(receiver);
                    let ctx = ui.ctx().clone();
                    std::thread::spawn(move || {
                        let _ = sender.send(editor::launch(command));
                        ctx.request_repaint();
                    });
                }
                Ok(None) => {}
                Err(error) => self.error = Some(format!("{error:#}")),
            }
        }
        if let Some(path) = toggle {
            toggle_directory(&mut self.collapsed_dirs, path);
            if let Some(Target::File(index)) = self.keyboard
                && !visible_rows(&self.file_rows, &self.collapsed_dirs)
                    .any(|row| matches!(row, FileRow::File { index: i, .. } if *i == index))
            {
                self.keyboard = Some(Target::Files);
            }
            ui.ctx().request_repaint();
        }
        if let Some(index) = selected
            && (!self.show_working_tree || self.file != Some(index))
        {
            self.choose_file(ui.ctx(), index);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        git::{Commit, Repo},
        ui::test_support::collect_text,
    };

    #[test]
    fn partial_path_search_dims_known_nonmatches_even_if_no_loaded_commit_matches() {
        let mut view = RepoView::with_engine(Err("unused".into()));
        view.commits = [Some("docs/knowledge_transfer.md"), Some("other.md"), None]
            .map(|path| Commit {
                id: String::new(),
                parents: Vec::new(),
                author: String::new(),
                author_email: String::new(),
                date: String::new(),
                committer: String::new(),
                committer_email: String::new(),
                committed_date: String::new(),
                subject: String::new(),
                body: String::new(),
                file_counts: None,
                changed_paths: path.map(|path| vec![path.to_owned()]),
            })
            .into();
        view.restore_file_query("  KNOW  ".into());
        assert_eq!(
            [0, 1, 2].map(|i| view.commit_is_dimmed(i)),
            [false, true, false]
        );
        let saved = serde_json::to_string(&view.saved_selection()).unwrap();
        let selection: crate::ui::session::Selection = serde_json::from_str(&saved).unwrap();
        assert_eq!(selection.file_query, "  KNOW  ");
        view.restore_file_query("No match".into());
        assert_eq!(
            [0, 1, 2].map(|i| view.commit_is_dimmed(i)),
            [true, true, false]
        );
        view.restore_file_query(String::new());
        assert_eq!([0, 1, 2].map(|i| view.commit_is_dimmed(i)), [false; 3]);
    }

    #[test]
    fn clear_search_button_removes_the_filter_and_focuses_search() {
        let ctx = egui::Context::default();
        let mut view = RepoView::with_engine(Err("unused".into()));
        view.restore_file_query("some file".into());
        let mut frame = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    view.file_search_bar(ui);
                },
            );
            output.textures_delta.clear();
            output
        };
        let output = frame(Vec::new());
        let mut texts = Vec::new();
        for shape in &output.shapes {
            collect_text(&shape.shape, &mut texts);
        }
        let cross = texts
            .into_iter()
            .find(|text| text.galley.text() == "×")
            .unwrap();
        let pos = cross.pos + cross.galley.size() / 2.0;
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(pos), button(true)]);
        frame(vec![button(false)]);
        assert!(view.saved_file_query().is_empty());
        assert!(view.file_search.has_focus(&ctx));
    }

    #[test]
    fn search_finds_nested_paths_and_return_opens_the_first_result() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("docs")).unwrap();
        std::fs::write(dir.path().join("docs/README.md"), "# Nested readme").unwrap();
        let ctx = egui::Context::default();
        let mut view = RepoView::with_engine(Err("unused".into()));
        view.repo = Some(Repo(dir.path().to_owned()));
        view.current.active = true;
        view.set_files(
            ["README.md", "docs/howto.txt", "docs/README.md"]
                .map(|path| File {
                    status: String::new(),
                    old_path: path.into(),
                    new_path: path.into(),
                    old: None,
                    new: None,
                })
                .into(),
        );
        view.collapsed_dirs.insert("docs".into());
        let frame = |view: &mut RepoView, events: Vec<egui::Event>, focus| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    view.navigate(ui.ctx());
                    view.files_panel(ui);
                    if focus {
                        ui.memory_mut(|m| m.request_focus(view.file_search.input_id.unwrap()));
                    }
                },
            );
            output.textures_delta.clear();
        };
        frame(&mut view, vec![], true);
        frame(
            &mut view,
            vec![egui::Event::Text("DOCS/READ".into())],
            false,
        );
        assert_eq!(view.file_search.query, "DOCS/READ");
        assert_eq!(
            view.visible_file_rows()
                .filter_map(|row| match row {
                    FileRow::File { index, .. } => Some(*index),
                    _ => None,
                })
                .collect::<Vec<_>>(),
            [2]
        );
        frame(
            &mut view,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            false,
        );
        assert_eq!(view.file, Some(2));
        assert!(!view.file_search.has_focus(&ctx));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while view.pending.is_some() {
            view.receive(&ctx);
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(view.current.preview.is_some_and(|result| result.is_ok()));
    }

    #[test]
    fn tab_and_shift_tab_follow_file_rows_past_the_viewport_edge() {
        let ctx = egui::Context::default();
        let mut view = RepoView::with_engine(Err("unused".into()));
        view.repo = Some(Repo(".".into()));
        view.files = (0..40)
            .map(|index| {
                let path = format!("file-{index:02}.txt");
                File {
                    status: "M".into(),
                    old_path: path.clone().into(),
                    new_path: path.into(),
                    old: None,
                    new: None,
                }
            })
            .collect();
        view.file_rows = group_files(&view.files, "");
        view.keyboard = Some(Target::File(0));
        view.reveal_focus = true;

        let mut frame = |tab: Option<egui::Modifiers>, expected: Option<usize>| {
            let mut clip = egui::Rect::NOTHING;
            let mut focused = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(220.0, 125.0),
                    )),
                    events: tab
                        .into_iter()
                        .map(|modifiers| egui::Event::Key {
                            key: egui::Key::Tab,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers,
                        })
                        .collect(),
                    ..Default::default()
                },
                |ui| {
                    view.navigate(ui.ctx());
                    view.files_panel(ui);
                    clip = ui.max_rect();
                    focused = ctx
                        .memory(|m| m.focused())
                        .and_then(|id| ctx.read_response(id));
                },
            );
            output.textures_delta.clear();
            if let Some(index) = expected {
                let mut texts = Vec::new();
                for shape in &output.shapes {
                    collect_text(&shape.shape, &mut texts);
                }
                let name = format!("file-{index:02}.txt");
                let text = texts
                    .into_iter()
                    .find(|text| text.galley.text() == name)
                    .unwrap_or_else(|| panic!("{name} not rendered"));
                let focused = focused.unwrap_or_else(|| panic!("no focus for {name}"));
                assert!(
                    focused.rect.contains(text.pos),
                    "wrong row focused for {name}: {:?}, text {:?}",
                    focused.rect,
                    text.pos
                );
                assert!(
                    clip.expand(1.0).contains_rect(focused.rect),
                    "{name} not visible: {:?}, {clip:?}",
                    focused.rect
                );
            }
        };
        frame(None, Some(0));
        for index in 1..24 {
            frame(Some(egui::Modifiers::NONE), None);
            frame(None, Some(index));
        }
        for index in (0..23).rev() {
            frame(Some(egui::Modifiers::SHIFT), None);
            frame(None, None); // egui applies reverse focus at the start of the next frame.
            frame(None, Some(index));
        }
    }
}
