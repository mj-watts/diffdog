use super::RepoView;
use crate::{
    git::{Comparison, WorkingSide},
    navigation::Target,
    structural::{Line, Row, View},
    summary,
};
use anyhow::{Result, ensure};
use eframe::egui::{self, Color32, RichText, ScrollArea, Ui};
use std::{
    collections::{HashMap, hash_map::DefaultHasher},
    ffi::{OsStr, OsString},
    fmt::Write,
    hash::{Hash, Hasher},
    sync::mpsc::{self, Receiver, TryRecvError},
};

#[derive(PartialEq, Eq, Hash)]
struct SummaryKey {
    path: OsString,
    comparison: SummaryComparison,
    // A chunk's row index only identifies it within one revision of a file.
    chunk: Option<(usize, Revision)>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Scope {
    #[default]
    File,
    Chunk(usize),
}

#[derive(PartialEq, Eq, Hash)]
enum SummaryComparison {
    Commit(Comparison),
    Working(WorkingSide),
}

type Revision = u64;

#[derive(Default)]
pub(super) struct Summary {
    draft: Draft,
    scope: Scope,
    pub(super) shortcut_requested: bool,
    focus_send: bool,
    send_button: Option<egui::Id>,
    working_revision: Option<Revision>,
    saved: HashMap<SummaryKey, Saved>,
    sending: HashMap<SummaryKey, (Revision, Receiver<Result<String>>)>,
}

struct Saved {
    revision: Revision,
    text: String,
}

#[derive(Default)]
enum Draft {
    #[default]
    Idle,
    Preparing(Revision, Receiver<Result<String>>),
    Review(Revision, String),
    Error(anyhow::Error),
}

impl Summary {
    pub(super) fn clear_selection(&mut self) {
        self.working_revision = None;
        self.scope = Scope::File;
        self.shortcut_requested = false;
        self.clear_draft();
    }

    fn clear_draft(&mut self) {
        self.draft = Draft::Idle;
        self.focus_send = false;
        self.send_button = None;
    }

    pub(super) fn send_has_focus(&self, ctx: &egui::Context) -> bool {
        self.send_button
            .is_some_and(|id| ctx.memory(|m| m.has_focus(id)))
    }

    pub(super) fn awaiting_send_focus(&self) -> bool {
        self.focus_send
    }

    pub(super) fn cancel_auto_focus(&mut self) {
        self.focus_send = false;
    }

    fn collect(&mut self, key: &SummaryKey) {
        if let Some((revision, receiver)) = self.sending.get(key)
            && let Some(result) = poll(receiver)
        {
            match result {
                Ok(text) => {
                    let saved = Saved {
                        revision: *revision,
                        text,
                    };
                    if let Some((key, _)) = self.sending.remove_entry(key) {
                        self.saved.insert(key, saved);
                    }
                }
                Err(error) => {
                    self.sending.remove(key);
                    self.draft = Draft::Error(error);
                }
            }
        }
    }

    fn poll_draft(&mut self, revision: Revision) {
        match &self.draft {
            Draft::Preparing(source, _) | Draft::Review(source, _) if *source != revision => {
                self.clear_draft();
            }
            Draft::Preparing(_, receiver) => {
                if let Some(result) = poll(receiver) {
                    self.draft = match result {
                        Ok(patch) => Draft::Review(revision, patch),
                        Err(error) => {
                            self.focus_send = false;
                            Draft::Error(error)
                        }
                    };
                }
            }
            _ => {}
        }
    }
}

fn poll(receiver: &Receiver<Result<String>>) -> Option<Result<String>> {
    match receiver.try_recv() {
        Ok(result) => Some(result),
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => Some(Err(anyhow::anyhow!(
            "The summary task stopped unexpectedly."
        ))),
    }
}

impl RepoView {
    fn summary_target(&mut self) -> Option<(SummaryKey, Revision)> {
        let file = self.files.get(self.file?)?;
        let (comparison, revision) = if self.show_working_tree {
            let selection = self.working_selection()?;
            let bytes = self.working_bytes.as_ref()?;
            let revision = *self.summary.working_revision.get_or_insert_with(|| {
                let mut hasher = DefaultHasher::new();
                selection.file.code(selection.side).hash(&mut hasher);
                selection.file.old_path(selection.side).hash(&mut hasher);
                bytes.as_deref().ok().hash(&mut hasher);
                hasher.finish()
            });
            (SummaryComparison::Working(selection.side), revision)
        } else {
            // The commit and chosen parent identify an immutable comparison.
            (SummaryComparison::Commit(self.comparison()?.1), 0)
        };
        Some((
            SummaryKey {
                path: file.new_path.clone(),
                comparison,
                chunk: match self.summary.scope {
                    Scope::File => None,
                    Scope::Chunk(start) => Some((start, revision)),
                },
            },
            revision,
        ))
    }

