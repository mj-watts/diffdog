mod markdown;
mod source;

use super::{
    RepoView,
    jobs::{LOADING_HISTORY, Loaded, REFRESHING},
    shell::focus_ring,
};
use crate::{
    git::{Commit, File, PAGE_SIZE, Repo, short},
    image_preview::{self, Side},
    navigation::Target,
    syntax::{self, Span},
};
use anyhow::{Context, Result, ensure};
use eframe::egui::{self, RichText, ScrollArea, Ui};
use egui_commonmark::CommonMarkCache;
use markdown::Markdown;
use source::source_job;
use std::{
    ffi::{OsStr, OsString},
    path::Path,
};

#[derive(Default)]
pub(super) struct Current {
    pub(super) active: bool,
    pub(super) path: Option<OsString>,
    pub(super) preview: Option<Result<Preview>>,
    pub(super) history: Option<Result<Vec<Commit>>>,
    pub(super) history_limit: usize,
    tab: Tab,
    markdown: CommonMarkCache,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Preview,
    Source,
    History,
}

pub(super) enum Preview {
    Text {
        text: String,
        syntax: Vec<Vec<Span>>,
        markdown: Option<Markdown>,
    },
    Image(Side),
}

impl Current {
    pub(super) fn reset_preview(&mut self) {
        self.preview = None;
        self.history = None;
        self.history_limit = 0;
        self.tab = Tab::Preview;
        self.markdown = Default::default();
    }
}

impl RepoView {
    pub(super) fn select_current_files(&mut self, ctx: &egui::Context) {
        if !self.has_working_tree || self.current.active || self.pending == Some(LOADING_HISTORY) {
            return;
        }
        self.current.active = true;
        self.show_working_tree = false;
        self.reload_current_files(ctx);
    }

    pub(super) fn reload_current_files(&mut self, ctx: &egui::Context) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        if matches!(self.keyboard, Some(Target::File(_))) {
            self.keyboard = Some(Target::Files);
        }
        self.set_files(Vec::new());
        self.clear_diff();
        self.work(ctx, "Loading current files…", move || {
            Ok(Loaded::CurrentFiles(repo.current_files()?))
        });
    }

    pub(super) fn load_current_files(&mut self, ctx: &egui::Context, files: Vec<File>) {
        self.set_files(files);
        if let Some(path) = &self.current.path
            && let Some(index) = self.files.iter().position(|file| file.new_path == *path)
        {
            self.expand_file_parents(index);
            self.open_current_file(ctx, index);
            self.reveal_selected_file = true;
            if self.keyboard == Some(Target::Files) {
                self.keyboard = Some(Target::File(index));
                self.reveal_focus = true;
            }
        } else {
            self.current.path = None;
        }
    }

    pub(super) fn open_current_file(&mut self, ctx: &egui::Context, index: usize) {
        let (Some(repo), Some(file)) = (self.repo.clone(), self.files.get(index)) else {
            return;
        };
        let path = file.new_path.clone();
        self.clear_diff();
        self.file = Some(index);
        self.current.path = Some(path.clone());
        self.work(ctx, "Opening file…", move || {
            Ok(Loaded::CurrentFile(read_preview(&repo, &path)))
        });
    }

    fn request_file_history(&mut self, ctx: &egui::Context, limit: usize) {
        let (Some(repo), Some(path)) = (self.repo.clone(), self.current.path.clone()) else {
            return;
        };
        self.current.history_limit = limit;
        self.work(ctx, "Loading file history…", move || {
            Ok(Loaded::FileHistory(repo.file_history(&path, limit + 1)))
        });
    }

    pub(super) fn current_panel(&mut self, ui: &mut Ui) {
        let Some(file) = self.file.and_then(|index| self.files.get(index)) else {
            ui.label("Search for a file or select one to preview.");
            return;
        };
        let path = file.new_path.clone();
        let title = path.to_string_lossy();
        let response = ui.add(egui::Label::new(RichText::new(title.as_ref()).heading()).truncate());
        if self.keyboard == Some(Target::Diff) {
            focus_ring(ui, &response);
        }
        response.on_hover_text(title);
        let markdown = matches!(
            self.current.preview,
            Some(Ok(Preview::Text {
                markdown: Some(_),
                ..
            }))
        );
        let mut tab = self.current.tab;
        ui.add_enabled_ui(self.pending != Some(REFRESHING), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(
                    &mut tab,
                    Tab::Preview,
                    if markdown { "Rendered" } else { "File" },
                );
                if markdown {
                    ui.selectable_value(&mut tab, Tab::Source, "Source");
                }
                ui.selectable_value(&mut tab, Tab::History, "File history");
            });
        });
        self.current.tab = tab;
        ui.separator();
        if tab == Tab::History {
            if self.current.history.is_none() && self.pending.is_none() {
                self.request_file_history(ui.ctx(), PAGE_SIZE);
            }
            if history_panel(ui, &path, &self.current, self.pending.is_some()) {
                self.request_file_history(ui.ctx(), self.current.history_limit + PAGE_SIZE);
            }
            return;
        }
        match &self.current.preview {
            None => {
                ui.spinner();
            }
            Some(Err(err)) => {
                ui.label(format!("{err:#}"));
            }
            Some(Ok(Preview::Text {
                text,
                markdown: Some(markdown),
                ..
            })) if tab == Tab::Preview => {
                let id = ui.make_persistent_id(("current-markdown", path));
                markdown.show(ui, id, &mut self.current.markdown, text);
            }
            Some(Ok(Preview::Text { text, syntax, .. })) => {
                if text.is_empty() {
                    ui.weak("Empty file");
                } else {
                    ScrollArea::both()
                        .id_salt(("current-source", path))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(source_job(ui, text, syntax, None))
                                    .extend()
                                    .selectable(true),
                            );
                        });
                }
            }
            Some(Ok(Preview::Image(Side::Image { pixels, texture }))) => {
                let texture = texture.get_or_init(|| {
                    ui.ctx().load_texture(
                        "current-file-image",
                        (**pixels).clone(),
                        egui::TextureOptions::LINEAR,
                    )
                });
                ui.add(egui::Image::new(texture).shrink_to_fit());
            }
            Some(Ok(Preview::Image(_))) => {
                ui.label("Image preview unavailable");
            }
        }
    }
}

