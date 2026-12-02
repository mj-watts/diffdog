use crate::{
    git::{Commit, Comparison, File, PAGE_SIZE, Ref, Repo, short},
    navigation::{self, Direction, Pane, Routes, Target},
    structural::{self, Engine, FullFile, Line, Row, View},
};
use anyhow::Result;
use eframe::egui::{
    self, Atom, AtomExt, Color32, FontId, Galley, RichText, ScrollArea, TextFormat, Ui, pos2,
    text::LayoutJob, vec2,
};
use std::{
    collections::{BTreeMap, VecDeque},
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
};

pub struct App {
    repo: Option<Repo>,
    refs: Vec<Ref>,
    reference: usize,
    commits: Vec<Commit>,
    more: bool,
    selected: Option<usize>,
    parent: usize,
    files: Vec<File>,
    file_rows: Vec<FileRow>,
    file: Option<usize>,
    view: Option<View>,
    raw: Option<Result<String>>,
    show_raw: bool,
    show_all: bool,
    jump: Option<usize>,
    active_change: Option<usize>,
    layout: Option<CodeLayout>,
    full_window: Option<FullWindow>,
    history_preview: HistoryPreview,
    keyboard: Option<Target>,
    arrows: Vec<Direction>,
    reveal_focus: bool,
    reference_button: Option<egui::Id>,
    reference_cursor: Option<usize>,
    visible_file_rows: std::ops::Range<usize>,
    engine: Result<Engine, String>,
    sender: mpsc::Sender<(u64, Result<Loaded>)>,
    receiver: mpsc::Receiver<(u64, Result<Loaded>)>,
    serial: u64,
    pending: Option<&'static str>,
    error: Option<String>,
}

const FILE_ROW_HEIGHT: f32 = 26.0;

fn style_buttons(ctx: &egui::Context) {
    ctx.all_styles_mut(|style| {
        style.spacing.button_padding = vec2(12.0, 4.0);
        let widgets = &mut style.visuals.widgets;
        for state in [
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
            &mut widgets.open,
        ] {
            state.corner_radius = egui::CornerRadius::same(4);
        }
    });
}

fn set_ui_font(ctx: &egui::Context) {
    // Read the system font at runtime, rather than distributing Apple's font.
    let Ok(bytes) = std::fs::read("/System/Library/Fonts/SFNS.ttf") else {
        return;
    };
    let mut fonts = egui::FontDefinitions::default();
    let name = "San Francisco".to_owned();
    fonts
        .font_data
        .insert(name.clone(), Arc::new(egui::FontData::from_owned(bytes)));
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .insert(0, name);
    ctx.set_fonts(fonts);
}