    fn chunk_rows(&self) -> Option<&[Row]> {
        match &self.view {
            Some(View::Rows { rows, .. }) if !self.show_raw => Some(rows),
            _ => None,
        }
    }

    pub(super) fn summary_panel(&mut self, ui: &mut Ui) {
        self.summary_panel_with(ui, summary::summarize);
    }

    fn summary_panel_with(&mut self, ui: &mut Ui, summarize: fn(&str) -> Result<String>) {
        let shortcut = std::mem::take(&mut self.summary.shortcut_requested) && ui.is_enabled();
        let chunk = self.chunk_rows().and(self.active_change).map(Scope::Chunk);
        let scope = match self.keyboard {
            Some(Target::Diff) => chunk.unwrap_or_default(),
            Some(Target::Files | Target::File(_)) => Scope::File,
            _ if matches!(self.summary.scope, Scope::Chunk(_)) => chunk.unwrap_or_default(),
            _ => Scope::File,
        };
        if scope != self.summary.scope {
            self.summary.scope = scope;
            self.summary.clear_draft();
        }
        let shortcut = shortcut && (self.keyboard != Some(Target::Diff) || chunk.is_some());
        let Some((key, revision)) = self.summary_target() else {
            return;
        };
        self.summary.collect(&key);
        self.summary.poll_draft(revision);
        let saved = self.summary.saved.get(&key);
        let busy = self.summary.sending.contains_key(&key);
        match &self.summary.draft {
            Draft::Preparing(..) => activity(ui, "Preparing patch…"),
            Draft::Review(_, patch) => {
                let title = match scope {
                    Scope::File => "Review patch before sending",
                    Scope::Chunk(_) => "Review selected chunk before sending",
                };
                ui.strong(title);
                ui.label("Only the content shown below will be sent to Anthropic using your Claude subscription. It may include filenames and nearby unchanged code. Check it for secrets or sensitive code.");
                ScrollArea::vertical()
                    .id_salt("summary-patch-preview")
                    .max_height(140.0)
                    .show(ui, |ui| ui.monospace(patch));
                let (send, cancel) = ui
                    .horizontal_wrapped(|ui| (ui.button("Send to Claude"), ui.button("Cancel")))
                    .inner;
                self.summary.send_button = Some(send.id);
                let focus_send = ui.is_enabled() && (self.summary.focus_send || shortcut);
                if focus_send {
                    self.summary.focus_send = false;
                    send.request_focus();
                }
                // Opening or refocusing the review is not consent to send it.
                if !focus_send && send.clicked() {
                    let patch = patch.clone();
                    self.summary.sending.insert(
                        key,
                        (revision, background(ui.ctx(), move || summarize(&patch))),
                    );
                    self.summary.clear_draft();
                } else if cancel.clicked() {
                    self.summary.clear_draft();
                }
            }
            Draft::Idle | Draft::Error(_) => {
                let label = match (scope, saved.is_some()) {
                    (Scope::File, false) => "Summarize change…",
                    (Scope::File, true) => "Regenerate summary…",
                    (Scope::Chunk(_), false) => "Summarize selected chunk…",
                    (Scope::Chunk(_), true) => "Regenerate chunk summary…",
                };
                let prepare = if busy {
                    activity(ui, "Summarizing with Claude…");
                    false
                } else {
                    ui.button(label).clicked() || shortcut
                };
                if let Draft::Error(error) = &self.summary.draft {
                    ui.label(format!("{error:#}"));
                }
                if let Some(saved) = saved {
                    ui.strong(match scope {
                        Scope::File => "Claude summary",
                        Scope::Chunk(_) => "Claude summary · selected chunk",
                    });
                    if saved.revision != revision {
                        ui.label("File changed, this summary might now be out of date");
                    }
                    show_summary(ui, &saved.text);
                }
                if prepare {
                    self.prepare_summary(ui.ctx(), revision, scope);
                }
            }
        }
    }

