use super::{
    RepoView,
    file_tree::FILE_ROW_HEIGHT,
    history_preview::{PreviewAnchor, PreviewGeometry, PreviewHover, details::show_commit_preview},
    jobs::{LOADING_HISTORY, REFRESHING},
    shell::focus_ring,
};
use crate::{
    git::short,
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
        let previous = self.history_preview.popup.take();
        let pointer = ui.input(|i| i.pointer.hover_pos());
        if self
            .history_preview
            .dismissed_row
            .is_some_and(|row| !pointer.is_some_and(|pos| row.contains(pos)))
        {
            self.history_preview.dismissed_row = None;
        }
        let was_open = previous.as_ref().is_some_and(|preview| !preview.closing);
        let over_popup = previous.as_ref().is_some_and(|preview| {
            !preview.closing
                && (pointer.is_some_and(|pos| preview.window.expand(4.0).contains(pos))
                    || ui.input(|i| i.pointer.any_down()))
        });
        let mut candidate = None;
        self.history_preview.receive();
        ScrollArea::vertical()
            .id_salt((
                "commit-list",
                (self.reference != 0).then(|| &self.refs[self.reference].name),
            ))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.has_working_tree {
                    let label = match &self.working_files {
                        Some(Ok(files)) => format!("Working tree ({})", files.len()),
                        _ => "Working tree".into(),
                    };
                    let row = ui
                        .add_enabled_ui(self.pending != Some(LOADING_HISTORY), |ui| {
                            commit_row(ui, self.show_working_tree, "local", &label)
                        })
                        .inner
                        .on_hover_text(
                            "Staged, unstaged, and untracked files in the current checkout",
                        );
                    if self.keyboard == Some(Target::WorkingTree) {
                        focus_ring(ui, &row);
                        if self.reveal_focus {
                            row.scroll_to_me(None);
                            self.reveal_focus = false;
                        }
                    }
                    if row.clicked() {
                        self.keyboard = Some(Target::WorkingTree);
                        self.select_working_tree(ui.ctx());
                        self.history_preview.dismissed_row = Some(row.rect);
                    }
                }
                for (i, commit) in self.commits.iter().enumerate() {
                    let response = commit_row(
                        ui,
                        !self.show_working_tree && self.selected == Some(i),
                        short(&commit.id),
                        &commit.subject,
                    );
                    if !over_popup
                        && self.history_preview.dismissed_row.is_none()
                        && response.enabled()
                        && response.hovered()
                    {
                        candidate = Some((i, response.rect));
                    }
                    if self.keyboard == Some(Target::Commit(i)) {
                        focus_ring(ui, &response);
                        if self.reveal_focus {
                            response.scroll_to_me(None);
                            self.reveal_focus = false;
                        }
                    }
                    if response.clicked() {
                        self.keyboard = Some(Target::Commit(i));
                        selected = Some(i);
                        candidate = None;
                        self.history_preview.dismissed_row = Some(response.rect);
                    }
                }
            });
        let now = ui.input(|input| input.time);
        let hovered = candidate.map(|(i, _)| self.commits[i].id.as_str());
        let hover = &mut self.history_preview.hover;
        let wait = hover.remaining(hovered, now, was_open);
        let same_commit = was_open
            && previous
                .as_ref()
                .is_some_and(|p| Some(p.commit.as_str()) == hovered);
        let ready = wait <= 0.0 || same_commit;
        if !ready {
            ui.ctx().request_repaint_after_secs(wait as f32);
        }
        let in_contact = over_popup || hovered.is_some();
        let linger = hover.linger(now, in_contact);
        if was_open && !in_contact && linger > 0.0 {
            ui.ctx().request_repaint_after_secs(linger as f32);
        }
        let current = candidate.filter(|_| ready);
        let display = current.or_else(|| {
            let previous = previous.as_ref()?;
            self.commits
                .iter()
                .position(|c| c.id == previous.commit)
                .map(|i| (i, previous.row))
        });
        if let Some((index, row)) = display
            && let Some(repo) = &self.repo
        {
            let commit = &self.commits[index];
            let geometry = PreviewGeometry::new(ui.ctx().content_rect(), row.right());
            let visible = current.is_some() || (was_open && linger > 0.0);
            let escape = visible
                && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            let mut open = visible && !escape;
            let opening = open;
            let changes = self.history_preview.changes(ui.ctx(), repo, commit);
            let id = egui::Id::unique(("commit-preview-size-v2", self.id, geometry.compact));
            if let Some(shown) = egui::Window::new("Commit preview")
                .id(id)
                .order(egui::Order::Foreground)
                .open(&mut open)
                .interactable(opening)
                .collapsible(false)
                .fixed_pos(geometry.bounds.min)
                .constrain_to(geometry.bounds)
                .default_size(geometry.default_size)
                .min_size(geometry.min_size)
                .max_size(geometry.bounds.size())
                .resizable(true)
                .fade_in(true)
                .fade_out(true)
                .show(ui.ctx(), |ui| show_commit_preview(ui, commit, changes))
            {
                if shown.inner == Some(true) {
                    selected = Some(index);
                    open = false;
                }
                self.history_preview.popup = Some(PreviewAnchor {
                    commit: commit.id.clone(),
                    row,
                    window: shown.response.rect,
                    closing: !open,
                });
            }
            if escape || (opening && !open) {
                self.history_preview.dismissed_row = Some(row);
                self.history_preview.hover = PreviewHover::default();
                ui.ctx().request_repaint();
            }
        }
        if let Some(index) = selected {
            self.select_history_commit(ui.ctx(), index);
        }
    }
}

/// egui's `ComboBox` stores its popup state under the button id with this suffix.
pub(super) fn reference_popup_id(button: egui::Id) -> egui::Id {
    button.with("popup")
}

fn commit_row(ui: &mut Ui, selected: bool, hash: &str, subject: &str) -> egui::Response {
    ui.add(
        egui::Button::selectable(
            selected,
            (
                RichText::new(hash)
                    .monospace()
                    .atom_align(egui::Align2::LEFT_TOP),
                subject.atom_shrink(true).atom_align(egui::Align2::LEFT_TOP),
                Atom::grow(),
            ),
        )
        .wrap()
        .min_size(vec2(ui.available_width(), FILE_ROW_HEIGHT)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::test_support::collect_text;

    #[test]
    fn history_rows_wrap_subjects_and_align_hashes() {
        let mut output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
            ui.allocate_ui(vec2(210.0, 120.0), |ui| {
                ui.set_width(210.0);
                let short = commit_row(ui, true, "1234abcd", "Short");
                let long = commit_row(ui, false, "4321dcba", "This long commit subject wraps instead of being truncated when the history sidebar is narrow");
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
        assert_eq!(find("1234abcd").x, find("4321dcba").x);
        assert!((find("4321dcba").y - find("This long commit subject").y).abs() < 1.0);
    }
}