enum Loaded {
    Repository(Repo, Vec<Ref>, Vec<Commit>),
    Refresh(Vec<Ref>, usize, Vec<Commit>, bool),
    History(Vec<Commit>, bool),
    Files(Vec<File>),
    Change(View),
    Patch(Result<String>),
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, directory: Option<PathBuf>) -> Self {
        cc.egui_ctx.set_zoom_factor(1.0);
        set_ui_font(&cc.egui_ctx);
        style_buttons(&cc.egui_ctx);
        let mut app = Self::with_engine(Engine::discover().map_err(|error| format!("{error:#}")));
        if let Some(directory) = directory {
            app.open(&cc.egui_ctx, directory);
        }
        app
    }

    fn with_engine(engine: Result<Engine, String>) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            repo: None,
            refs: Vec::new(),
            reference: 0,
            commits: Vec::new(),
            more: false,
            selected: None,
            parent: 0,
            files: Vec::new(),
            file_rows: Vec::new(),
            file: None,
            view: None,
            raw: None,
            show_raw: false,
            show_all: false,
            jump: None,
            active_change: None,
            layout: None,
            full_window: None,
            history_preview: HistoryPreview::default(),
            keyboard: Some(Target::Open),
            arrows: Vec::new(),
            reveal_focus: false,
            reference_button: None,
            reference_cursor: None,
            visible_file_rows: 0..0,
            engine,
            sender,
            receiver,
            serial: 0,
            pending: None,
            error: None,
        }
    }

    fn work(
        &mut self,
        ctx: &egui::Context,
        label: &'static str,
        task: impl FnOnce() -> Result<Loaded> + Send + 'static,
    ) {
        self.serial += 1;
        let serial = self.serial;
        self.pending = Some(label);
        self.error = None;
        let tx = self.sender.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = task();
            let _ = tx.send((serial, result));
            ctx.request_repaint();
        });
    }

    fn open(&mut self, ctx: &egui::Context, directory: PathBuf) {
        self.repo = None;
        self.refs.clear();
        self.commits.clear();
        self.history_preview = HistoryPreview::default();
        self.keyboard = Some(Target::Open);
        self.reference_cursor = None;
        self.visible_file_rows = 0..0;
        self.reference = 0;
        self.more = false;
        self.selected = None;
        self.files.clear();
        self.clear_diff();
        self.work(ctx, "Opening repository…", move || {
            let repo = Repo::open(&directory)?;
            let refs = repo.refs()?;
            let history = repo.history(&refs[0].target, 0)?;
            Ok(Loaded::Repository(repo, refs, history))
        });
    }

    fn refresh(&mut self, ctx: &egui::Context) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let reference = (self.reference != 0).then(|| self.refs[self.reference].name.clone());
        let selected = self.selected.map(|i| self.commits[i].id.clone());
        let previously_loaded = self.commits.len();
        self.work(ctx, REFRESHING, move || {
            let refs = repo.refs()?;
            let reference = refreshed_ref(&refs, reference.as_deref());
            let selected = selected.as_deref();
            let target = &refs[reference].target;
            let mut history = repo.history(target, 0)?;
            let mut more = history.len() == PAGE_SIZE;
            // Try to keep a commit the user selected on an older page without
            // traversing all of a rewritten history to find it.
            while more
                && history.len() <= previously_loaded
                && selected.is_some_and(|id| !history.iter().any(|c| c.id == id))
            {
                let page = repo.history(target, history.len())?;
                more = page.len() == PAGE_SIZE;
                history.extend(page);
            }
            Ok(Loaded::Refresh(refs, reference, history, more))
        });
    }

    fn history(&mut self, ctx: &egui::Context, reference: usize, append: bool) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let target = self.refs[reference].target.clone();
        let skip = if append { self.commits.len() } else { 0 };
        self.reference = reference;
        if !append {
            self.commits.clear();
            self.selected = None;
            self.files.clear();
            self.clear_diff();
        }
        self.work(ctx, "Loading history…", move || {
            Ok(Loaded::History(repo.history(&target, skip)?, append))
        });
    }

    fn choose_commit(&mut self, ctx: &egui::Context, index: usize, parent: usize) {
        self.selected = Some(index);
        self.parent = parent;
        self.files.clear();
        self.clear_diff();
        let Some((repo, comparison)) = self.comparison() else {
            return;
        };
        self.work(ctx, "Loading changed files…", move || {
            Ok(Loaded::Files(repo.files(&comparison)?))
        });
    }

    fn choose_file(&mut self, ctx: &egui::Context, index: usize) {
        let Some((repo, comparison)) = self.comparison() else {
            return;
        };
        self.clear_diff();
        self.file = Some(index);
        let file = self.files[index].clone();
        let engine = self.engine.clone();
        self.work(ctx, "Comparing revisions…", move || {
            Ok(Loaded::Change(structural::view(
                engine,
                &repo,
                &comparison,
                &file,
            )))
        });
    }

    fn open_full_file(&mut self, ctx: &egui::Context, index: usize) {
        let Some((repo, comparison)) = self.comparison() else {
            return;
        };
        let file = self.files[index].clone();
        let engine = self.engine.clone();
        let title = file.label();
        let revision = comparison
            .parent
            .as_ref()
            .map_or_else(|| "empty tree".to_owned(), |id| short(id).to_owned());
        let caption = format!("{} vs {}", short(&comparison.commit), revision);
        let (sender, receiver) = mpsc::channel();
        let id = egui::ViewportId::from_hash_of("full-file-window");
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            let _ = sender.send(structural::full_file(engine, &repo, &file));
            repaint.request_repaint_of(egui::ViewportId::ROOT);
        });
        self.full_window = Some(FullWindow {
            title,
            caption,
            receiver: Some(receiver),
            result: None,
            layout: None,
            reset_scroll: true,
        });
        ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Focus);
    }

    fn clear_diff(&mut self) {
        self.file = None;
        self.view = None;
        self.raw = None;
        self.show_raw = false;
        self.show_all = false;
        self.jump = None;
        self.active_change = None;
        self.layout = None;
    }

    fn comparison(&self) -> Option<(Repo, Comparison)> {
        let repo = self.repo.clone()?;
        let commit = self.commits.get(self.selected?)?;
        Some((
            repo,
            Comparison {
                commit: commit.id.clone(),
                parent: commit.parents.get(self.parent).cloned(),
            },
        ))
    }

    fn request_patch(&mut self, ctx: &egui::Context) {
        if self.raw.is_some() {
            return;
        }
        let Some(file) = self.file.map(|index| self.files[index].clone()) else {
            return;
        };
        let Some((repo, comparison)) = self.comparison() else {
            return;
        };
        self.work(ctx, "Loading Git patch…", move || {
            Ok(Loaded::Patch(repo.patch(&comparison, &file)))
        });
    }

    fn receive(&mut self, ctx: &egui::Context) {
        while let Ok((serial, result)) = self.receiver.try_recv() {
            if serial != self.serial {
                continue;
            }
            self.pending = None;
            match result {
                Ok(Loaded::Repository(repo, refs, history)) => {
                    self.repo = Some(repo);
                    self.refs = refs;
                    self.more = history.len() == PAGE_SIZE;
                    self.commits = history;
                    if !self.commits.is_empty() {
                        self.choose_commit(ctx, 0, 0);
                    }
                }
                Ok(Loaded::Refresh(refs, reference, history, more)) => {
                    self.history_preview = HistoryPreview::default();
                    let selection = self.selected.map(|i| &self.commits[i]);
                    let keep = selection.and_then(|old| {
                        history
                            .iter()
                            .position(|c| c.id == old.id && c.parents == old.parents)
                    });
                    self.refs = refs;
                    self.reference = reference;
                    self.commits = history;
                    self.more = more;
                    if let Some(index) = keep {
                        self.selected = Some(index);
                    } else if self.commits.is_empty() {
                        self.selected = None;
                        self.files.clear();
                        self.clear_diff();
                    } else {
                        self.choose_commit(ctx, 0, 0);
                    }
                }
                Ok(Loaded::History(history, append)) => {
                    self.more = history.len() == PAGE_SIZE;
                    self.commits.extend(history);
                    if !append && !self.commits.is_empty() {
                        self.choose_commit(ctx, 0, 0);
                    }
                }
                Ok(Loaded::Files(files)) => {
                    self.file_rows = group_files(&files);
                    self.files = files;
                    if let Some(index) = self.file_rows.iter().find_map(|row| match row {
                        FileRow::File { index, .. } => Some(*index),
                        FileRow::Directory { .. } => None,
                    }) {
                        self.choose_file(ctx, index);
                    }
                }
                Ok(Loaded::Change(view)) => self.view = Some(view),
                Ok(Loaded::Patch(patch)) => self.raw = Some(patch),
                Err(error) => self.error = Some(format!("{error:#}")),
            }
        }
    }

    fn navigate(&mut self, ctx: &egui::Context) {
        let arrows = std::mem::take(&mut self.arrows);
        if self.repo.is_none() || self.pending == Some(REFRESHING) || egui::Popup::is_any_open(ctx)
        {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Tab)) {
            self.keyboard = None;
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
        if !ctx.input_mut(navigation::activate) {
            return;
        }
        self.activate(ctx, target);
    }

    fn move_focus(&mut self, ctx: &egui::Context, direction: Direction) {
        let Some(target) = self.keyboard else {
            return;
        };
        {
            let files: Vec<_> = if self.files.is_empty() {
                Vec::new()
            } else {
                self.file_rows
                    .iter()
                    .filter_map(|row| match row {
                        FileRow::File { index, .. } => Some(*index),
                        _ => None,
                    })
                    .collect()
            };
            let routes = Routes {
                commits: self.commits.len(),
                current_commit: self.selected,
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
                self.keyboard = Some(next);
                self.reveal_focus = true;
            } else if target == Target::Diff {
                match direction {
                    Direction::Up => self.jump_change(-1),
                    Direction::Down => self.jump_change(1),
                    _ => {}
                }
            }
            self.history_preview.popup = None;
            self.history_preview.hover = PreviewHover::default();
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
            Target::Open => self.pick_repository(ctx),
            Target::Commit(i) if i < self.commits.len() && self.selected != Some(i) => {
                self.choose_commit(ctx, i, 0)
            }
            Target::File(i) if i < self.files.len() && self.file != Some(i) => {
                self.choose_file(ctx, i)
            }
            Target::Files => {
                if let Some(i) = self.file {
                    self.keyboard = Some(Target::File(i));
                    self.reveal_focus = true;
                }
            }
            Target::Diff => {
                if let Some(i) = self.active_change {
                    self.jump = Some(i);
                } else {
                    self.jump_change(1);
                }
            }
            _ => {}
        }
    }

    fn jump_change(&mut self, direction: i32) {
        if self.show_raw {
            return;
        }
        let Some(View::Rows { rows, .. }) = &self.view else {
            return;
        };
        if let Some(index) = next_change(rows, self.active_change, direction) {
            self.jump = Some(index);
            self.active_change = Some(index);
        }
    }

    fn pick_repository(&mut self, ctx: &egui::Context) {
        if let Some(folder) = rfd::FileDialog::new()
            .set_title("Open a Git repository")
            .pick_folder()
        {
            self.open(ctx, folder);
        }
    }

    fn top(&mut self, ui: &mut Ui) {
        let (open, reload) = repository_toolbar(
            ui,
            self.repo.as_ref().unwrap().0.as_path(),
            self.pending.is_none(),
            self.keyboard == Some(Target::Open),
        );
        if open {
            self.pick_repository(ui.ctx());
        }
        if reload {
            self.refresh(ui.ctx());
        }
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
    }

    fn history_panel(&mut self, ui: &mut Ui) {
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
        let mut selected = self.selected;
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
            .id_salt(("commit-list", self.reference))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (i, commit) in self.commits.iter().enumerate() {
                    let response = commit_row(
                        ui,
                        self.selected == Some(i),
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
            let id = egui::Id::unique(("commit-preview-size-v2", geometry.compact));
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
        if selected != self.selected
            && let Some(index) = selected
        {
            self.choose_commit(ui.ctx(), index, 0);
        }
    }

    fn commit_header(&mut self, ui: &mut Ui) {
        let Some(index) = self.selected else {
            return;
        };
        let commit = &self.commits[index];
        if self.pending == Some(REFRESHING) {
            ui.disable();
        }
        ui.add(
            egui::Label::new(RichText::new(&commit.subject).heading())
                .wrap()
                .selectable(true),
        );
        let mut parent = self.parent;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(short(&commit.id)).monospace())
                .on_hover_text(&commit.id);
            ui.label(RichText::new(format!("{} · {}", commit.author, commit.date)).weak());
            if commit.parents.len() > 1 {
                egui::ComboBox::from_id_salt("parent")
                    .selected_text(format!(
                        "Parent {} · {}",
                        self.parent + 1,
                        short(&commit.parents[self.parent])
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
            } else if let Some(id) = commit.parents.first() {
                ui.label(RichText::new(format!("vs {}", short(id))).weak())
                    .on_hover_text(id);
            } else {
                ui.label(RichText::new("No parent in local history").weak());
            }
        });
        if parent != self.parent {
            self.choose_commit(ui.ctx(), index, parent);
        }
    }

    fn files_panel(&mut self, ui: &mut Ui) {
        if self.pending == Some(REFRESHING) {
            ui.disable();
        }
        let heading = ui.heading(format!("Changed files ({})", self.files.len()));
        if self.keyboard == Some(Target::Files) {
            focus_ring(ui, &heading);
        }
        ui.separator();
        if self.files.is_empty() {
            return;
        }
        let mut selected = self.file;
        let mut full_file = None;
        let mut scroll = ScrollArea::vertical()
            .id_salt(("file-list", self.selected, self.parent))
            .auto_shrink([false, false]);
        if self.reveal_focus
            && let Some(Target::File(index)) = self.keyboard
            && let Some(row) = self
                .file_rows
                .iter()
                .position(|row| matches!(row, FileRow::File { index: i, .. } if *i == index))
            && !self.visible_file_rows.contains(&row)
        {
            scroll = scroll.vertical_scroll_offset(
                row as f32 * (FILE_ROW_HEIGHT + ui.spacing().item_spacing.y),
            );
        }
        scroll.show_rows(ui, FILE_ROW_HEIGHT, self.file_rows.len(), |ui, range| {
            self.visible_file_rows = range.clone();
            for row in &self.file_rows[range] {
                match row {
                    FileRow::Directory { path, depth } => directory_row(ui, path, *depth),
                    FileRow::File { index, depth } => {
                        let file = &self.files[*index];
                        let name = Path::new(&file.new_path)
                            .file_name()
                            .unwrap_or(&file.new_path)
                            .to_string_lossy();
                        let (badge, status, color) =
                            file_status(&file.status, ui.visuals().dark_mode);
                        let width = ui.available_width();
                        ui.horizontal(|ui| {
                            ui.add_space(tree_indent(*depth, width));
                            let response = ui
                                .add(
                                    egui::Button::selectable(
                                        self.file == Some(*index),
                                        (
                                            RichText::new(badge).monospace().strong().color(color),
                                            name.as_ref().atom_shrink(true),
                                            Atom::grow(),
                                        ),
                                    )
                                    .truncate()
                                    .min_size(vec2(ui.available_width(), FILE_ROW_HEIGHT)),
                                )
                                .on_hover_text(format!(
                                    "{status} ({}) · {}",
                                    file.status,
                                    file.label()
                                ));
                            if self.keyboard == Some(Target::File(*index)) {
                                focus_ring(ui, &response);
                                if self.reveal_focus {
                                    response.scroll_to_me(None);
                                    self.reveal_focus = false;
                                }
                            }
                            if response.clicked() {
                                self.keyboard = Some(Target::File(*index));
                                selected = Some(*index);
                            }
                            response.context_menu(|ui| {
                                if ui.button("Open Full File").clicked() {
                                    full_file = Some(*index);
                                    ui.close();
                                }
                            });
                        });
                    }
                }
            }
        });
        if selected != self.file
            && let Some(index) = selected
        {
            self.choose_file(ui.ctx(), index);
        }
        if let Some(index) = full_file {
            self.open_full_file(ui.ctx(), index);
        }
    }

    fn diff_panel(&mut self, ui: &mut Ui) {
        if self.pending == Some(REFRESHING) {
            ui.disable();
        }
        let Some(index) = self.file else {
            if self.pending.is_none() && self.selected.is_some() && self.error.is_none() {
                ui.label("No files changed in this comparison.");
            }
            return;
        };
        let title = self.files[index].label();
        let title_response = ui
            .add(egui::Label::new(RichText::new(&title).heading()).truncate())
            .on_hover_text(&title);
        if self.keyboard == Some(Target::Diff) {
            focus_ring(ui, &title_response);
        }
        let Some(view) = &self.view else {
            return;
        };
        let forced_patch = matches!(view, View::Raw { .. });
        if !forced_patch {
            let mut show_raw = self.show_raw;
            ui.horizontal(|ui| {
                ui.selectable_value(&mut show_raw, false, "Readable diff");
                ui.selectable_value(&mut show_raw, true, "Git patch");
            });
            if show_raw != self.show_raw {
                self.show_raw = show_raw;
                if show_raw {
                    self.request_patch(ui.ctx());
                }
            }
        }
        ui.separator();
        let id = (self.selected, self.parent, index);
        if self.show_raw {
            if let Some(patch) = &self.raw {
                show_patch(ui, id, patch);
            }
            return;
        }
        match self.view.as_ref().unwrap() {
            View::Raw { reason, patch } => {
                ui.label(format!("Git patch · {reason}"));
                show_patch(ui, id, patch);
            }
            View::Notice(message) => {
                ui.label(message);
            }
            View::Rows { label, rows } => {
                let mut navigation = 0i32;
                let has_previous = next_change(rows, self.active_change, -1).is_some();
                let has_next = next_change(rows, self.active_change, 1).is_some();
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(label).strong());
                    if change_button(ui, "Previous", -1.0, has_previous) {
                        navigation = -1;
                    }
                    if change_button(ui, "Next", 1.0, has_next) {
                        navigation = 1;
                    }
                    if ui.checkbox(&mut self.show_all, "Full file").changed() {
                        self.layout = None;
                    }
                });
                if navigation != 0 {
                    self.keyboard = Some(Target::Diff);
                    if let Some(index) = next_change(rows, self.active_change, navigation) {
                        self.jump = Some(index);
                        self.active_change = Some(index);
                    }
                }
                let width = (ui.available_width() - 14.0).max(120.0);
                let dark = ui.visuals().dark_mode;
                if self
                    .layout
                    .as_ref()
                    .is_none_or(|layout| (layout.width - width).abs() >= 0.5 || layout.dark != dark)
                {
                    self.layout = Some(CodeLayout::new(ui, rows, width, self.show_all));
                }
                let layout = self.layout.as_ref().unwrap();
                layout.paint_titles(ui);
                let mut scroll = ScrollArea::vertical()
                    .id_salt(("code-view", id))
                    .auto_shrink([false, false]);
                if let Some(jump) = self.jump.take()
                    && let Some(row) = layout.lines.iter().find(|line| line.index == Some(jump))
                {
                    // Clamp here: egui only clamps after painting, so an offset past the
                    // end would show one frame of misplaced content before snapping back.
                    scroll = scroll.vertical_scroll_offset(jump_offset(
                        row.y,
                        layout.height,
                        ui.available_height(),
                    ));
                }
                scroll.show_viewport(ui, |ui, viewport| {
                    layout.paint(ui, viewport, self.active_change)
                });
            }
        }
    }
}

