use crate::{
    git::{Commit, Comparison, File, PAGE_SIZE, Ref, Repo, short},
    structural::{self, Engine, Line, Row, View},
};
use anyhow::Result;
use eframe::egui::{
    self, Color32, FontId, Galley, RichText, ScrollArea, TextFormat, Ui, pos2, text::LayoutJob,
    vec2,
};
use std::{
    path::PathBuf,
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
    file: Option<usize>,
    view: Option<View>,
    raw: Option<Result<String>>,
    show_raw: bool,
    show_all: bool,
    jump: Option<usize>,
    active_change: Option<usize>,
    layout: Option<CodeLayout>,
    engine: Result<Engine, String>,
    sender: mpsc::Sender<(u64, Result<Loaded>)>,
    receiver: mpsc::Receiver<(u64, Result<Loaded>)>,
    serial: u64,
    pending: Option<&'static str>,
    error: Option<String>,
}

enum Loaded {
    Repository(Repo, Vec<Ref>, Vec<Commit>),
    History(Vec<Commit>, bool),
    Files(Vec<File>),
    Change(View),
    Patch(Result<String>),
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, directory: Option<PathBuf>) -> Self {
        let (sender, receiver) = mpsc::channel();
        cc.egui_ctx.set_zoom_factor(1.0);
        let mut app = Self {
            repo: None,
            refs: Vec::new(),
            reference: 0,
            commits: Vec::new(),
            more: false,
            selected: None,
            parent: 0,
            files: Vec::new(),
            file: None,
            view: None,
            raw: None,
            show_raw: false,
            show_all: false,
            jump: None,
            active_change: None,
            layout: None,
            engine: Engine::discover().map_err(|error| format!("{error:#}")),
            sender,
            receiver,
            serial: 0,
            pending: None,
            error: None,
        };
        if let Some(directory) = directory {
            app.open(&cc.egui_ctx, directory);
        }
        app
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
                Ok(Loaded::History(history, append)) => {
                    self.more = history.len() == PAGE_SIZE;
                    self.commits.extend(history);
                    if !append && !self.commits.is_empty() {
                        self.choose_commit(ctx, 0, 0);
                    }
                }
                Ok(Loaded::Files(files)) => {
                    self.files = files;
                    if !self.files.is_empty() {
                        self.choose_file(ctx, 0);
                    }
                }
                Ok(Loaded::Change(view)) => self.view = Some(view),
                Ok(Loaded::Patch(patch)) => self.raw = Some(patch),
                Err(error) => self.error = Some(format!("{error:#}")),
            }
        }
    }

    fn top(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.heading("Diffdog");
            if ui.button("Open Repository…").clicked()
                && let Some(folder) = rfd::FileDialog::new()
                    .set_title("Open a Git repository")
                    .pick_folder()
            {
                self.open(ui.ctx(), folder);
            }
            if let Some(repo) = &self.repo {
                let path = repo.0.to_string_lossy();
                ui.add(egui::Label::new(RichText::new(path.as_ref()).weak()).truncate())
                    .on_hover_text(path);
            }
        });
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
    }

    fn history_panel(&mut self, ui: &mut Ui) {
        ui.heading("History");
        let mut reference = self.reference;
        egui::ComboBox::from_id_salt("reference")
            .width(ui.available_width())
            .truncate()
            .selected_text(&self.refs[self.reference].name)
            .show_ui(ui, |ui| {
                for (i, item) in self.refs.iter().enumerate() {
                    ui.selectable_value(&mut reference, i, &item.name);
                }
            });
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
        ScrollArea::vertical()
            .id_salt(("commit-list", self.reference))
            .auto_shrink([false, false])
            .show_rows(ui, 24.0, self.commits.len(), |ui, range| {
                for i in range {
                    let commit = &self.commits[i];
                    let title = format!("{}   {}", short(&commit.id), commit.subject);
                    let response = ui
                        .add_sized(
                            [ui.available_width(), 24.0],
                            egui::Button::selectable(self.selected == Some(i), title).truncate(),
                        )
                        .on_hover_text(format!(
                            "{}\n{} · {}",
                            commit.subject, commit.author, commit.date
                        ));
                    if response.clicked() {
                        selected = Some(i);
                    }
                }
            });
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
        ui.horizontal(|ui| {
            ui.add(egui::Label::new(RichText::new(&commit.subject).heading()).truncate())
                .on_hover_text(&commit.subject);
        });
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
        if !commit.body.trim().is_empty() {
            egui::CollapsingHeader::new("Commit message")
                .id_salt(&commit.id)
                .show(ui, |ui| {
                    ScrollArea::vertical().max_height(124.0).show(ui, |ui| {
                        ui.label(commit.body.trim());
                    });
                });
        }
        if parent != self.parent {
            self.choose_commit(ui.ctx(), index, parent);
        }
    }

    fn files_panel(&mut self, ui: &mut Ui) {
        ui.heading(format!("Changed files ({})", self.files.len()));
        ui.separator();
        let mut selected = self.file;
        ScrollArea::vertical()
            .id_salt(("file-list", self.selected, self.parent))
            .auto_shrink([false, false])
            .show_rows(ui, 24.0, self.files.len(), |ui, range| {
                for i in range {
                    let file = &self.files[i];
                    let name = file.label();
                    let label = format!("{}   {}", file.status, name);
                    if ui
                        .add_sized(
                            [ui.available_width(), 24.0],
                            egui::Button::selectable(self.file == Some(i), label).truncate(),
                        )
                        .on_hover_text(name)
                        .clicked()
                    {
                        selected = Some(i);
                    }
                }
            });
        if selected != self.file
            && let Some(index) = selected
        {
            self.choose_file(ui.ctx(), index);
        }
    }

    fn diff_panel(&mut self, ui: &mut Ui) {
        let Some(index) = self.file else {
            if self.pending.is_none() && self.selected.is_some() && self.error.is_none() {
                ui.label("No files changed in this comparison.");
            }
            return;
        };
        let title = self.files[index].label();
        ui.add(egui::Label::new(RichText::new(&title).heading()).truncate())
            .on_hover_text(&title);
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
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(label).strong());
                    if ui
                        .button("↑ Previous")
                        .on_hover_text("Previous change")
                        .clicked()
                    {
                        navigation = -1;
                    }
                    if ui.button("↓ Next").on_hover_text("Next change").clicked() {
                        navigation = 1;
                    }
                    if ui.checkbox(&mut self.show_all, "Full file").changed() {
                        self.layout = None;
                    }
                });
                if navigation != 0 {
                    let target = if navigation > 0 {
                        let start = self.active_change.map_or(0, |i| i + 1);
                        (start..rows.len()).find(|&i| starts_change(rows, i))
                    } else {
                        let end = self.active_change.unwrap_or(rows.len());
                        (0..end).rev().find(|&i| starts_change(rows, i))
                    };
                    if let Some(index) = target {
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
                let col_width = width / 2.0;
                ui.horizontal(|ui| {
                    ui.allocate_ui(vec2(col_width - ui.spacing().item_spacing.x, 20.0), |ui| {
                        ui.strong("Before");
                    });
                    ui.strong("After");
                });
                let mut scroll = ScrollArea::vertical()
                    .id_salt(("code-view", id))
                    .auto_shrink([false, false]);
                if let Some(jump) = self.jump.take()
                    && let Some(row) = layout.lines.iter().find(|line| line.index == Some(jump))
                {
                    scroll = scroll.vertical_scroll_offset((row.y - 34.0).max(0.0));
                }
                scroll.show_viewport(ui, |ui, viewport| {
                    layout.paint(ui, viewport, self.active_change)
                });
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.receive(ui.ctx());
        egui::Panel::top("toolbar").show(ui, |ui| self.top(ui));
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
                ui.vertical_centered(|ui| {
                    ui.add_space(70.0);
                    ui.heading("Read what changed.");
                    ui.label("Open a local Git repository to browse commits and inspect structural diffs.");
                });
            });
            return;
        }
        egui::Panel::left("history")
            .default_size(265.0)
            .size_range(165.0..=380.0)
            .resizable(true)
            .show(ui, |ui| self.history_panel(ui));
        egui::Panel::top("commit").show(ui, |ui| self.commit_header(ui));
        if self.selected.is_none() {
            egui::CentralPanel::default().show(ui, |ui| {
                if self.pending.is_none() {
                    ui.label("No commits in this history.");
                }
            });
            return;
        }
        egui::Panel::left("files")
            .default_size(215.0)
            .size_range(135.0..=360.0)
            .resizable(true)
            .show(ui, |ui| self.files_panel(ui));
        egui::CentralPanel::default().show(ui, |ui| self.diff_panel(ui));
    }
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
                    text = text.color(palette(line.starts_with('-'), dark).0);
                } else if line.starts_with("@@") {
                    text = text.strong();
                }
                ui.add(egui::Label::new(text).extend());
            }
        });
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
    galley: Arc<Galley>,
}

