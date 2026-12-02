use super::{
    RepoView,
    code_layout::CodeLayout,
    working_tree::{WorkingSelection, working_side_label},
};
use crate::{
    git::short,
    structural::{self, FullFile},
};
use anyhow::Result;
use eframe::egui::{self, RichText, ScrollArea};
use std::sync::mpsc;

impl RepoView {
    pub(super) fn open_full_file(&mut self, ctx: &egui::Context, index: usize) {
        let file = self.files[index].clone();
        let title = file.label();
        let engine = self.engine.clone();
        let (sender, receiver) = mpsc::channel();
        let id = egui::ViewportId::from_hash_of(("full-file-window", self.id));
        let repaint = ctx.clone();
        let caption;
        if self.show_working_tree {
            let (Some(repo), Some(file)) = (self.repo.clone(), self.working_file(index).cloned())
            else {
                return;
            };
            let side = if self.file == Some(index) {
                self.working_side
            } else {
                file.default_side()
            };
            let cached = (self.file == Some(index))
                .then(|| self.working_bytes.clone())
                .flatten();
            caption = working_side_label(&file, side).to_owned();
            std::thread::spawn(move || {
                let result = cached
                    .unwrap_or_else(|| {
                        WorkingSelection {
                            file: file.clone(),
                            side,
                        }
                        .read(&repo)
                    })
                    .map_err(anyhow::Error::msg)
                    .and_then(|bytes| {
                        structural::full_bytes(
                            engine,
                            file.old_path(side),
                            &file.path,
                            bytes.before.as_deref(),
                            bytes.after.as_deref(),
                        )
                    });
                let _ = sender.send(result);
                repaint.request_repaint_of(egui::ViewportId::ROOT);
            });
        } else {
            let Some((repo, comparison)) = self.comparison() else {
                return;
            };
            let revision = comparison
                .parent
                .as_ref()
                .map_or("empty tree", |id| short(id));
            caption = format!("{} vs {}", short(&comparison.commit), revision);
            std::thread::spawn(move || {
                let _ = sender.send(structural::full_file(engine, &repo, &file));
                repaint.request_repaint_of(egui::ViewportId::ROOT);
            });
        }
        self.full_window = Some(FullWindow {
            id,
            title,
            caption,
            receiver: Some(receiver),
            result: None,
            layout: None,
            reset_scroll: true,
        });
        ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Focus);
    }
}

pub(super) struct FullWindow {
    id: egui::ViewportId,
    title: String,
    caption: String,
    receiver: Option<mpsc::Receiver<Result<FullFile>>>,
    result: Option<Result<FullFile>>,
    layout: Option<CodeLayout>,
    reset_scroll: bool,
}

impl FullWindow {
    pub(super) fn show(&mut self, ctx: &egui::Context) -> bool {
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
            self.id,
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
                            if self
                                .layout
                                .as_ref()
                                .is_none_or(|layout| layout.needs_rebuild(width, dark))
                            {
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