impl App {
    /// Take unmodified arrow keys before egui sees them. egui otherwise moves its own
    /// widget focus at the end of the frame, which trails behind Diffdog's ring.
    fn intercept_arrows(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if self.repo.is_none() || self.keyboard.is_none() || egui::Popup::is_any_open(ctx) {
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

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        self.intercept_arrows(ctx, raw_input);
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.receive(ui.ctx());
        self.navigate(ui.ctx());
        if let Some(window) = &mut self.full_window
            && window.show(ui.ctx())
        {
            self.full_window = None;
        }
        if self.repo.is_some() {
            let frame = self.pane_frame(ui, Pane::Toolbar, egui::Frame::side_top_panel);
            egui::Panel::top("toolbar")
                .frame(frame)
                .show(ui, |ui| self.top(ui));
        }
        if let Some(status) = self.pending {
            egui::Panel::bottom("work-status").show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(status);
                });
            });
        }
        if self.repo.is_none() {
            egui::CentralPanel::default().show(ui, |ui| {
                if welcome_screen(ui, self.pending.is_none(), self.error.as_deref()) {
                    self.pick_repository(ui.ctx());
                }
            });
            return;
        }
        egui::Panel::top("commit").show(ui, |ui| self.commit_header(ui));
        let history_frame = self.pane_frame(ui, Pane::History, egui::Frame::side_top_panel);
        egui::Panel::left("history")
            .frame(history_frame)
            .default_size(265.0)
            .size_range(165.0..=380.0)
            .resizable(true)
            .show(ui, |ui| self.history_panel(ui));
        if self.selected.is_none() {
            egui::CentralPanel::default().show(ui, |ui| {
                if self.pending.is_none() {
                    ui.label("No commits in this history.");
                }
            });
            return;
        }
        let files_frame = self.pane_frame(ui, Pane::Files, egui::Frame::side_top_panel);
        egui::Panel::left("files")
            .frame(files_frame)
            .default_size(215.0)
            .size_range(135.0..=360.0)
            .resizable(true)
            .show(ui, |ui| self.files_panel(ui));
        let diff_frame = self.pane_frame(ui, Pane::Diff, egui::Frame::central_panel);
        egui::CentralPanel::default()
            .frame(diff_frame)
            .show(ui, |ui| self.diff_panel(ui));
    }
}

fn welcome_screen(ui: &mut Ui, can_open: bool, error: Option<&str>) -> bool {
    let bounds = ui.max_rect();
    egui::Area::new(egui::Id::unique("welcome"))
        .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .constrain_to(bounds)
        .fade_in(false)
        .show(ui.ctx(), |ui| {
            ui.set_max_width((bounds.width() - 24.0).clamp(0.0, 500.0));
            ui.vertical_centered(|ui| {
                ui.heading("Read what changed.");
                ui.label(
                    "Open a local Git repository to browse commits and inspect structural diffs.",
                );
                ui.add_space(10.0);
                let open = ui
                    .add_enabled(can_open, egui::Button::new("Open Repository…"))
                    .clicked();
                if let Some(error) = error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                open
            })
            .inner
        })
        .inner
}

/// Blend a pane background slightly toward the theme's primary (selection) color.
fn focused_fill(base: Color32, primary: Color32, dark: bool) -> Color32 {
    base.lerp_to_gamma(primary, if dark { 0.07 } else { 0.05 })
}

impl App {
    fn pane_frame(
        &self,
        ui: &Ui,
        pane: Pane,
        frame: fn(&egui::Style) -> egui::Frame,
    ) -> egui::Frame {
        let frame = frame(ui.style());
        if self.keyboard.map(Target::pane) != Some(pane) {
            return frame;
        }
        let visuals = ui.visuals();
        frame.fill(focused_fill(
            frame.fill,
            visuals.selection.bg_fill,
            visuals.dark_mode,
        ))
    }
}

/// egui's `ComboBox` stores its popup state under the button id with this suffix.
fn reference_popup_id(button: egui::Id) -> egui::Id {
    button.with("popup")
}

fn focus_ring(ui: &Ui, response: &egui::Response) {
    ui.painter().rect_stroke(
        response.rect,
        4.0,
        egui::Stroke::new(1.2, ui.visuals().selection.bg_fill),
        egui::StrokeKind::Inside,
    );
}

fn repository_toolbar(ui: &mut Ui, path: &Path, can_refresh: bool, focused: bool) -> (bool, bool) {
    ui.horizontal(|ui| {
        let button = ui.button("Open Repository…");
        if focused {
            focus_ring(ui, &button);
        }
        let open = button.clicked();
        let refresh = ui
            .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let refresh = ui.add_enabled_ui(can_refresh, refresh_icon).inner.clicked();
                let path = path.to_string_lossy();
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(RichText::new(path.as_ref()).weak()).truncate())
                        .on_hover_text(path);
                });
                refresh
            })
            .inner;
        (open, refresh)
    })
    .inner
}