impl CodeLayout {
    fn new(ui: &Ui, rows: &[Row], width: f32, full: bool) -> Self {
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
            let cell = |line: &Line, before| Cell {
                number: line.number,
                galley: code_galley(ui, line, before, code_width),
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

    fn paint(&self, ui: &mut Ui, viewport: egui::Rect, active: Option<usize>) {
        let (rect, _) = ui.allocate_exact_size(vec2(self.width, self.height), egui::Sense::hover());
        let colors = ui.visuals();
        let painter = ui.painter_at(rect);
        let start = self
            .lines
            .partition_point(|line| line.y + line.height < viewport.min.y);
        let middle = rect.left() + self.width / 2.0;
        for row in &self.lines[start..] {
            if row.y > viewport.max.y {
                break;
            }
            let y = rect.top() + row.y;
            let top = pos2(rect.left(), y);
            let row_rect = egui::Rect::from_min_size(top, vec2(self.width, row.height));
            if active.is_some() && row.index == active {
                painter.rect_filled(row_rect, 0.0, colors.widgets.active.weak_bg_fill);
            } else if row.index.is_some_and(|i| i % 2 == 0) {
                painter.rect_filled(row_rect, 0.0, colors.faint_bg_color);
            }
            if row.gap > 0 {
                painter.text(
                    top + vec2(8.0, 10.0),
                    egui::Align2::LEFT_CENTER,
                    format!("⋯  {} aligned rows hidden", row.gap),
                    FontId::proportional(12.0),
                    colors.weak_text_color(),
                );
                continue;
            }
            for (cell, x) in [(&row.old, rect.left()), (&row.new, middle)] {
                if let Some(cell) = cell {
                    painter.text(
                        pos2(x + GUTTER - 8.0, y + 2.0),
                        egui::Align2::RIGHT_TOP,
                        cell.number.to_string(),
                        FontId::monospace(12.0),
                        colors.weak_text_color(),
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

fn code_galley(ui: &Ui, line: &Line, before: bool, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    let default = TextFormat {
        font_id: FontId::monospace(13.0),
        color: ui.visuals().text_color(),
        ..Default::default()
    };
    let (color, background) = palette(before, ui.visuals().dark_mode);
    let changed = TextFormat {
        color,
        background,
        ..default.clone()
    };
    let mut end = 0;
    for &(start, next) in &line.changes {
        job.append(&display_code(&line.text[end..start]), 0.0, default.clone());
        job.append(&display_code(&line.text[start..next]), 0.0, changed.clone());
        end = next;
    }
    job.append(&display_code(&line.text[end..]), 0.0, default);
    ui.painter().layout_job(job)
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

fn palette(before: bool, dark: bool) -> (Color32, Color32) {
    let rgb = Color32::from_rgb;
    match (before, dark) {
        (true, true) => (rgb(255, 184, 180), rgb(95, 43, 48)),
        (false, true) => (rgb(170, 242, 183), rgb(37, 77, 54)),
        (true, false) => (rgb(130, 22, 37), rgb(255, 220, 223)),
        (false, false) => (rgb(9, 86, 45), rgb(211, 246, 219)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
