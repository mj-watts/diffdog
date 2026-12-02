mod code_layout;
mod diff;
mod file_tree;
mod files;
mod full_file;
mod history;
mod history_preview;
mod jobs;
mod keyboard;
mod repository;
mod selection;
mod shell;
mod tab_strip;
mod tabs;
mod working_tree;

pub use tabs::App;

#[cfg(test)]
mod test_support;

use crate::{
    git::{Commit, File, Ref, Repo, WorkingFile, WorkingSide},
    navigation::{Direction, Pane, Target},
    structural::{Engine, View},
};
use anyhow::Result;
use code_layout::CodeLayout;
use eframe::egui::{self, Ui};
use file_tree::FileRow;
use full_file::FullWindow;
use history_preview::HistoryPreview;
use jobs::Loaded;
use repository::Snapshot;
use shell::welcome_screen;
use std::{sync::mpsc, time::Instant};
use working_tree::WorkingBytes;

struct RepoView {
    id: u64,
    open_requested: bool,
    repo: Option<Repo>,
    refs: Vec<Ref>,
    reference: usize,
    has_working_tree: bool,
    show_working_tree: bool,
    working_files: Option<Result<Vec<WorkingFile>>>,
    working_side: WorkingSide,
    working_bytes: Option<WorkingBytes>,
    snapshot: Option<mpsc::Receiver<Snapshot>>,
    next_check: Option<Instant>,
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
            working_files: None,
            working_side: WorkingSide::Unstaged,
            working_bytes: None,
            snapshot: None,
            next_check: None,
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

    fn show(&mut self, ui: &mut Ui) {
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
        if self.selected.is_none() && !self.show_working_tree {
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