fn read_preview(repo: &Repo, path: &OsStr) -> Result<Preview> {
    let bytes = repo.current_file_bytes(path)?;
    if let Some(image_preview::Preview([_, image])) =
        image_preview::preview([(path, None), (path, Some(&bytes))])?
    {
        return Ok(Preview::Image(image));
    }
    ensure!(!bytes.contains(&0), "Binary file · No preview available");
    let text = String::from_utf8(bytes).context("File is not UTF-8 text")?;
    let markdown = Path::new(path)
        .extension()
        .and_then(OsStr::to_str)
        .is_some_and(|ext| {
            ["md", "markdown"]
                .iter()
                .any(|kind| ext.eq_ignore_ascii_case(kind))
        });
    let markdown = markdown.then(|| Markdown::parse(&text));
    let syntax = syntax::highlight_source(path, text.lines());
    Ok(Preview::Text {
        text,
        syntax,
        markdown,
    })
}

fn history_panel(ui: &mut Ui, path: &OsStr, current: &Current, busy: bool) -> bool {
    ui.weak("Commits affecting this file on the current checkout (follows renames where Git detects them).");
    match &current.history {
        None if busy => {
            ui.spinner();
            false
        }
        None => false,
        Some(Err(err)) => {
            ui.label(format!("{err:#}"));
            false
        }
        Some(Ok(commits)) if commits.is_empty() => {
            ui.label("No committed changes to this file.");
            false
        }
        Some(Ok(commits)) => {
            ScrollArea::vertical()
                .id_salt(("current-file-history", path))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for commit in commits.iter().take(current.history_limit) {
                        egui::CollapsingHeader::new(&commit.subject)
                            .id_salt(&commit.id)
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(RichText::new(&commit.id).monospace())
                                        .selectable(true)
                                        .wrap(),
                                );
                                ui.weak(format!("{} · {}", commit.author, commit.date));
                                if !commit.body.trim().is_empty() {
                                    ui.add(
                                        egui::Label::new(commit.body.trim())
                                            .selectable(true)
                                            .wrap(),
                                    );
                                }
                            })
                            .header_response
                            .on_hover_text(format!(
                                "{} · {} · {}",
                                short(&commit.id),
                                commit.author,
                                commit.date
                            ));
                    }
                    commits.len() > current.history_limit
                        && ui
                            .add_enabled(!busy, egui::Button::new("Load older file history"))
                            .clicked()
                })
                .inner
        }
    }
}

#[cfg(test)]
mod tests;
