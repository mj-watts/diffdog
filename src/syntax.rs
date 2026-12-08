use crate::structural::Line;
use std::{ffi::OsStr, ops::Range, path::Path, sync::LazyLock};
use syntect::{
    highlighting::{Color, HighlightState, Highlighter, RangedHighlightIterator, ThemeSet},
    parsing::{ParseState, ScopeStack, SyntaxSet},
};

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);
static THEMES: LazyLock<ThemeSet> = LazyLock::new(ThemeSet::load_defaults);

pub struct Span {
    pub bytes: Range<usize>,
    pub dark: [u8; 3],
    pub light: [u8; 3],
}

// Return spans indexed by source line (not by aligned row); a gap in the diff
// must not interrupt the lexer state of either revision.
pub fn highlight<'a>(path: &OsStr, lines: impl Iterator<Item = &'a Line>) -> Vec<Vec<Span>> {
    highlight_source(path, lines.map(|line| line.text.as_str()))
}

pub fn highlight_source<'a>(path: &OsStr, lines: impl Iterator<Item = &'a str>) -> Vec<Vec<Span>> {
    let mut lines = lines.peekable();
    let Some(first) = lines.peek() else {
        return Vec::new();
    };
    let path = Path::new(path);
    let grammar = path
        .file_name()
        .and_then(OsStr::to_str)
        .and_then(|name| SYNTAXES.find_syntax_by_extension(name))
        .or_else(|| {
            path.extension()
                .and_then(OsStr::to_str)
                .and_then(|ext| SYNTAXES.find_syntax_by_extension(ext))
        })
        .or_else(|| SYNTAXES.find_syntax_by_first_line(first));
    highlight_lines(grammar, lines)
}

pub fn highlight_fence(lang: &str, code: &str) -> Vec<Vec<Span>> {
    let grammar = SYNTAXES.find_syntax_by_token(lang);
    highlight_lines(grammar, code.lines())
}

fn highlight_lines<'a>(
    grammar: Option<&syntect::parsing::SyntaxReference>,
    lines: impl Iterator<Item = &'a str>,
) -> Vec<Vec<Span>> {
    let Some(grammar) = grammar else {
        return Vec::new();
    };
    let dark = Highlighter::new(&THEMES.themes["base16-ocean.dark"]);
    let light = Highlighter::new(&THEMES.themes["InspiredGitHub"]);
    let mut dark_state = HighlightState::new(&dark, ScopeStack::new());
    let mut light_state = HighlightState::new(&light, ScopeStack::new());
    let mut parser = ParseState::new(grammar);
    let mut source = String::new();
    let mut colors = Vec::new();
    for line in lines {
        // Avoid applying regex grammars to very long, often generated lines.
        // Without lexer state for such a line, subsequent lines stay neutral.
        if line.len() > 16_384 {
            break;
        }
        source.clear();
        source.push_str(line);
        source.push('\n');
        let Ok(tokens) = parser.parse_line(&source, &SYNTAXES) else {
            break;
        };
        let dark_ranges = RangedHighlightIterator::new(&mut dark_state, &tokens, &source, &dark);
        let light_ranges = RangedHighlightIterator::new(&mut light_state, &tokens, &source, &light);
        let mut spans = Vec::new();
        for ((dark, _, bytes), (light, _, other)) in dark_ranges.zip(light_ranges) {
            debug_assert_eq!(bytes, other);
            let end = bytes.end.min(line.len());
            if bytes.start < end {
                spans.push(Span {
                    bytes: bytes.start..end,
                    dark: rgb(dark.foreground),
                    light: rgb(light.foreground),
                });
            }
        }
        colors.push(spans);
    }
    colors
}

fn rgb(color: Color) -> [u8; 3] {
    [color.r, color.g, color.b]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typescript_coloring_preserves_multiline_context() {
        let lines = [
            "/* comment",
            "still comment */",
            "const price: number = 12; // café",
        ]
        .map(|text| Line {
            number: 1,
            text: text.into(),
            changes: Vec::new(),
        });
        let colors = highlight(OsStr::new("example.ts"), lines.iter());
        assert_eq!(colors.len(), 3);
        assert_eq!(colors[0][0].dark, colors[1][0].dark);
        assert!(
            colors[2]
                .windows(2)
                .any(|pair| pair[0].dark != pair[1].dark && pair[0].light != pair[1].light)
        );
        assert!(
            colors[2]
                .iter()
                .all(|span| lines[2].text.get(span.bytes.clone()).is_some())
        );
    }
}
