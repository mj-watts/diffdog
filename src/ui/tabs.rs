use super::{
    RepoView, shell,
    tab_strip::{self, Action, TabLabel},
};
use crate::structural::Engine;
use eframe::egui::{self, Ui};

mod persistence;
mod shortcuts;
use shortcuts::shortcut;
use std::{
    path::{Path, PathBuf},
    time::Instant,
};

struct Tab {
    directory: Option<PathBuf>,
    view: RepoView,
}

impl Tab {
    fn path(&self) -> Option<&Path> {
        self.view
            .repo
            .as_ref()
            .map(|repo| repo.0.as_path())
            .or(self.directory.as_deref())
    }

    fn label(&self, now: f64) -> TabLabel<'_> {
        let changes = self
            .view
            .working_files
            .as_ref()
            .and_then(|status| status.as_ref().ok())
            .map_or(0, Vec::len);
        TabLabel {
            id: self.view.id,
            path: self.path(),
            changes,
            indicator: self.view.attention.indicator(now),
        }
    }
}

pub struct App {
    tabs: Vec<Tab>,
    active: usize,
    next_id: u64,
    engine: Result<Engine, String>,
    colour_syntax: bool,
    reveal_selected: bool,
    focus_selected: bool,
    deferred_picker: Option<(u64, u64)>,
    open_requested: bool,
    tab_buttons: Vec<egui::Id>,
    strip_controls: Vec<egui::Id>,
    clock: Instant,
    window_focused: bool,
    #[cfg(target_os = "macos")]
    window_display: crate::window_display::WindowDisplay,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, directory: Option<PathBuf>) -> Self {
        cc.egui_ctx.set_zoom_factor(1.0);
        shell::set_ui_font(&cc.egui_ctx);
        shell::style_buttons(&cc.egui_ctx);
        let mut app = Self::with_engine(Engine::discover().map_err(|error| format!("{error:#}")));
        #[cfg(target_os = "macos")]
        {
            app.window_display = crate::window_display::WindowDisplay::restore(cc);
        }
        if let Some(storage) = cc.storage {
            app.restore_session(&cc.egui_ctx, storage);
        }
        if let Some(directory) = directory {
            app.open(&cc.egui_ctx, directory);
        }
        app
    }

    fn with_engine(engine: Result<Engine, String>) -> Self {
        Self {
            tabs: Vec::new(),
            active: 0,
            next_id: 1,
            engine,
            colour_syntax: false,
            reveal_selected: false,
            focus_selected: false,
            deferred_picker: None,
            open_requested: false,
            tab_buttons: Vec::new(),
            strip_controls: Vec::new(),
            clock: Instant::now(),
            window_focused: false,
            #[cfg(target_os = "macos")]
            window_display: Default::default(),
        }
    }

    fn open(&mut self, ctx: &egui::Context, directory: PathBuf) {
        let directory = directory.canonicalize().unwrap_or(directory);
        if let Some(index) = self.tabs.iter().position(|tab| {
            tab.path() == Some(directory.as_path()) || tab.directory.as_ref() == Some(&directory)
        }) {
            self.activate(ctx, index, false);
            return;
        }
        if self
            .tabs
            .get(self.active)
            .is_none_or(|tab| tab.directory.is_some())
        {
            self.new_tab(ctx, false);
        }
        let tab = &mut self.tabs[self.active];
        tab.directory = Some(directory.clone());
        tab.view.open(ctx, directory);
    }

    fn empty_tab(&mut self) -> Tab {
        let mut view = RepoView::with_engine(self.engine.clone());
        view.id = self.next_id;
        self.next_id += 1;
        Tab {
            directory: None,
            view,
        }
    }

    fn new_tab(&mut self, ctx: &egui::Context, focus: bool) {
        let tab = self.empty_tab();
        self.tabs.push(tab);
        self.activate(ctx, self.tabs.len() - 1, focus);
    }

    fn activate(&mut self, ctx: &egui::Context, index: usize, focus: bool) {
        if index >= self.tabs.len() {
            return;
        }
        if self.active != index {
            if let Some(previous) = self.tabs.get_mut(self.active) {
                previous.view.arrows.clear();
                previous.view.reference_cursor = None;
            }
            self.active = index;
            self.tabs[index].view.next_check = None;
            egui::Popup::close_all(ctx);
            ctx.memory_mut(|m| {
                if let Some(focused) = m.focused() {
                    m.surrender_focus(focused);
                }
            });
        }
        self.tabs[index].view.attention.selected();
        self.reveal_selected = true;
        self.focus_selected = focus;
        ctx.request_repaint();
    }

    fn close(&mut self, ctx: &egui::Context, index: usize, focus: bool) {
        if index >= self.tabs.len() {
            return;
        }
        let closing_active = index == self.active;
        self.tabs.remove(index);
        if self.tabs.is_empty() {
            self.active = 0;
            self.reveal_selected = false;
            self.focus_selected = false;
            self.strip_controls.clear();
            self.tab_buttons.clear();
            egui::Popup::close_all(ctx);
        } else if closing_active {
            let replacement = index.min(self.tabs.len() - 1);
            // Force a real activation even when the replacement slides into the same slot.
            self.active = self.tabs.len();
            self.activate(ctx, replacement, focus);
        } else if index < self.active {
            self.active -= 1;
        }
        self.reveal_selected = !self.tabs.is_empty();
        ctx.request_repaint();
    }

    fn apply(&mut self, ctx: &egui::Context, action: Action, focus: bool) {
        match action {
            Action::Open => self.open_requested = true,
            Action::FindFiles => {
                if let Some(tab) = self.tabs.get_mut(self.active)
                    && tab.view.repo.is_some()
                {
                    self.focus_selected = false;
                    egui::Popup::close_all(ctx);
                    tab.view.focus_file_search(ctx);
                }
            }
            Action::NewTab => self.new_tab(ctx, focus),
            Action::NewTabAndOpen => {
                self.new_tab(ctx, focus);
                // Show the selected empty tab before the native modal blocks drawing.
                self.deferred_picker =
                    Some((ctx.cumulative_frame_nr(), self.tabs[self.active].view.id));
            }
            Action::Select(index) => self.activate(ctx, index, focus),
            Action::Close(index) => self.close(ctx, index, focus),
            Action::Cycle(step) if !self.tabs.is_empty() => {
                let next =
                    (self.active as isize + step).rem_euclid(self.tabs.len() as isize) as usize;
                self.activate(ctx, next, focus);
            }
            Action::First => self.activate(ctx, 0, focus),
            Action::Last => self.activate(ctx, self.tabs.len().saturating_sub(1), focus),
            Action::Cycle(_) => {}
        }
    }

    fn picker_due(&mut self, frame: u64) -> bool {
        let Some((created, tab_id)) = self.deferred_picker else {
            return false;
        };
        if frame == created {
            return false;
        }
        self.deferred_picker = None;
        self.tabs
            .get(self.active)
            .is_some_and(|tab| tab.view.id == tab_id && tab.directory.is_none())
    }

    fn strip_has_focus(&self, ctx: &egui::Context) -> bool {
        self.focus_selected
            || ctx.memory(|m| {
                m.focused()
                    .is_some_and(|id| self.strip_controls.contains(&id))
            })
    }

    fn poll_tabs(&mut self, ctx: &egui::Context) {
        let now = self.clock.elapsed().as_secs_f64();
        let window_focused = shell::window_focused(ctx);
        let regained_focus = window_focused && !self.window_focused;
        self.window_focused = window_focused;
        for (index, tab) in self.tabs.iter_mut().enumerate() {
            if regained_focus {
                tab.view.next_check = None;
            }
            let active = index == self.active;
            tab.view.receive(ctx);
            tab.view.check_repository(ctx, active);
            let visible = active && window_focused;
            if std::mem::take(&mut tab.view.repo_changes_detected) {
                tab.view.attention.changed(now, visible);
            }
            tab.view.attention.update(ctx, now, visible);
        }
    }
}