fn refresh_icon(ui: &mut Ui) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(24.0, 24.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), "Refresh repository")
    });
    let color = if response.hovered() {
        ui.visuals().text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    let stroke = egui::Stroke::new(1.4, color);
    let center = rect.center();
    let point = |degrees: f32| center + egui::Vec2::angled(degrees.to_radians()) * 6.0;
    let arc = (0..=20).map(|i| point(38.0 + i as f32 * 14.0)).collect();
    let end = point(318.0);
    ui.painter().line(arc, stroke);
    ui.painter().line(
        vec![end + vec2(0.3, -3.8), end, end + vec2(-3.8, 0.2)],
        stroke,
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Refresh local branches, tags, and commits (does not fetch)")
}

struct PreviewFiles {
    files: Vec<File>,
    rows: Vec<FileRow>,
}

impl PreviewFiles {
    fn new(files: Vec<File>) -> Self {
        let rows = group_files(&files);
        Self { files, rows }
    }
}

type PreviewResult = Result<PreviewFiles, String>;

struct PreviewAnchor {
    commit: String,
    row: egui::Rect,
    window: egui::Rect,
    closing: bool,
}

struct PreviewGeometry {
    compact: bool,
    bounds: egui::Rect,
    default_size: egui::Vec2,
    min_size: egui::Vec2,
}

impl PreviewGeometry {
    fn new(screen: egui::Rect, history_right: f32) -> Self {
        let wide_width = screen.width() / 3.0;
        let remaining = screen.right() - history_right;
        let compact = screen.width() < 1080.0 || remaining < wide_width;
        let left = if compact {
            screen.left()
        } else {
            history_right + 2.0
        };
        let bounds = egui::Rect::from_min_max(pos2(left, screen.top()), screen.max);
        let width = if compact { bounds.width() } else { wide_width };
        Self {
            compact,
            bounds,
            default_size: vec2(width, bounds.height()).min(bounds.size()),
            min_size: vec2(300.0, 275.0).min(bounds.size()),
        }
    }
}

const PREVIEW_HOVER_DELAY: f64 = 0.24;
const PREVIEW_SWITCH_DELAY: f64 = 0.14;
const PREVIEW_CLOSE_GRACE: f64 = 0.22;

#[derive(Default)]
struct PreviewHover {
    target: Option<(String, f64)>,
    close_deadline: Option<f64>,
}

impl PreviewHover {
    fn remaining(&mut self, commit: Option<&str>, now: f64, was_open: bool) -> f64 {
        let Some(commit) = commit else {
            self.target = None;
            return 0.0;
        };
        if let Some((id, deadline)) = &self.target
            && id == commit
        {
            return (deadline - now).max(0.0);
        }
        let delay = if was_open {
            PREVIEW_SWITCH_DELAY
        } else {
            PREVIEW_HOVER_DELAY
        };
        self.target = Some((commit.to_owned(), now + delay));
        delay
    }

    fn linger(&mut self, now: f64, in_contact: bool) -> f64 {
        if in_contact {
            self.close_deadline = None;
            return PREVIEW_CLOSE_GRACE;
        }
        (*self.close_deadline.get_or_insert(now + PREVIEW_CLOSE_GRACE) - now).max(0.0)
    }
}

#[derive(Default)]
struct HistoryPreview {
    hover: PreviewHover,
    popup: Option<PreviewAnchor>,
    dismissed_row: Option<egui::Rect>,
    recent: VecDeque<(String, PreviewResult)>,
    pending: Option<(String, mpsc::Receiver<PreviewResult>)>,
}

impl HistoryPreview {
    fn receive(&mut self) {
        let Some((_, pending)) = &self.pending else {
            return;
        };
        let result = match pending.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err("Could not load changed files".into()),
        };
        let (id, _) = self.pending.take().unwrap();
        if self.recent.len() == 12 {
            self.recent.pop_front();
        }
        self.recent.push_back((id, result));
    }

    fn changes(
        &mut self,
        ctx: &egui::Context,
        repo: &Repo,
        commit: &Commit,
    ) -> Option<&PreviewResult> {
        if let Some(index) = self.recent.iter().position(|(id, _)| id == &commit.id) {
            return Some(&self.recent[index].1);
        }
        if self.pending.is_none() {
            let repo = repo.clone();
            let comparison = Comparison {
                commit: commit.id.clone(),
                parent: commit.parents.first().cloned(),
            };
            let (sender, receiver) = mpsc::channel();
            self.pending = Some((commit.id.clone(), receiver));
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let _ = sender.send(
                    repo.files(&comparison)
                        .map(PreviewFiles::new)
                        .map_err(|error| format!("{error:#}")),
                );
                ctx.request_repaint();
            });
        }
        None
    }
}

fn show_commit_preview(ui: &mut Ui, commit: &Commit, changes: Option<&PreviewResult>) -> bool {
    let size = ui.available_size_before_wrap();
    ui.set_min_size(size);
    ui.horizontal(|ui| {
        ui.strong("Commit details");
    });
    let open = ui.button("View commit").clicked();
    ScrollArea::vertical()
        .id_salt(("preview-details", &commit.id))
        .max_height((size.y * 0.46).max(60.0))
        .auto_shrink([false, true])
        .show(ui, |ui| {
            commit_metadata(ui, commit);
            ui.separator();
            ui.add(
                egui::Label::new(RichText::new(&commit.subject).strong())
                    .wrap()
                    .selectable(true),
            );
            if !commit.body.trim().is_empty() {
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(commit.body.trim_end())
                        .wrap()
                        .selectable(true),
                );
            }
        });
    ui.separator();
    match changes {
        None => {
            ui.strong("Changed files");
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Loading…");
            });
        }
        Some(Err(error)) => {
            ui.strong("Changed files");
            preview_text(ui, error, 4);
        }
        Some(Ok(changes)) => {
            ui.strong(format!("Changed files ({})", changes.files.len()));
            if commit.parents.len() > 1 {
                ui.weak(format!(
                    "Compared with first parent {}",
                    short(&commit.parents[0])
                ));
            }
            if changes.files.is_empty() {
                ui.weak("No files changed.");
            }
            ScrollArea::both()
                .id_salt(("preview-file-tree", &commit.id))
                .auto_shrink([false, false])
                .show_rows(ui, FILE_ROW_HEIGHT, changes.rows.len(), |ui, range| {
                    for row in &changes.rows[range] {
                        match row {
                            FileRow::Directory { path, depth } => {
                                show_directory_row(ui, path, *depth, false)
                            }
                            FileRow::File { index, depth } => {
                                let file = &changes.files[*index];
                                let name = Path::new(&file.new_path)
                                    .file_name()
                                    .unwrap_or(&file.new_path)
                                    .to_string_lossy();
                                let (badge, status, color) =
                                    file_status(&file.status, ui.visuals().dark_mode);
                                ui.horizontal(|ui| {
                                    ui.set_min_height(FILE_ROW_HEIGHT);
                                    ui.add_space(*depth as f32 * 12.0);
                                    ui.label(
                                        RichText::new(badge).monospace().strong().color(color),
                                    )
                                    .on_hover_text(status);
                                    ui.add(egui::Label::new(name.as_ref()).extend())
                                        .on_hover_text(file.label());
                                });
                            }
                        }
                    }
                });
        }
    }
    open
}

fn commit_metadata(ui: &mut Ui, commit: &Commit) {
    let parents = if commit.parents.is_empty() {
        "No parent in local history".into()
    } else {
        commit.parents.join("\n")
    };
    let width = ui.available_width();
    let fields = [
        ("Commit", commit.id.as_str()),
        ("Parents", &parents),
        (
            "Author",
            &format!("{} <{}>", commit.author, commit.author_email),
        ),
        ("Authored", &commit.date),
        (
            "Committer",
            &format!("{} <{}>", commit.committer, commit.committer_email),
        ),
        ("Committed", &commit.committed_date),
    ];
    egui::Grid::new("commit-metadata")
        .num_columns(2)
        .min_col_width(0.0)
        .spacing(vec2(12.0, 4.0))
        .show(ui, |ui| {
            for (name, value) in fields {
                ui.add(egui::Label::new(RichText::new(name).strong()).extend());
                preview_text_at(ui, value, 3, (width - 83.0).max(40.0));
                ui.end_row();
            }
        });
}

fn preview_text(ui: &mut Ui, text: &str, max_rows: usize) {
    preview_text_at(ui, text, max_rows, ui.available_width());
}

fn preview_text_at(ui: &mut Ui, text: &str, max_rows: usize, width: f32) {
    // Bound work before laying out exceptionally long commit messages or paths.
    let mut end = text.len().min(4096);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut layout = LayoutJob::default();
    layout.wrap.max_width = width;
    layout.wrap.max_rows = max_rows;
    let format = TextFormat {
        font_id: FontId::proportional(13.0),
        color: ui.visuals().text_color(),
        ..Default::default()
    };
    layout.append(&text[..end], 0.0, format.clone());
    if end != text.len() {
        layout.append("…", 0.0, format);
    }
    let galley = ui.painter().layout_job(layout);
    ui.add(egui::Label::new(galley).extend());
}

struct FullWindow {
    title: String,
    caption: String,
    receiver: Option<mpsc::Receiver<Result<FullFile>>>,
    result: Option<Result<FullFile>>,
    layout: Option<CodeLayout>,
    reset_scroll: bool,
}

