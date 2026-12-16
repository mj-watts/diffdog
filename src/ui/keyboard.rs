use super::{RepoView, file_tree::FileRow, history::reference_popup_id, jobs::REFRESHING};
use crate::navigation::{self, Direction, Routes, Target};
use eframe::egui;

impl RepoView {
    pub(super) fn navigate(&mut self, ctx: &egui::Context) {
        let arrows = std::mem::take(&mut self.arrows);
        if self.repo.is_none()
            || self.pending == Some(REFRESHING)
            || egui::Popup::is_any_open(ctx)
            || self.file_search.has_focus(ctx)
        {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Tab)) {
            self.pause_pane_navigation();
            return;
        }
        if self.keyboard.is_none() {
            return;
        }
        for direction in arrows {
            self.move_focus(ctx, direction);
        }
        let Some(target) = self.keyboard else {
            return;
        };
        if !self.current.active && matches!(target, Target::Files | Target::File(_) | Target::Diff)
            && ctx.input(|i| i.events.iter().any(|event| matches!(event,
                egui::Event::Key { key: egui::Key::Slash, modifiers, pressed: true, repeat: false, .. }
                    if modifiers.is_none()
            )))
        {
            self.summary.shortcut_requested = true;
            ctx.input_mut(navigation::activate);
            return;
        }
        if self.summary.send_has_focus(ctx) {
            // A held Return must not submit when a newly prepared review gains focus.
            ctx.input_mut(|i| {
                i.events.retain(|event| {
                    !matches!(
                        event,
                        egui::Event::Key {
                            key: egui::Key::Enter | egui::Key::Space,
                            repeat: true,
                            ..
                        }
                    )
                })
            });
            return;
        }
        if !ctx.input_mut(navigation::activate) || self.summary.awaiting_send_focus() {
            return;
        }
        self.activate(ctx, target);
    }

    pub(super) fn visible_files(&self) -> impl Iterator<Item = usize> + '_ {
        self.visible_file_rows().filter_map(|row| match row {
            FileRow::File { index, .. } if *index < self.files.len() => Some(*index),
            _ => None,
        })
    }

    fn move_focus(&mut self, ctx: &egui::Context, direction: Direction) {
        let Some(target) = self.keyboard else {
            return;
        };
        {
            let files: Vec<_> = self.visible_files().collect();
            let routes = Routes {
                commits: self.commits.len(),
                working_tree: self.has_working_tree,
                current_commit: self.selected.filter(|_| !self.show_working_tree),
                working_selected: self.show_working_tree,
                current_selected: self.current.active,
                files: &files,
                current_file: self.file,
            };
            let next = routes.step(target, direction);
            if next != target {
                // A row focused by an earlier mouse click would otherwise keep egui's
                // pressed-looking frame, appearing as a second indicator behind the ring.
                ctx.memory_mut(|m| {
                    if let Some(id) = m.focused() {
                        m.surrender_focus(id);
                    }
                });
                self.summary.cancel_auto_focus();
                self.keyboard = Some(next);
                self.reveal_focus = true;
            } else if target == Target::Diff {
                match direction {
                    Direction::Up => self.jump_change(-1, true),
                    Direction::Down => self.jump_change(1, true),
                    _ => {}
                }
            }
        }
    }

    fn activate(&mut self, ctx: &egui::Context, target: Target) {
        match target {
            // Open the dropdown directly rather than relying on egui widget focus,
            // which keyboard navigation clears as the ring moves.
            Target::Reference => {
                if let Some(id) = self.reference_button {
                    egui::Popup::open_id(ctx, reference_popup_id(id));
                    self.reference_cursor = Some(self.reference);
                }
            }
            Target::Open => self.open_requested = true,
            Target::Current => self.select_current_files(ctx),
            Target::WorkingTree if self.has_working_tree => self.select_working_tree(ctx),
            Target::Commit(i) if i < self.commits.len() => self.select_history_commit(ctx, i),
            Target::File(i)
                if i < self.files.len() && (!self.show_working_tree || self.file != Some(i)) =>
            {
                self.choose_file(ctx, i)
            }
            Target::Files => {
                let index = self
                    .file
                    .filter(|&index| self.visible_files().any(|visible| visible == index))
                    .or_else(|| self.visible_files().next());
                if let Some(i) = index {
                    self.keyboard = Some(Target::File(i));
                    self.reveal_focus = true;
                }
            }
            Target::Diff => {
                if let Some(i) = self.active_change {
                    self.jump = Some(i);
                } else {
                    self.jump_change(1, false);
                }
            }
            _ => {}
        }
    }

    /// Take unmodified arrow keys before egui sees them. egui otherwise moves its own
    /// widget focus at the end of the frame, which trails behind Diffdog's ring.
    pub(super) fn intercept_arrows(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if self.repo.is_none()
            || self.keyboard.is_none()
            || egui::Popup::is_any_open(ctx)
            || self.file_search.has_focus(ctx)
        {
            return;
        }
        let arrows = &mut self.arrows;
        raw_input.events.retain(|event| match event {
            egui::Event::Key {
                key,
                pressed,
                modifiers,
                ..
            } if modifiers.is_none() => match Direction::from_key(*key) {
                Some(direction) => {
                    if *pressed {
                        arrows.push(direction);
                    }
                    false
                }
                None => true,
            },
            _ => true,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::{Commit, Ref, Repo};
    use std::path::PathBuf;

    #[test]
    fn arrows_drive_only_diffdog_focus_one_row_per_press() {
        let commit = |id: &str| Commit {
            id: id.repeat(40),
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
            changed_paths: None,
        };
        let ctx = egui::Context::default();
        let mut app = RepoView::with_engine(Err("unused".into()));
        app.repo = Some(Repo(PathBuf::from(".")));
        app.commits = vec![commit("a"), commit("b"), commit("c")];
        app.keyboard = Some(Target::Commit(0));
        let key = |key, pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let mut raw = egui::RawInput {
            events: vec![
                key(egui::Key::ArrowDown, true),
                key(egui::Key::ArrowDown, false),
                key(egui::Key::A, true),
            ],
            ..Default::default()
        };
        app.intercept_arrows(&ctx, &mut raw);
        assert_eq!(
            raw.events,
            vec![key(egui::Key::A, true)],
            "egui must not see arrow keys"
        );
        assert_eq!(app.arrows, [Direction::Down]);
        app.navigate(&ctx);
        assert_eq!(app.keyboard, Some(Target::Commit(1)));
        assert!(app.arrows.is_empty());

        // Outside keyboard mode, egui keeps its normal arrow-key behaviour.
        app.keyboard = None;
        let mut raw = egui::RawInput {
            events: vec![key(egui::Key::ArrowDown, true)],
            ..Default::default()
        };
        app.intercept_arrows(&ctx, &mut raw);
        assert_eq!(raw.events.len(), 1);
    }

    #[test]
    fn space_and_return_open_the_branch_dropdown() {
        for activation in [egui::Key::Space, egui::Key::Enter] {
            let ctx = egui::Context::default();
            let mut app = RepoView::with_engine(Err("unused".into()));
            app.repo = Some(Repo(PathBuf::from(".")));
            app.refs = ["Current checkout (main)", "Branch: main"]
                .map(|name| Ref {
                    name: name.into(),
                    target: "a".repeat(40),
                })
                .into();
            app.keyboard = Some(Target::Reference);
            let mut frame = |events| {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        app.navigate(ui.ctx());
                        egui::Panel::left("history").show(ui, |ui| app.history_panel(ui));
                    },
                );
                output.textures_delta.clear();
            };
            frame(Vec::new());
            frame(vec![egui::Event::Key {
                key: activation,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]);
            let id = reference_popup_id(app.reference_button.expect("dropdown rendered"));
            assert!(
                egui::Popup::is_id_open(&ctx, id),
                "{activation:?} did not open the dropdown"
            );
        }
    }
}
