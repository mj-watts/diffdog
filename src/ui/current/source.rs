use crate::syntax::Span;
use eframe::egui::{self, Color32, TextFormat, Ui, text::LayoutJob};

/// Keep the text selectable as one document, with the original whitespace and
/// line endings. Unknown grammars or lines that exceeded the lexer limit are neutral.
pub(super) fn source_job(
    ui: &Ui,
    text: &str,
    syntax: &[Vec<Span>],
    line_height: Option<f32>,
) -> LayoutJob {
    let neutral = TextFormat {
        font_id: egui::TextStyle::Monospace.resolve(ui.style()),
        color: ui.visuals().text_color(),
        line_height,
        ..Default::default()
    };
    let dark = ui.visuals().dark_mode;
    let mut job = LayoutJob::default();
    for (index, raw) in text.split_inclusive('\n').enumerate() {
        let mut start = 0;
        if let Some(spans) = syntax.get(index) {
            for span in spans {
                let [r, g, b] = if dark { span.dark } else { span.light };
                if start < span.bytes.start {
                    job.append(&raw[start..span.bytes.start], 0.0, neutral.clone());
                }
                job.append(
                    &raw[span.bytes.clone()],
                    0.0,
                    TextFormat {
                        color: Color32::from_rgb(r, g, b),
                        ..neutral.clone()
                    },
                );
                start = span.bytes.end;
            }
        }
        if start < raw.len() {
            job.append(&raw[start..], 0.0, neutral.clone());
        }
    }
    job
}