impl FullWindow {
    fn show(&mut self, ctx: &egui::Context) -> bool {
        if let Some(receiver) = &self.receiver {
            match receiver.try_recv() {
                Ok(result) => {
                    self.result = Some(result);
                    self.receiver = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.result = Some(Err(anyhow::anyhow!(
                        "The source viewer could not load this file"
                    )));
                    self.receiver = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("full-file-window"),
            egui::ViewportBuilder::default()
                .with_title(format!("{} — Full File", self.title))
                .with_inner_size([1140.0, 780.0])
                .with_min_inner_size([560.0, 320.0]),
            |ui, class| {
                if ui.input(|input| input.viewport().close_requested()) {
                    return true;
                }
                let mut close = false;
                egui::CentralPanel::default().show(ui, |ui| {
                    if class == egui::ViewportClass::EmbeddedWindow && ui.button("Close").clicked()
                    {
                        close = true;
                    }
                    ui.add(egui::Label::new(RichText::new(&self.title).heading()).truncate())
                        .on_hover_text(&self.title);
                    ui.label(RichText::new(&self.caption).weak());
                    match &self.result {
                        None => {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label("Loading full file…");
                            });
                        }
                        Some(Err(error)) => {
                            ui.colored_label(ui.visuals().error_fg_color, format!("{error:#}"));
                        }
                        Some(Ok(file)) => {
                            ui.label(&file.label);
                            let width = (ui.available_width() - 14.0).max(120.0);
                            let dark = ui.visuals().dark_mode;
                            if self.layout.as_ref().is_none_or(|layout| {
                                (layout.width - width).abs() >= 0.5 || layout.dark != dark
                            }) {
                                self.layout = Some(CodeLayout::build(
                                    ui,
                                    &file.rows,
                                    width,
                                    true,
                                    Some(&file.syntax),
                                ));
                            }
                            let layout = self.layout.as_ref().unwrap();
                            layout.paint_titles(ui);
                            if file.rows.is_empty() {
                                ui.label("No source lines to display.");
                            }
                            let mut scroll = ScrollArea::vertical()
                                .id_salt("full-file-scroll")
                                .auto_shrink([false, false]);
                            if std::mem::take(&mut self.reset_scroll) {
                                scroll = scroll.vertical_scroll_offset(0.0);
                            }
                            scroll
                                .show_viewport(ui, |ui, viewport| layout.paint(ui, viewport, None));
                        }
                    }
                });
                close
            },
        )
    }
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

const REFRESHING: &str = "Refreshing repository…";

fn refreshed_ref(refs: &[Ref], reference: Option<&str>) -> usize {
    reference
        .and_then(|name| refs.iter().position(|r| r.name == name))
        .unwrap_or(0)
}

#[derive(Debug, PartialEq, Eq)]
enum FileRow {
    Directory { path: PathBuf, depth: usize },
    File { index: usize, depth: usize },
}

#[derive(Default)]
struct Directory<'a> {
    files: Vec<(&'a Path, usize)>,
    children: BTreeMap<&'a std::ffi::OsStr, Directory<'a>>,
}

fn group_files(files: &[File]) -> Vec<FileRow> {
    let mut root = Directory::default();
    for (index, file) in files.iter().enumerate() {
        let path = Path::new(&file.new_path);
        let mut directory = &mut root;
        if let Some(parent) = path.parent() {
            for part in parent.components() {
                directory = directory.children.entry(part.as_os_str()).or_default();
            }
        }
        directory.files.push((path, index));
    }
    let mut rows = Vec::new();
    if !files.is_empty() {
        root.flatten(PathBuf::new(), 0, &mut rows);
    }
    rows
}

impl Directory<'_> {
    fn flatten(mut self, path: PathBuf, depth: usize, rows: &mut Vec<FileRow>) {
        rows.push(FileRow::Directory {
            path: path.clone(),
            depth,
        });
        self.files.sort_unstable();
        rows.extend(self.files.into_iter().map(|(_, index)| FileRow::File {
            index,
            depth: depth + 1,
        }));
        for (name, child) in self.children {
            child.flatten(path.join(name), depth + 1, rows);
        }
    }
}

fn directory_row(ui: &mut Ui, path: &Path, depth: usize) {
    show_directory_row(ui, path, depth, true);
}

fn show_directory_row(ui: &mut Ui, path: &Path, depth: usize, truncate: bool) {
    let name = path
        .file_name()
        .map_or_else(|| "Repository root".into(), |name| name.to_string_lossy());
    let width = ui.available_width();
    ui.horizontal(|ui| {
        ui.set_min_height(FILE_ROW_HEIGHT);
        if depth != 0 {
            ui.add_space(if truncate {
                tree_indent(depth - 1, width)
            } else {
                (depth - 1) as f32 * 12.0
            });
            let (icon, _) =
                ui.allocate_exact_size(vec2(9.0, FILE_ROW_HEIGHT), egui::Sense::hover());
            let c = icon.center();
            ui.painter().line(
                vec![
                    c + vec2(-3.0, -1.5),
                    c + vec2(0.0, 1.5),
                    c + vec2(3.0, -1.5),
                ],
                egui::Stroke::new(1.0, ui.visuals().weak_text_color()),
            );
        }
        // Keep the label at its natural width; a full-width add_sized cell centers it.
        let label = egui::Label::new(RichText::new(name.as_ref()).weak());
        ui.add(if truncate {
            label.truncate()
        } else {
            label.extend()
        })
        .on_hover_text(if depth == 0 {
            name
        } else {
            path.to_string_lossy()
        });
    });
}

fn tree_indent(depth: usize, width: f32) -> f32 {
    // Keep names visible even for deep paths in a narrow sidebar.
    (depth as f32 * 12.0).min((width * 0.33).max(0.0))
}

fn file_status(status: &str, dark: bool) -> (&'static str, &'static str, Color32) {
    let (badge, label, light, night) = match status.as_bytes().first() {
        Some(b'A') => ("A", "Added", [19, 108, 45], [125, 232, 150]),
        Some(b'M') => ("M", "Modified", [144, 76, 0], [255, 191, 96]),
        Some(b'D') => ("D", "Deleted", [165, 29, 60], [255, 136, 158]),
        Some(b'R') => ("R", "Renamed", [39, 94, 167], [140, 198, 255]),
        Some(b'C') => ("C", "Copied", [0, 108, 110], [119, 224, 221]),
        Some(b'T') => ("T", "File type changed", [110, 56, 164], [210, 169, 255]),
        Some(b'U') => ("U", "Unmerged", [157, 38, 83], [255, 149, 201]),
        Some(b'B') => ("B", "Pairing broken", [130, 72, 33], [245, 171, 132]),
        Some(b'X') => ("X", "Unknown Git status", [85, 85, 85], [183, 183, 183]),
        _ => ("?", "Unknown Git status", [85, 85, 85], [183, 183, 183]),
    };
    let [r, g, b] = if dark { night } else { light };
    (badge, label, Color32::from_rgb(r, g, b))
}

fn jump_offset(row_y: f32, content_height: f32, viewport_height: f32) -> f32 {
    (row_y - 34.0).clamp(0.0, (content_height - viewport_height).max(0.0))
}

fn change_button(ui: &mut Ui, label: &str, direction: f32, enabled: bool) -> bool {
    ui.add_enabled_ui(enabled, |ui| change_button_inner(ui, label, direction))
        .inner
}

fn change_button_inner(ui: &mut Ui, label: &str, direction: f32) -> bool {
    let icon = egui::IdSalt::new("change-arrow");
    let button = egui::Button::new((Atom::custom(icon, vec2(11.0, 11.0)), label)).atom_ui(ui);
    if let Some(rect) = button.rect(icon) {
        let center = rect.center();
        let color = ui.style().interact(&button.response).text_color();
        let stroke = egui::Stroke::new(1.35, color);
        let tip = center + vec2(0.0, 4.0 * direction);
        let elbow = center + vec2(0.0, 0.5 * direction);
        ui.painter()
            .line_segment([center - vec2(0.0, 4.0 * direction), tip], stroke);
        ui.painter().line(
            vec![elbow - vec2(3.5, 0.0), tip, elbow + vec2(3.5, 0.0)],
            stroke,
        );
    }
    let hint = if ui.is_enabled() {
        format!("{label} change")
    } else {
        format!("No {} change", label.to_lowercase())
    };
    button
        .response
        .on_hover_text(hint.clone())
        .on_disabled_hover_text(hint)
        .clicked()
}

fn show_patch(ui: &mut Ui, id: (Option<usize>, usize, usize), patch: &Result<String>) {
    let patch = match patch {
        Ok(patch) => patch,
        Err(error) => {
            ui.colored_label(ui.visuals().error_fg_color, format!("{error:#}"));
            return;
        }
    };
    if ui.button("Copy patch").clicked() {
        ui.ctx().copy_text(patch.clone());
    }
    if patch.is_empty() {
        ui.label("Git did not produce a patch for this selection.");
        return;
    }
    let lines = patch.lines().collect::<Vec<_>>();
    let dark = ui.visuals().dark_mode;
    ScrollArea::both()
        .id_salt(("raw-patch", id))
        .auto_shrink([false, false])
        .show_rows(ui, 17.0, lines.len(), |ui, range| {
            for line in &lines[range] {
                let mut text = RichText::new(*line).monospace();
                if line.starts_with(['+', '-'])
                    && !line.starts_with("+++ ")
                    && !line.starts_with("--- ")
                {
                    text = text.color(diff_color(line.starts_with('-'), dark));
                } else if line.starts_with("@@") {
                    text = text.strong();
                }
                ui.add(egui::Label::new(text).extend());
            }
        });
}

fn next_change(rows: &[Row], current: Option<usize>, direction: i32) -> Option<usize> {
    if direction > 0 {
        (current.map_or(0, |i| i + 1)..rows.len()).find(|&i| starts_change(rows, i))
    } else {
        (0..current.unwrap_or(rows.len()))
            .rev()
            .find(|&i| starts_change(rows, i))
    }
}

