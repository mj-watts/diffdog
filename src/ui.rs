mod code_layout;
mod commit_details;
mod current;
mod diff;
mod editor;
mod file_tree;
mod files;
mod history;
mod jobs;
mod keyboard;
mod minimap;
mod repository;
mod selection;
mod session;
mod shell;
mod summary;
mod tab_strip;
mod tabs;
mod working_tree;

pub use tabs::App;

#[cfg(test)]
mod test_support;

use crate::{
    git::{Commit, Comparison, File, FileCounts, Ref, Repo, WorkingFile, WorkingSide},
    navigation::{Direction, Pane, Target},
    structural::{Engine, View},
};
use anyhow::Result;
use code_layout::CodeLayout;
use eframe::egui::{self, Ui};
use file_tree::FileRow;
use jobs::Loaded;
use repository::Snapshot;
use session::Selection;
use shell::welcome_screen;
use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    path::PathBuf,
    sync::mpsc,
    time::Instant,
};
use working_tree::WorkingBytes;

struct RepoView {
    id: u64,
    open_requested: bool,
    repo: Option<Repo>,
    refs: Vec<Ref>,
    reference: usize,
    has_working_tree: bool,
    show_working_tree: bool,
    current: current::Current,
    working_files: Option<Result<Vec<WorkingFile>>>,
    working_counts: Option<FileCounts>,
    working_side: WorkingSide,
    working_bytes: Option<WorkingBytes>,
    snapshot: Option<mpsc::Receiver<Snapshot>>,
    working_stamps: Option<Vec<Option<crate::git::WorktreeStamp>>>,
    repo_changes_detected: bool,
    attention: tab_strip::Attention,
    next_check: Option<Instant>,
    commits: Vec<Commit>,
    more: bool,
    selected: Option<usize>,
    parent: usize,
    files: Vec<File>,
    file_rows: Vec<FileRow>,
    file_search: files::FileSearch,
    collapsed_dirs: HashSet<PathBuf>,
    remembered_files: HashMap<Comparison, OsString>,
    reveal_selected_file: bool,
    startup_selection: Option<Selection>,
    remembered_working_file: Option<(OsString, WorkingSide)>,
    file: Option<usize>,
    view: Option<View>,
    raw: Option<Result<String>>,
    summary: summary::Summary,
    show_raw: bool,
    show_all: bool,
    jump: Option<usize>,
    diff_scroll_steps: i32,
    active_change: Option<usize>,
    layout: Option<CodeLayout>,
    diff_selection: Option<code_layout::Selection>,
    syntax: diff::SyntaxCache,
    keyboard: Option<Target>,
    arrows: Vec<Direction>,
    reveal_focus: bool,
    reference_button: Option<egui::Id>,
    reference_cursor: Option<usize>,
    engine: Result<Engine, String>,
    sender: mpsc::Sender<(u64, Result<Loaded>)>,
    receiver: mpsc::Receiver<(u64, Result<Loaded>)>,
    serial: u64,
    pending: Option<&'static str>,
    error: Option<String>,
    local_file_action: Option<mpsc::Receiver<Result<()>>>,
}

impl RepoView {
    fn with_engine(engine: Result<Engine, String>) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            id: 0,
            open_requested: false,
            repo: None,
            refs: Vec::new(),
            reference: 0,
            has_working_tree: false,
            show_working_tree: false,
            current: Default::default(),
            working_files: None,
            working_counts: None,
            working_side: WorkingSide::Unstaged,
            working_bytes: None,
            snapshot: None,
            working_stamps: None,
            repo_changes_detected: false,
            attention: Default::default(),
            next_check: None,
            commits: Vec::new(),
            more: false,
            selected: None,
            parent: 0,
            files: Vec::new(),
            file_rows: Vec::new(),
            file_search: Default::default(),
            collapsed_dirs: HashSet::new(),
            remembered_files: HashMap::new(),
            reveal_selected_file: false,
            startup_selection: None,
            remembered_working_file: None,
            file: None,
            view: None,
            raw: None,
            summary: Default::default(),
            show_raw: false,
            show_all: false,
            jump: None,
            diff_scroll_steps: 0,
            active_change: None,
            layout: None,
            diff_selection: None,
            syntax: diff::SyntaxCache::default(),
            keyboard: Some(Target::Open),
            arrows: Vec::new(),
            reveal_focus: false,
            reference_button: None,
            reference_cursor: None,
            engine,
            sender,
            receiver,
            serial: 0,
            pending: None,
            error: None,
            local_file_action: None,
        }
    }

    fn show(&mut self, ui: &mut Ui, colour_syntax: &mut bool) {
        if self.repo.is_some() {
            let frame = self.pane_frame(ui, Pane::Toolbar, egui::Frame::side_top_panel);
            egui::Panel::top("toolbar")
                .frame(frame)
                .show(ui, |ui| self.top(ui));
        }
        if let Some(status) = self
            .pending
            .filter(|&status| status != jobs::UPDATING_WORKING_DIFF)
        {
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
                    self.open_requested = true;
                }
            });
            return;
        }
        let history_frame = self.pane_frame(ui, Pane::History, egui::Frame::side_top_panel);
        egui::Panel::left("history")
            .frame(history_frame)
            .default_size(265.0)
            .size_range(165.0..=380.0)
            .resizable(true)
            .show(ui, |ui| self.history_panel(ui));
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
            .show(ui, |ui| {
                if self.current.active {
                    self.current_panel(ui);
                } else if self.selected.is_none() && !self.show_working_tree {
                    if self.pending.is_none() {
                        ui.label("No commits in this history.");
                    }
                } else {
                    self.diff_panel(ui, colour_syntax);
                }
            });
    }
}
