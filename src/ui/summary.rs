use super::RepoView;
use crate::{
    git::{Comparison, WorkingSide},
    summary,
};
use anyhow::Result;
use eframe::egui::{self, Color32, RichText, ScrollArea, Ui};
use std::{
    collections::{HashMap, hash_map::DefaultHasher},
    ffi::OsString,
    hash::{Hash, Hasher},
    sync::mpsc::{self, Receiver, TryRecvError},
};

#[derive(PartialEq, Eq, Hash)]
struct SummaryKey {
    path: OsString,
    comparison: SummaryComparison,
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
        self.clear_draft();
    }

    fn clear_draft(&mut self) {
        self.draft = Draft::Idle;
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
                        Err(error) => Draft::Error(error),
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
            },
            revision,
        ))
    }

    pub(super) fn summary_panel(&mut self, ui: &mut Ui) {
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
                ui.strong("Review patch before sending");
                ui.label("This patch, including filenames and nearby unchanged lines, will be sent to Anthropic using your Claude subscription. Check it for secrets or sensitive code.");
                ScrollArea::vertical()
                    .id_salt("summary-patch-preview")
                    .max_height(140.0)
                    .show(ui, |ui| ui.monospace(patch));
                let (send, cancel) = ui
                    .horizontal_wrapped(|ui| {
                        (
                            ui.button("Send to Claude").clicked(),
                            ui.button("Cancel").clicked(),
                        )
                    })
                    .inner;
                if send {
                    let patch = patch.clone();
                    self.summary.sending.insert(
                        key,
                        (
                            revision,
                            background(ui.ctx(), move || summary::summarize(&patch)),
                        ),
                    );
                    self.summary.clear_draft();
                } else if cancel {
                    self.summary.clear_draft();
                }
            }
            Draft::Idle | Draft::Error(_) => {
                let label = if saved.is_some() {
                    "Regenerate summary…"
                } else {
                    "Summarize change…"
                };
                if busy {
                    activity(ui, "Summarizing with Claude…");
                } else if ui.button(label).clicked()
                    && let Some(load) = self.patch_loader()
                {
                    self.summary.draft = Draft::Preparing(
                        revision,
                        background(ui.ctx(), move || {
                            let patch = load()?;
                            summary::validate_patch(&patch)?;
                            Ok(patch)
                        }),
                    );
                }
                if let Draft::Error(error) = &self.summary.draft {
                    ui.label(format!("{error:#}"));
                }
                if let Some(saved) = saved {
                    ui.strong("Claude summary");
                    if saved.revision != revision {
                        ui.label("File changed, this summary might now be out of date");
                    }
                    show_summary(ui, &saved.text);
                }
            }
        }
    }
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