fn starts_change(rows: &[Row], i: usize) -> bool {
    rows[i].changed() && (i == 0 || !rows[i - 1].changed())
}

const GUTTER: f32 = 43.0;
const MIN_ROW: f32 = 21.0;

struct CodeLayout {
    width: f32,
    dark: bool,
    lines: Vec<DisplayRow>,
    height: f32,
}
struct DisplayRow {
    index: Option<usize>,
    y: f32,
    height: f32,
    old: Option<Cell>,
    new: Option<Cell>,
    gap: usize,
}
struct Cell {
    number: usize,
    changed: bool,
    galley: Arc<Galley>,
}

impl CodeLayout {
    fn new(ui: &Ui, rows: &[Row], width: f32, full: bool) -> Self {
        Self::build(ui, rows, width, full, None)
    }

    fn build(
        ui: &Ui,
        rows: &[Row],
        width: f32,
        full: bool,
        syntax: Option<&[Vec<Vec<crate::syntax::Span>>; 2]>,
    ) -> Self {
        let mut lines = Vec::new();
        let mut height = 0.0;
        let mut gap = 0;
        let code_width = (width / 2.0 - GUTTER - 8.0).max(16.0);
        let dark = ui.visuals().dark_mode;
        let flush_gap = |lines: &mut Vec<_>, height: &mut f32, gap: &mut usize| {
            if *gap > 0 {
                lines.push(DisplayRow {
                    index: None,
                    y: *height,
                    height: MIN_ROW,
                    old: None,
                    new: None,
                    gap: *gap,
                });
                *height += MIN_ROW;
                *gap = 0;
            }
        };
        for (i, row) in rows.iter().enumerate() {
            if !full
                && !rows[i.saturating_sub(4)..(i + 5).min(rows.len())]
                    .iter()
                    .any(Row::changed)
            {
                gap += 1;
                continue;
            }
            flush_gap(&mut lines, &mut height, &mut gap);
            let cell = |line: &Line, before: bool| {
                let normal = ui.visuals().text_color();
                let changed = diff_color(before, dark);
                let job = if let Some(syntax) = syntax {
                    let spans = syntax[usize::from(!before)]
                        .get(line.number - 1)
                        .map_or(&[][..], Vec::as_slice);
                    full_code_job(line, code_width, normal, spans, before, dark)
                } else {
                    code_job(line, code_width, normal, changed)
                };
                Cell {
                    number: line.number,
                    changed: !line.changes.is_empty(),
                    galley: ui.painter().layout_job(job),
                }
            };
            let old = row.old.as_ref().map(|line| cell(line, true));
            let new = row.new.as_ref().map(|line| cell(line, false));
            let row_height = old
                .iter()
                .chain(new.iter())
                .map(|cell| cell.galley.size().y + 4.0)
                .fold(MIN_ROW, f32::max);
            lines.push(DisplayRow {
                index: Some(i),
                y: height,
                height: row_height,
                old,
                new,
                gap: 0,
            });
            height += row_height;
        }
        flush_gap(&mut lines, &mut height, &mut gap);
        Self {
            width,
            dark,
            lines,
            height,
        }
    }

    fn pane_origins(&self, left: f32) -> [f32; 2] {
        [left, left + self.width / 2.0]
    }

    fn paint_titles(&self, ui: &mut Ui) {
        let (rect, _) = ui.allocate_exact_size(vec2(self.width, 24.0), egui::Sense::hover());
        let painter = ui.painter_at(rect);
        for (title, x) in ["Before", "After"]
            .into_iter()
            .zip(self.pane_origins(rect.left()))
        {
            painter.text(
                pos2(x + GUTTER, rect.center().y),
                egui::Align2::LEFT_CENTER,
                title,
                FontId::proportional(13.0),
                ui.visuals().text_color(),
            );
        }
    }

    fn paint(&self, ui: &mut Ui, viewport: egui::Rect, active: Option<usize>) {
        let (rect, _) = ui.allocate_exact_size(vec2(self.width, self.height), egui::Sense::hover());
        let colors = ui.visuals();
        let painter = ui.painter_at(rect);
        let start = self
            .lines
            .partition_point(|line| line.y + line.height < viewport.min.y);
        let [left, middle] = self.pane_origins(rect.left());
        for row in &self.lines[start..] {
            if row.y > viewport.max.y {
                break;
            }
            let y = rect.top() + row.y;
            let top = pos2(rect.left(), y);
            let row_rect = egui::Rect::from_min_size(top, vec2(self.width, row.height));
            if active.is_some() && row.index == active {
                painter.rect_filled(row_rect, 0.0, colors.widgets.active.weak_bg_fill);
            }
            if row.gap > 0 {
                let color = colors.weak_text_color();
                for x in [9.0, 13.0, 17.0] {
                    painter.circle_filled(top + vec2(x, row.height / 2.0), 1.0, color);
                }
                painter.text(
                    top + vec2(24.0, row.height / 2.0),
                    egui::Align2::LEFT_CENTER,
                    format!("{} aligned rows hidden", row.gap),
                    FontId::proportional(12.0),
                    color,
                );
                continue;
            }
            for (cell, x, before) in [(&row.old, left, true), (&row.new, middle, false)] {
                if let Some(cell) = cell {
                    painter.text(
                        pos2(x + GUTTER - 8.0, y + 2.0),
                        egui::Align2::RIGHT_TOP,
                        cell.number.to_string(),
                        FontId::monospace(12.0),
                        if cell.changed {
                            diff_color(before, self.dark)
                        } else {
                            colors.weak_text_color()
                        },
                    );
                    let cell_clip = egui::Rect::from_min_size(
                        pos2(x + GUTTER, y),
                        vec2(self.width / 2.0 - GUTTER - 5.0, row.height),
                    );
                    painter.with_clip_rect(cell_clip).galley(
                        pos2(x + GUTTER, y + 2.0),
                        cell.galley.clone(),
                        colors.text_color(),
                    );
                } else {
                    painter.circle_filled(
                        pos2(x + GUTTER - 12.0, y + 9.0),
                        1.4,
                        colors.weak_text_color(),
                    );
                }
            }
        }
        painter.vline(
            middle,
            rect.y_range(),
            ui.visuals().widgets.noninteractive.bg_stroke,
        );
    }
}

fn full_code_job(
    line: &Line,
    width: f32,
    normal: Color32,
    syntax: &[crate::syntax::Span],
    before: bool,
    dark: bool,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    let tint = diff_color(before, dark).gamma_multiply(0.13);
    let mut boundaries = vec![0, line.text.len()];
    boundaries.extend(
        syntax
            .iter()
            .flat_map(|span| [span.bytes.start, span.bytes.end]),
    );
    boundaries.extend(line.changes.iter().flat_map(|&(start, end)| [start, end]));
    boundaries.sort_unstable();
    boundaries.dedup();
    let (mut token, mut change) = (0, 0);
    for bounds in boundaries.windows(2) {
        let start = bounds[0];
        while syntax
            .get(token)
            .is_some_and(|span| span.bytes.end <= start)
        {
            token += 1;
        }
        while line.changes.get(change).is_some_and(|span| span.1 <= start) {
            change += 1;
        }
        let color = syntax
            .get(token)
            .filter(|span| span.bytes.start <= start)
            .map_or(normal, |span| {
                let [r, g, b] = if dark { span.dark } else { span.light };
                let color = Color32::from_rgb(r, g, b);
                if dark && egui::Rgba::from(color).intensity() < 0.19 {
                    color.lerp_to_gamma(Color32::WHITE, 0.26)
                } else {
                    color
                }
            });
        let background = if line.changes.get(change).is_some_and(|span| span.0 <= start) {
            tint
        } else {
            Color32::TRANSPARENT
        };
        job.append(
            &display_code(&line.text[start..bounds[1]]),
            0.0,
            TextFormat {
                font_id: FontId::monospace(13.0),
                color,
                background,
                ..Default::default()
            },
        );
    }
    job
}

fn code_job(line: &Line, width: f32, normal: Color32, changed: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    let mut append = |text: &str, color| {
        if !text.is_empty() {
            job.append(
                &display_code(text),
                0.0,
                TextFormat {
                    font_id: FontId::monospace(13.0),
                    color,
                    ..Default::default()
                },
            );
        }
    };
    let mut previous = 0;
    for &(start, end) in &line.changes {
        append(&line.text[previous..start], normal);
        append(&line.text[start..end], changed);
        previous = end;
    }
    append(&line.text[previous..], normal);
    job
}

fn display_code(text: &str) -> String {
    let mut display = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch == '\t' {
            display.push_str("    ");
        } else if ch.is_control()
            || matches!(ch, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}')
        {
            display.extend(ch.escape_unicode());
        } else {
            display.push(ch);
        }
    }
    display
}