    fn prepare_summary(&mut self, ctx: &egui::Context, revision: Revision, scope: Scope) {
        let receiver = match scope {
            Scope::File => {
                let Some(load) = self.patch_loader() else {
                    return;
                };
                background(ctx, move || {
                    let patch = load()?;
                    summary::validate_patch(&patch)?;
                    Ok(patch)
                })
            }
            Scope::Chunk(start) => {
                let Some(View::Rows { rows, .. }) = &self.view else {
                    return;
                };
                let file = &self.files[self.file.unwrap()];
                let old = self.working_selection().map_or_else(
                    || file.old_path.clone(),
                    |selection| selection.file.old_path(selection.side).to_owned(),
                );
                let (new, rows) = (file.new_path.clone(), rows.clone());
                background(ctx, move || chunk_patch(&old, &new, &rows, start))
            }
        };
        self.summary.draft = Draft::Preparing(revision, receiver);
        self.summary.focus_send = true;
    }
}

// A readable-diff chunk is a contiguous run of changed rows, not a Git hunk.
// Build an excerpt from exactly that run so nearby changes are never sent with it.
fn chunk_patch(old: &OsStr, new: &OsStr, rows: &[Row], start: usize) -> Result<String> {
    type Side = fn(&Row) -> Option<&Line>;
    let chunk = rows.get(start..).unwrap_or_default();
    let len = chunk.iter().take_while(|row| row.changed()).count();
    ensure!(
        len > 0,
        "No selected change to summarize. Nothing was sent."
    );
    let chunk = &chunk[..len];
    let range = |side: Side| {
        let count = chunk.iter().filter_map(side).count();
        let first = chunk.iter().find_map(side).map_or_else(
            || {
                rows[..start]
                    .iter()
                    .rev()
                    .find_map(side)
                    .map_or(0, |line| line.number)
            },
            |line| line.number,
        );
        format!("{first},{count}")
    };
    let before: Side = |row| row.old.as_ref();
    let after: Side = |row| row.new.as_ref();
    // Debug formatting quotes paths and escapes embedded newlines.
    let mut patch = format!(
        "diff --git {old:?} {new:?}\n--- {old:?}\n+++ {new:?}\n@@ -{} +{} @@\n",
        range(before),
        range(after)
    );
    for (prefix, side) in [('-', before), ('+', after)] {
        for line in chunk.iter().filter_map(side) {
            writeln!(patch, "{prefix}{}", line.text).unwrap();
        }
    }
    summary::validate_patch(&patch)?;
    Ok(patch)
}

fn activity(ui: &mut Ui, message: &str) {
    ui.horizontal(|ui| {
        ui.spinner();
        ui.label(message);
    });
}

fn show_summary(ui: &mut Ui, text: &str) {
    let width = ui.available_width().min(600.0);
    ui.scope(|ui| {
        ui.set_max_width(width);
        egui::Frame::new()
            .fill(Color32::from_gray(35))
            .corner_radius(6)
            .inner_margin(10)
            .show(ui, |ui| {
                ui.set_width((width - 20.0).max(0.0));
                ScrollArea::vertical()
                    .id_salt("summary-result")
                    .max_height(165.0)
                    .show(ui, |ui| {
                        for paragraph in paragraphs(text) {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(paragraph).size(16.0).color(Color32::WHITE),
                                )
                                .wrap()
                                .selectable(true),
                            );
                            ui.add_space(8.0);
                        }
                    });
            });
    });
}

fn paragraphs(text: &str) -> Vec<String> {
    let mut paragraphs = Vec::new();
    let mut paragraph = String::new();
    for line in text.lines().map(str::trim) {
        let item = ["- ", "* ", "• "]
            .iter()
            .find_map(|prefix| line.strip_prefix(prefix));
        if (item.is_some() || line.is_empty()) && !paragraph.is_empty() {
            paragraphs.push(std::mem::take(&mut paragraph));
        }
        let line = item.unwrap_or(line);
        if !line.is_empty() {
            if !paragraph.is_empty() {
                paragraph.push(' ');
            }
            paragraph.push_str(line);
        }
    }
    if !paragraph.is_empty() {
        paragraphs.push(paragraph);
    }
    paragraphs
}

fn background(
    ctx: &egui::Context,
    task: impl FnOnce() -> Result<String> + Send + 'static,
) -> Receiver<Result<String>> {
    let (tx, rx) = mpsc::channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(task());
        ctx.request_repaint();
    });
    rx
}

#[cfg(test)]
mod tests;
