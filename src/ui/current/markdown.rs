use super::source::source_job;
use crate::syntax::{self, Span};
use eframe::egui::{self, FontId, ScrollArea, TextStyle, Ui};
use egui_commonmark::{CommonMarkCache, CommonMarkScrollOptions, CommonMarkViewer};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::collections::{BTreeMap, HashMap};

type FenceRenderer = dyn Fn(&mut Ui, String) + Send + Sync;

#[derive(Default)]
pub(in crate::ui) struct Markdown {
    fences: BTreeMap<String, Box<FenceRenderer>>,
}

impl Markdown {
    pub(super) fn parse(text: &str) -> Self {
        let mut fences = BTreeMap::<_, HashMap<_, Vec<Vec<Span>>>>::new();
        let mut fence = None;
        // Match the native viewer's parser options so it passes the same fence text back.
        let options = Options::ENABLE_TABLES
            | Options::ENABLE_TASKLISTS
            | Options::ENABLE_STRIKETHROUGH
            | Options::ENABLE_FOOTNOTES
            | Options::ENABLE_DEFINITION_LIST
            | Options::ENABLE_HEADING_ATTRIBUTES;
        for event in Parser::new_ext(text, options) {
            match event {
                Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => {
                    fence = Some((info.into_string(), String::new()));
                }
                Event::Text(text) => {
                    if let Some((_, code)) = &mut fence {
                        code.push_str(&text);
                    }
                }
                Event::End(TagEnd::CodeBlock) => {
                    if let Some((info, code)) = fence.take() {
                        let code = code.strip_suffix('\n').unwrap_or(&code);
                        let colors = fences.entry(info.clone()).or_default();
                        if !colors.contains_key(code) {
                            colors.insert(
                                code.to_owned(),
                                syntax::highlight_fence(language(&info), code),
                            );
                        }
                    }
                }
                _ => {}
            }
        }
        Self {
            fences: fences
                .into_iter()
                .map(|(info, blocks)| {
                    let language = language(&info).to_owned();
                    let render = move |ui: &mut Ui, code: String| {
                        let text = code.strip_suffix('\n').unwrap_or(&code);
                        let colors = blocks.get(text).map_or(&[][..], Vec::as_slice);
                        code_block(ui, &language, text, colors);
                    };
                    (info, Box::new(render) as Box<FenceRenderer>)
                })
                .collect(),
        }
    }

    pub(super) fn show(&self, ui: &mut Ui, id: egui::Id, cache: &mut CommonMarkCache, text: &str) {
        let mut viewer = CommonMarkViewer::new().enable_scroll_to_heading(true);
        for (info, render) in &self.fences {
            viewer = viewer.render_codeblock_fn(info, Some(render.as_ref()));
        }
        ui.scope(|ui| {
            ui.set_max_width(ui.available_width().min(900.0));
            let style = ui.style_mut();
            style
                .text_styles
                .insert(TextStyle::Body, FontId::proportional(17.0));
            style
                .text_styles
                .insert(TextStyle::Heading, FontId::proportional(26.0));
            style
                .text_styles
                .insert(TextStyle::Monospace, FontId::monospace(14.0));
            style.spacing.item_spacing.y = 7.0;
            let options =
                CommonMarkScrollOptions::default().content_margin(egui::Margin::symmetric(24, 16));
            // No file or HTTP loaders are compiled in. Also keep URLs from being handed to the OS.
            let commands_before = ui.output(|out| out.commands.len());
            viewer.show_scrollable(id, ui, cache, &options, text);
            ui.output_mut(|out| {
                let commands = out.commands.split_off(commands_before);
                out.commands.extend(
                    commands
                        .into_iter()
                        .filter(|command| !matches!(command, egui::OutputCommand::OpenUrl(_))),
                );
            });
        });
    }
}

fn language(info: &str) -> &str {
    info.split_ascii_whitespace().next().unwrap_or("")
}

fn code_block(ui: &mut Ui, language: &str, text: &str, syntax: &[Vec<Span>]) {
    egui::Frame::new()
        .fill(ui.visuals().faint_bg_color)
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .corner_radius(6.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("Copy")
                    .on_hover_text("Copy code block")
                    .clicked()
                {
                    ui.ctx().copy_text(text.to_owned());
                }
                if !language.is_empty() {
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.weak(language)
                    });
                }
            });
            ScrollArea::horizontal()
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let job = source_job(ui, text, syntax, Some(21.0));
                    ui.add(egui::Label::new(job).extend().selectable(true));
                });
        });
}