fn diff_color(before: bool, dark: bool) -> Color32 {
    let rgb = Color32::from_rgb;
    match (before, dark) {
        (true, true) => rgb(255, 149, 151),
        (false, true) => rgb(151, 235, 154),
        (true, false) => rgb(153, 32, 50),
        (false, false) => rgb(16, 105, 48),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refresh_reads_new_local_commits_and_branches_without_losing_selection() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let git = |args: &[&str]| {
            crate::process::run(
                std::process::Command::new("/usr/bin/git")
                    .current_dir(dir.path())
                    .env("GIT_CONFIG_GLOBAL", "/dev/null")
                    .env("GIT_CONFIG_NOSYSTEM", "1")
                    .env("GIT_AUTHOR_NAME", "Fixture")
                    .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
                    .env("GIT_COMMITTER_NAME", "Fixture")
                    .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
                    .args(args),
                8192,
            )
        };
        git(&["init", "--initial-branch=demo", "--template="])?;
        git(&["commit", "--allow-empty", "-m", "Before refresh"])?;
        let ctx = egui::Context::default();
        let mut app = App::with_engine(Err("Not needed by this fixture".into()));
        let wait = |app: &mut App| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while app.pending.is_some() && std::time::Instant::now() < deadline {
                app.receive(&ctx);
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            assert!(
                app.pending.is_none() && app.error.is_none(),
                "{:?}",
                app.error
            );
        };
        app.open(&ctx, dir.path().to_owned());
        wait(&mut app);
        assert_eq!(app.commits.len(), 1);
        assert_eq!(app.selected, Some(0));
        let original = app.commits[0].id.clone();
        git(&["commit", "--allow-empty", "-m", "After refresh"])?;
        git(&["branch", "new-branch"])?;
        app.refresh(&ctx);
        wait(&mut app);
        assert!(
            app.refs
                .iter()
                .any(|reference| reference.name == "Branch: new-branch")
        );
        assert_eq!(app.commits[0].subject, "After refresh");
        assert_eq!(app.commits[app.selected.unwrap()].id, original);
        Ok(())
    }

    #[test]
    fn hover_preview_shows_commit_details_and_changed_file_statuses() {
        let commit = Commit {
            id: "abcd1234".repeat(5),
            parents: vec!["1234abcd".repeat(5), "aaaa0000".repeat(5)],
            author: "Review Author".into(),
            author_email: "author@example.invalid".into(),
            date: "2026-01-01T00:00:00Z".into(),
            committer: "Review Committer".into(),
            committer_email: "committer@example.invalid".into(),
            committed_date: "2026-01-02T00:00:00Z".into(),
            subject: "Review subject".into(),
            body: "A useful description of the change.".into(),
        };
        let file = |status: &str, path: &str| File {
            status: status.into(),
            old_path: path.into(),
            new_path: path.into(),
            old: None,
            new: None,
        };
        let files = Ok(PreviewFiles::new(vec![
            file("M", "src/modified.rs"),
            file("A", "src/added.rs"),
            file("D", "src/deleted.rs"),
            file("A", &format!("src/{}.rs", "long-file-name-".repeat(24))),
        ]));
        let mut output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
            let preview = ui.allocate_ui_with_layout(
                vec2(600.0, 650.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_max_size(vec2(600.0, 650.0));
                    show_commit_preview(ui, &commit, Some(&files))
                },
            );
            assert!(!preview.inner);
            assert!(
                preview.response.rect.width() <= 603.0 && preview.response.rect.height() <= 653.0,
                "Unexpected preview size: {:?}",
                preview.response.rect
            );
        });
        output.textures_delta.clear();
        let mut texts = Vec::new();
        for shape in &output.shapes {
            collect_text(&shape.shape, &mut texts);
        }
        for expected in [
            "Review subject",
            "A useful description",
            "author@example.invalid",
            "committer@example.invalid",
            "first parent 1234abcd",
            "Changed files (4)",
            "Repository root",
            "src",
            "modified.rs",
            "added.rs",
            "deleted.rs",
            "M",
            "A",
            "D",
        ] {
            assert!(
                texts
                    .iter()
                    .any(|text| text.galley.text().contains(expected)),
                "Missing {expected}"
            );
        }
        let x = |starts: &str| {
            texts
                .iter()
                .find(|text| text.galley.text().starts_with(starts))
                .unwrap()
                .pos
                .x
        };
        assert_eq!(x("Commit"), x("Authored"));
        assert_eq!(x("abcd1234"), x("Review Author"));
        let y = |starts: &str| {
            texts
                .iter()
                .find(|text| text.galley.text().starts_with(starts))
                .unwrap()
                .pos
                .y
        };
        assert_eq!(x("Changed files"), x("Commit details"));
        assert!(y("Changed files") > y("A useful description"));
    }

    #[test]
    fn button_style_adds_padding_and_reduces_rounding_in_both_themes() {
        let ctx = egui::Context::default();
        style_buttons(&ctx);
        for theme in [egui::Theme::Dark, egui::Theme::Light] {
            let style = ctx.style_of(theme);
            assert_eq!(style.spacing.button_padding, vec2(12.0, 4.0));
            assert_eq!(
                style.visuals.widgets.inactive.corner_radius,
                egui::CornerRadius::same(4)
            );
            assert_eq!(
                style.visuals.widgets.hovered.corner_radius,
                style.visuals.widgets.inactive.corner_radius
            );
        }
    }

    #[test]
    fn welcome_actions_are_vertically_centered() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(pos2(0.0, 0.0), vec2(950.0, 640.0));
        let input = || egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        for _ in 0..2 {
            let mut output = ctx.run_ui(input(), |ui| {
                egui::CentralPanel::default()
                    .show(ui, |ui| assert!(!welcome_screen(ui, true, None)));
            });
            output.textures_delta.clear();
            let mut texts = Vec::new();
            for shape in &output.shapes {
                collect_text(&shape.shape, &mut texts);
            }
            if let (Some(heading), Some(button)) = (
                texts
                    .iter()
                    .find(|t| t.galley.text() == "Read what changed."),
                texts.iter().find(|t| t.galley.text() == "Open Repository…"),
            ) {
                let center_y = (heading.pos.y + button.pos.y + button.galley.size().y) * 0.5;
                assert!((center_y - screen.center().y).abs() <= 8.0);
                return;
            }
        }
        panic!("Welcome actions were not rendered");
    }

    #[test]
    fn preview_waits_then_switches_within_the_close_grace() {
        let mut hover = PreviewHover::default();
        assert_eq!(hover.remaining(Some("first"), 1.0, false), 0.24);
        assert!((hover.remaining(Some("first"), 1.07, false) - 0.17).abs() < 0.000001);
        assert_eq!(hover.remaining(Some("first"), 1.241, false), 0.0);
        assert_eq!(hover.linger(1.241, true), 0.22);
        assert!((hover.linger(1.30, false) - 0.22).abs() < 0.000001);
        assert!(hover.linger(1.39, false) > 0.0);
        assert_eq!(hover.remaining(Some("second"), 1.40, true), 0.14);
        assert_eq!(hover.linger(1.40, true), 0.22);
        assert_eq!(hover.remaining(Some("second"), 1.541, true), 0.0);
        assert_eq!(hover.remaining(None, 1.55, true), 0.0);
        assert!(hover.linger(1.55, false) > 0.0);
        assert_eq!(hover.linger(1.771, false), 0.0);
    }

    #[test]
    fn system_sans_renders_ui_text_without_changing_the_code_font() {
        if !Path::new("/System/Library/Fonts/SFNS.ttf").is_file() {
            return;
        }
        let sample = |system: bool| {
            let ctx = egui::Context::default();
            if system {
                set_ui_font(&ctx);
            }
            let mut widths = [0.0; 2];
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                for (width, font) in widths
                    .iter_mut()
                    .zip([FontId::proportional(14.0), FontId::monospace(14.0)])
                {
                    let galley = ui.painter().layout_no_wrap(
                        "Commit details WWWiii".into(),
                        font,
                        Color32::WHITE,
                    );
                    *width = galley.size().x;
                }
            });
            output.textures_delta.clear();
            widths
        };
        let default = sample(false);
        let system = sample(true);
        assert!(system[0] > 0.0 && system[0] != default[0]);
        assert_eq!(system[1], default[1]);
    }

    #[test]
    fn preview_uses_one_third_width_on_wide_windows_and_full_width_on_small_windows() {
        let desktop = PreviewGeometry::new(
            egui::Rect::from_min_size(pos2(0.0, 0.0), vec2(1500.0, 800.0)),
            290.0,
        );
        assert!(!desktop.compact);
        assert_eq!(desktop.default_size, vec2(500.0, 800.0));
        assert_eq!(desktop.bounds.left(), 292.0);
        let compact = PreviewGeometry::new(
            egui::Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 500.0)),
            264.0,
        );
        assert!(compact.compact);
        assert_eq!(compact.default_size, vec2(900.0, 500.0));
        assert_eq!(compact.bounds.left(), 0.0);
    }

    #[test]
    fn refresh_tracks_refs_by_name_not_tip_or_position() {
        let refs = [
            Ref {
                name: "Current checkout (new)".into(),
                target: "new-tip".into(),
            },
            Ref {
                name: "Branch: a".into(),
                target: "a-tip".into(),
            },
            Ref {
                name: "Branch: b".into(),
                target: "moved-tip".into(),
            },
        ];
        assert_eq!(refreshed_ref(&refs, Some("Branch: b")), 2);
        assert_eq!(refreshed_ref(&refs, Some("Branch: deleted")), 0);
        assert_eq!(refreshed_ref(&refs, None), 0);
    }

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
            group_files(&files),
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
    fn directory_labels_follow_indentation_not_text_width() {
        let mut left = 0.0;
        let mut output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
            ui.allocate_ui(vec2(240.0, 120.0), |ui| {
                ui.set_width(240.0);
                left = ui.next_widget_position().x;
                directory_row(ui, Path::new(""), 0);
                directory_row(ui, Path::new("src"), 1);
                directory_row(ui, Path::new("long-directory-name"), 1);
                directory_row(ui, Path::new("src/nested"), 2);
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
        };
        let ctx = egui::Context::default();
        let mut app = App::with_engine(Err("unused".into()));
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
    fn only_the_focused_pane_is_tinted_slightly_toward_the_primary_color() {
        let mut app = App::with_engine(Err("unused".into()));
        let mut output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
            let base = egui::Frame::side_top_panel(ui.style()).fill;
            let primary = ui.visuals().selection.bg_fill;
            for (target, focused) in [
                (Target::Commit(0), Pane::History),
                (Target::File(1), Pane::Files),
                (Target::Diff, Pane::Diff),
                (Target::Open, Pane::Toolbar),
            ] {
                app.keyboard = Some(target);
                for pane in [Pane::Toolbar, Pane::History, Pane::Files, Pane::Diff] {
                    let fill = app.pane_frame(ui, pane, egui::Frame::side_top_panel).fill;
                    if pane == focused {
                        assert_ne!(fill, base);
                        let distance = |a: Color32, b: Color32| {
                            (0..3).map(|i| a[i].abs_diff(b[i]) as u32).sum::<u32>()
                        };
                        assert!(
                            distance(fill, primary) < distance(base, primary),
                            "tint must move toward the primary color"
                        );
                        assert!(distance(fill, base) <= 24, "tint must stay subtle");
                    } else {
                        assert_eq!(fill, base);
                    }
                }
            }
            app.keyboard = None;
            assert_eq!(
                app.pane_frame(ui, Pane::History, egui::Frame::side_top_panel)
                    .fill,
                base
            );
        });
        output.textures_delta.clear();
    }

    #[test]
    fn space_and_return_open_the_branch_dropdown() {
        for activation in [egui::Key::Space, egui::Key::Enter] {
            let ctx = egui::Context::default();
            let mut app = App::with_engine(Err("unused".into()));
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

    #[test]
    fn change_jumps_never_scroll_past_the_content() {
        assert_eq!(jump_offset(10.0, 2000.0, 500.0), 0.0);
        assert_eq!(jump_offset(800.0, 2000.0, 500.0), 766.0);
        assert_eq!(jump_offset(1900.0, 2000.0, 500.0), 1500.0);
        assert_eq!(jump_offset(300.0, 200.0, 500.0), 0.0);
    }

    #[test]
    fn change_navigation_reports_availability_in_each_direction() {
        let line = |changed| Line {
            number: 1,
            text: "x".into(),
            changes: if changed { vec![(0, 1)] } else { Vec::new() },
        };
        let rows: Vec<_> = [false, true, true, false, true, false]
            .into_iter()
            .map(|changed| Row {
                old: Some(line(changed)),
                new: None,
            })
            .collect();
        assert_eq!(next_change(&rows, None, 1), Some(1));
        assert_eq!(next_change(&rows, None, -1), Some(4));
        assert_eq!(next_change(&rows, Some(1), -1), None);
        assert_eq!(next_change(&rows, Some(1), 1), Some(4));
        assert_eq!(next_change(&rows, Some(4), 1), None);

        let arrow_colors = |enabled| {
            let mut colors = Vec::new();
            let mut output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
                assert!(!change_button(ui, "Next", 1.0, enabled));
            });
            output.textures_delta.clear();
            fn collect(shape: &egui::Shape, colors: &mut Vec<Color32>) {
                match shape {
                    egui::Shape::LineSegment { stroke, .. } => colors.push(stroke.color),
                    egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, colors)),
                    _ => {}
                }
            }
            for shape in &output.shapes {
                collect(&shape.shape, &mut colors);
            }
            colors
        };
        let (enabled, disabled) = (arrow_colors(true), arrow_colors(false));
        assert!(!enabled.is_empty() && !disabled.is_empty());
        assert_ne!(enabled[0], disabled[0], "Disabled arrows should be faded");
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

    #[test]
    fn only_changed_spans_get_diff_foreground_colors() {
        let line = Line {
            number: 1,
            text: "const café = 3;".into(),
            changes: vec![(8, 11)],
        };
        for (before, dark) in [(true, true), (false, true), (true, false), (false, false)] {
            let changed = diff_color(before, dark);
            let job = code_job(&line, 400.0, Color32::GRAY, changed);
            let sections: Vec<_> = job
                .sections
                .iter()
                .map(|section| {
                    (
                        &job.text[section.byte_range.start.0..section.byte_range.end.0],
                        section.format.color,
                    )
                })
                .collect();
            assert_eq!(
                sections,
                [
                    ("const ca", Color32::GRAY),
                    ("fé", changed),
                    (" = 3;", Color32::GRAY)
                ]
            );
            assert!(
                job.sections
                    .iter()
                    .all(|section| section.format.background == Color32::TRANSPARENT
                        && section.format.underline == egui::Stroke::NONE)
            );
        }
    }

    #[test]
    fn full_file_tints_only_changes_without_overriding_syntax_colors() {
        let line = Line {
            number: 1,
            text: "café".into(),
            changes: vec![(2, 5)],
        };
        let token = crate::syntax::Span {
            bytes: 0..5,
            dark: [220, 190, 230],
            light: [90, 38, 110],
        };
        for before in [true, false] {
            let job = full_code_job(
                &line,
                400.0,
                Color32::GRAY,
                std::slice::from_ref(&token),
                before,
                true,
            );
            assert_eq!(job.sections.len(), 2);
            let (unchanged, changed) = (&job.sections[0].format, &job.sections[1].format);
            assert_eq!(unchanged.color, changed.color);
            assert_ne!(changed.color, Color32::GRAY);
            assert_eq!(unchanged.background, Color32::TRANSPARENT);
            assert_eq!(
                changed.background,
                diff_color(before, true).gamma_multiply(0.13)
            );
            assert!((1..50).contains(&changed.background.a()));
        }
    }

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

    fn collect_text<'a>(shape: &'a egui::Shape, texts: &mut Vec<&'a egui::epaint::TextShape>) {
        match shape {
            egui::Shape::Text(text) => texts.push(text),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect_text(shape, texts)),
            _ => {}
        }
    }

    #[test]
    fn pane_titles_align_with_code_and_only_changed_gutters_are_colored() {
        let line = |number, text: &str, changed| Line {
            number,
            text: text.into(),
            changes: if changed {
                vec![(0, text.len())]
            } else {
                Vec::new()
            },
        };
        let rows = [
            Row {
                old: Some(line(12, "before code", true)),
                new: Some(line(41, "after code", false)),
            },
            Row {
                old: Some(line(13, "unchanged old", false)),
                new: Some(line(42, "added code", true)),
            },
            Row {
                old: None,
                new: Some(line(43, "only here", true)),
            },
        ];
        let mut expected = [Color32::TRANSPARENT; 3];
        let mut output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
            let dark = ui.visuals().dark_mode;
            expected = [
                diff_color(true, dark),
                diff_color(false, dark),
                ui.visuals().weak_text_color(),
            ];
            let layout = CodeLayout::new(ui, &rows, 500.0, true);
            layout.paint_titles(ui);
            ScrollArea::vertical()
                .show_viewport(ui, |ui, viewport| layout.paint(ui, viewport, None));
        });
        output.textures_delta.clear();
        let mut texts = Vec::new();
        for shape in &output.shapes {
            collect_text(&shape.shape, &mut texts);
        }
        let find = |contents| {
            texts
                .iter()
                .find(|text| text.galley.text() == contents)
                .unwrap()
        };
        assert_eq!(find("Before").pos.x, find("before code").pos.x);
        assert_eq!(find("After").pos.x, find("after code").pos.x);
        let gutter_x = find("Before").pos.x - 12.0;
        assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Circle(circle) if (circle.center.x - gutter_x).abs() < 1.0 && circle.fill == expected[2])));
        for (contents, color) in [
            ("12", expected[0]),
            ("42", expected[1]),
            ("13", expected[2]),
            ("41", expected[2]),
        ] {
            assert_eq!(find(contents).fallback_color, color);
        }
    }

    #[test]
    fn wrapped_code_still_has_one_source_number() {
        let text =
            "let name = \"a long source line that should wrap several times before it ends\";";
        let rows = [Row {
            old: Some(Line {
                number: 42,
                text: text.into(),
                changes: vec![(4, 8)],
            }),
            new: Some(Line {
                number: 45,
                text: "let id = 1;".into(),
                changes: vec![(4, 6)],
            }),
        }];
        let context = egui::Context::default();
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            let layout = CodeLayout::new(ui, &rows, 300.0, true);
            assert_eq!(layout.lines.len(), 1);
            let row = &layout.lines[0];
            let old_cell = row.old.as_ref().unwrap();
            assert!(old_cell.galley.rows.len() > 1);
            assert_eq!(old_cell.number, 42);
            assert_eq!(row.new.as_ref().unwrap().number, 45);
            assert!(row.height > MIN_ROW);
        });
        output.textures_delta.clear();
    }
}