impl eframe::App for App {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.save_session(storage);
        #[cfg(target_os = "macos")]
        self.window_display.save(storage);
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if raw.viewport_id != egui::ViewportId::ROOT {
            return;
        }
        raw.events.retain(|event| {
            let egui::Event::Key {
                key,
                pressed: true,
                repeat,
                modifiers,
                ..
            } = *event
            else {
                return true;
            };
            let focused_tab = ctx.memory(|m| {
                let id = m.focused()?;
                self.tab_buttons.iter().position(|&tab| tab == id)
            });
            let Some(action) = shortcut(key, modifiers, self.active, focused_tab, self.tabs.len())
            else {
                return true;
            };
            if !repeat {
                self.apply(
                    ctx,
                    action,
                    focused_tab.is_some() && !matches!(action, Action::Open),
                );
            }
            false
        });
        let strip_has_focus = self.strip_has_focus(ctx);
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.view.intercept_search_escape(ctx, raw);
            if !strip_has_focus {
                tab.view.intercept_arrows(ctx, raw);
            }
        }
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_tabs(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = self.clock.elapsed().as_secs_f64();
        let strip_has_focus = self.strip_has_focus(&ctx);
        let strip = egui::Panel::top("repository-tabs")
            .frame(egui::Frame::side_top_panel(ui.style()))
            .show(ui, |ui| {
                tab_strip::show(
                    ui,
                    self.tabs.iter().map(|tab| tab.label(now)),
                    self.active,
                    self.reveal_selected,
                    self.focus_selected,
                )
            })
            .inner;
        self.reveal_selected = false;
        self.focus_selected = false;
        self.tab_buttons = strip.tab_buttons;
        self.strip_controls = strip.controls;
        if let Some(action) = strip.action {
            self.apply(
                &ctx,
                action,
                ctx.input(|i| !i.pointer.any_pressed() && !i.pointer.any_released()),
            );
        }
        if let Some(tab) = self.tabs.get_mut(self.active) {
            if !strip_has_focus && strip.action.is_none() {
                tab.view.navigate(&ctx);
            }
            ui.scope_builder(
                egui::UiBuilder::new().id_salt(("repository-view", tab.view.id)),
                |ui| tab.view.show(ui, &mut self.colour_syntax),
            );
            self.open_requested |= std::mem::take(&mut tab.view.open_requested);
        } else {
            egui::CentralPanel::default().show(ui, |ui| {
                self.open_requested |= shell::welcome_screen(ui, true, None);
            });
        }
        let pick =
            self.picker_due(ctx.cumulative_frame_nr()) | std::mem::take(&mut self.open_requested);
        if pick && let Some(folder) = shell::pick_repository() {
            self.open(&ctx, folder);
        }
    }
}

#[cfg(test)]
mod tests;
