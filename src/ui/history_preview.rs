pub(super) mod details;

use super::file_tree::{FileRow, group_files};
use crate::git::{Commit, Comparison, File, Repo};
use eframe::egui::{self, pos2, vec2};
use std::{collections::VecDeque, sync::mpsc};

pub(super) struct PreviewFiles {
    files: Vec<File>,
    rows: Vec<FileRow>,
}

impl PreviewFiles {
    fn new(files: Vec<File>) -> Self {
        let rows = group_files(&files);
        Self { files, rows }
    }
}

pub(super) type PreviewResult = Result<PreviewFiles, String>;

pub(super) struct PreviewAnchor {
    pub(super) commit: String,
    pub(super) row: egui::Rect,
    pub(super) window: egui::Rect,
    pub(super) closing: bool,
}

pub(super) struct PreviewGeometry {
    pub(super) compact: bool,
    pub(super) bounds: egui::Rect,
    pub(super) default_size: egui::Vec2,
    pub(super) min_size: egui::Vec2,
}

impl PreviewGeometry {
    pub(super) fn new(screen: egui::Rect, history_right: f32) -> Self {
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
pub(super) struct PreviewHover {
    target: Option<(String, f64)>,
    close_deadline: Option<f64>,
}

impl PreviewHover {
    pub(super) fn remaining(&mut self, commit: Option<&str>, now: f64, was_open: bool) -> f64 {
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

    pub(super) fn linger(&mut self, now: f64, in_contact: bool) -> f64 {
        if in_contact {
            self.close_deadline = None;
            return PREVIEW_CLOSE_GRACE;
        }
        (*self.close_deadline.get_or_insert(now + PREVIEW_CLOSE_GRACE) - now).max(0.0)
    }
}

#[derive(Default)]
pub(super) struct HistoryPreview {
    pub(super) hover: PreviewHover,
    pub(super) popup: Option<PreviewAnchor>,
    pub(super) dismissed_row: Option<egui::Rect>,
    recent: VecDeque<(String, PreviewResult)>,
    pending: Option<(String, mpsc::Receiver<PreviewResult>)>,
}

impl HistoryPreview {
    pub(super) fn hide(&mut self) {
        self.popup = None;
        self.hover = PreviewHover::default();
    }

    pub(super) fn receive(&mut self) {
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

    pub(super) fn changes(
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
