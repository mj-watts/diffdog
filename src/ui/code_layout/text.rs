use crate::structural::Line;
use eframe::egui::{self, Color32, FontId, TextFormat, text::LayoutJob};

pub(super) fn syntax_job(
    line: &Line,
    width: f32,
    normal: Color32,
    syntax: &[crate::syntax::Span],
    dark: bool,
    inline_tint: Color32,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    let mut boundaries = vec![0, line.text.len()];
    boundaries.extend(
        syntax
            .iter()
            .flat_map(|span| [span.bytes.start, span.bytes.end]),
    );
    boundaries.extend(line.changes.iter().flat_map(|&(start, end)| [start, end]));
    boundaries.sort_unstable();
    boundaries.dedup();
    let (mut token, mut change) = (0, 0);
    for bounds in boundaries.windows(2) {
        let start = bounds[0];
        while syntax
            .get(token)
            .is_some_and(|span| span.bytes.end <= start)
        {
            token += 1;
        }
        while line.changes.get(change).is_some_and(|span| span.1 <= start) {
            change += 1;
        }
        let color = syntax
            .get(token)
            .filter(|span| span.bytes.start <= start)
            .map_or(normal, |span| {
                let [r, g, b] = if dark { span.dark } else { span.light };
                let color = Color32::from_rgb(r, g, b);
                if dark && egui::Rgba::from(color).intensity() < 0.19 {
                    color.lerp_to_gamma(Color32::WHITE, 0.26)
                } else {
                    color
                }
            });
        let changed_span = line.changes.get(change).is_some_and(|span| span.0 <= start);
        let background = if changed_span {
            inline_tint
        } else {
            Color32::TRANSPARENT
        };
        job.append(
            &display_code(&line.text[start..bounds[1]]),
            0.0,
            TextFormat {
                font_id: FontId::monospace(13.0),
                color,
                background,
                ..Default::default()
            },
        );
    }
    job
}

pub(super) fn code_job(line: &Line, width: f32, normal: Color32, changed: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    let mut append = |text: &str, color| {
        if !text.is_empty() {
            job.append(
                &display_code(text),
                0.0,
                TextFormat {
                    font_id: FontId::monospace(13.0),
                    color,
                    ..Default::default()
                },
            );
        }
    };
    let mut previous = 0;
    for &(start, end) in &line.changes {
        append(&line.text[previous..start], normal);
        append(&line.text[start..end], changed);
        previous = end;
    }
    append(&line.text[previous..], normal);
    job
}

fn escaped(ch: char) -> bool {
    ch.is_control()
        || matches!(ch, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}')
}

pub(super) fn source_byte(text: &str, character: usize) -> usize {
    let mut displayed = 0;
    for (byte, ch) in text.char_indices() {
        let width = if ch == '\t' {
            4
        } else if escaped(ch) {
            ch.escape_unicode().count()
        } else {
            1
        };
        if character < displayed + width {
            return if character - displayed > width / 2 {
                byte + ch.len_utf8()
            } else {
                byte
            };
        }
        displayed += width;
    }
    text.len()
}

fn display_code(text: &str) -> String {
    let mut display = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch == '\t' {
            display.push_str("    ");
        } else if escaped(ch) {
            display.extend(ch.escape_unicode());
        } else {
            display.push(ch);
        }
    }
    display
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::code_layout::diff_color;

    #[test]
    fn only_changed_spans_get_diff_foreground_colors() {
        let line = Line {
            number: 1,
            text: "const café = 3;".into(),
            changes: vec![(8, 11)],
        };
        for (before, dark) in [(true, true), (false, true), (true, false), (false, false)] {
            let changed = diff_color(before, dark);
            let job = code_job(&line, 400.0, Color32::GRAY, changed);
            let sections: Vec<_> = job
                .sections
                .iter()
                .map(|section| {
                    (
                        &job.text[section.byte_range.start.0..section.byte_range.end.0],
                        section.format.color,
                    )
                })
                .collect();
            assert_eq!(
                sections,
                [
                    ("const ca", Color32::GRAY),
                    ("fé", changed),
                    (" = 3;", Color32::GRAY)
                ]
            );
            assert!(
                job.sections
                    .iter()
                    .all(|section| section.format.background == Color32::TRANSPARENT
                        && section.format.underline == egui::Stroke::NONE)
            );
        }
    }

    #[test]
    fn ordinary_syntax_mode_tints_only_changes_without_overriding_syntax_colors() {
        let line = Line {
            number: 1,
            text: "café".into(),
            changes: vec![(2, 5)],
        };
        let token = crate::syntax::Span {
            bytes: 0..5,
            dark: [220, 190, 230],
            light: [90, 38, 110],
        };
        for before in [true, false] {
            let inline_tint = diff_color(before, true).gamma_multiply(0.02);
            let job = syntax_job(
                &line,
                400.0,
                Color32::GRAY,
                std::slice::from_ref(&token),
                true,
                inline_tint,
            );
            assert_eq!(job.sections.len(), 2);
            let (unchanged, changed) = (&job.sections[0].format, &job.sections[1].format);
            assert_eq!(unchanged.color, changed.color);
            assert_ne!(changed.color, Color32::GRAY);
            assert_eq!(unchanged.background, Color32::TRANSPARENT);
            assert_eq!(changed.background, inline_tint);
        }
    }
}
