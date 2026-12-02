use crate::{
    git::{Comparison, File, Repo},
    process::run,
};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use std::{collections::BTreeMap, ffi::OsStr, fs, path::PathBuf, process::Command};

pub const VERSION: &str = "0.72.0";
const MAX_JSON: usize = 12 * 1024 * 1024;

#[derive(Clone)]
pub struct Engine {
    executable: PathBuf,
}

impl Engine {
    pub fn discover() -> Result<Self> {
        let executable = if let Some(path) = std::env::var_os("DIFFDOG_DIFFT") {
            PathBuf::from(path)
                .canonicalize()
                .context("Invalid DIFFDOG_DIFFT path")?
        } else {
            let app = std::env::current_exe()?;
            app.parent()
                .context("Could not locate Diffdog")?
                .join("../Resources/difft")
        };
        let version = run(Command::new(&executable).arg("--version"), 8192).context(
            "Use a packaged Diffdog.app, or point DIFFDOG_DIFFT at the pinned difft binary",
        )?;
        ensure!(
            String::from_utf8_lossy(&version).lines().next()
                == Some(&format!("Difftastic {VERSION}")),
            "Diffdog requires Difftastic {VERSION} for its JSON format"
        );
        Ok(Self { executable })
    }

    fn compare(&self, path: &OsStr, old: &[u8], new: &[u8]) -> Result<Report> {
        let temp = tempfile::tempdir()?;
        let old_file = temp.path().join("before");
        let new_file = temp.path().join("after");
        fs::write(&old_file, old)?;
        fs::write(&new_file, new)?;
        let mut command = Command::new(&self.executable);
        for (name, _) in std::env::vars_os() {
            if name.as_encoded_bytes().starts_with(b"DFT_")
                || name.as_encoded_bytes().starts_with(b"GIT_")
            {
                command.env_remove(name);
            }
        }
        // External diff argument layout lets Difftastic detect the language
        // from the original Git path, without using that path on disk.
        let json = run(
            command
                .env("DFT_UNSTABLE", "yes")
                .args([
                    "--display=json",
                    "--parse-error-limit=0",
                    "--tab-width=1",
                    "--",
                ])
                .arg(path)
                .arg(old_file)
                .args(["1111111", "100644"])
                .arg(new_file)
                .args(["2222222", "100644"]),
            MAX_JSON,
        )?;
        serde_json::from_slice(&json).context("Unexpected Difftastic JSON")
    }
}

pub enum View {
    Rows {
        label: String,
        rows: Vec<Row>,
    },
    Notice(String),
    Raw {
        reason: String,
        patch: Result<String>,
    },
}

#[derive(Default)]
pub struct Row {
    pub old: Option<Line>,
    pub new: Option<Line>,
}

impl Row {
    pub fn changed(&self) -> bool {
        self.old
            .iter()
            .chain(self.new.iter())
            .any(|line| !line.changes.is_empty())
    }
}

pub struct Line {
    pub number: usize,
    pub text: String,
    pub changes: Vec<(usize, usize)>,
}

#[derive(Deserialize)]
struct Report {
    language: String,
    status: Status,
    #[serde(default)]
    aligned_lines: Vec<Pair>,
    #[serde(default)]
    chunks: Vec<Vec<ChangedRow>>,
}

type Pair = (Option<usize>, Option<usize>);

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Status {
    Changed,
    Unchanged,
    Created,
    Deleted,
}

#[derive(Deserialize)]
struct ChangedRow {
    lhs: Option<Side>,
    rhs: Option<Side>,
}

#[derive(Deserialize)]
struct Side {
    line_number: usize,
    changes: Vec<Span>,
}

#[derive(Deserialize)]
struct Span {
    start: usize,
    end: usize,
    content: String,
}

pub fn view(
    engine: Result<Engine, String>,
    repo: &Repo,
    comparison: &Comparison,
    file: &File,
) -> View {
    match build_view(engine, repo, file) {
        Ok(view) => view,
        Err(error) => View::Raw {
            reason: format!("{error:#}"),
            patch: repo.patch(comparison, file),
        },
    }
}

pub fn working_view(
    engine: Result<Engine, String>,
    repo: &Repo,
    file: &crate::git::WorkingFile,
    side: crate::git::WorkingSide,
    content: Result<&crate::git::WorkingContent, &str>,
) -> View {
    let rendered = content
        .map_err(|error| anyhow::anyhow!("{error}"))
        .and_then(|content| {
            let path = if content.after.is_some() {
                &file.path
            } else {
                file.old_path(side)
            };
            view_bytes(
                engine,
                path,
                content.before.as_deref().unwrap_or_default(),
                content.after.as_deref().unwrap_or_default(),
            )
        });
    match rendered {
        Ok(view) => view,
        Err(error) => View::Raw {
            reason: format!("{error:#}"),
            patch: repo.working_patch(file, side, content),
        },
    }
}

pub struct FullFile {
    pub label: String,
    pub rows: Vec<Row>,
    pub syntax: [Vec<Vec<crate::syntax::Span>>; 2],
}

pub fn full_file(engine: Result<Engine, String>, repo: &Repo, file: &File) -> Result<FullFile> {
    let old = repo
        .blob(file.old.as_ref())
        .context("Could not load the before revision")?;
    let new = repo
        .blob(file.new.as_ref())
        .context("Could not load the after revision")?;
    full_bytes(
        engine,
        &file.old_path,
        &file.new_path,
        file.old.as_ref().map(|_| old.as_slice()),
        file.new.as_ref().map(|_| new.as_slice()),
    )
}

pub fn full_bytes(
    engine: Result<Engine, String>,
    old_path: &OsStr,
    new_path: &OsStr,
    before: Option<&[u8]>,
    after: Option<&[u8]>,
) -> Result<FullFile> {
    let old = before.unwrap_or_default();
    let new = after.unwrap_or_default();
    ensure!(
        !old.contains(&0) && !new.contains(&0),
        "Binary files cannot be shown in the source viewer"
    );
    let old_text = std::str::from_utf8(old).context("Before revision is not UTF-8 text")?;
    let new_text = std::str::from_utf8(new).context("After revision is not UTF-8 text")?;
    let path = if after.is_some() { new_path } else { old_path };
    let (label, rows) = if before.is_none() || after.is_none() {
        let before = after.is_none();
        let text = if before { old_text } else { new_text };
        let label = if before { "Deleted file" } else { "Added file" };
        (
            label.into(),
            one_side(&text.lines().collect::<Vec<_>>(), before),
        )
    } else if old == new {
        (
            "No file content changes".into(),
            unaligned_rows(old_text, new_text),
        )
    } else {
        let compared = match engine {
            Ok(engine) => {
                let report = engine.compare(path, old, new);
                if report.as_ref().is_ok_and(|r| r.language == "Binary") {
                    bail!("Binary files cannot be shown in the source viewer");
                }
                report.and_then(|report| render_report(report, old, new))
            }
            Err(error) => Err(anyhow::Error::msg(error)),
        };
        match compared {
            Ok(View::Rows { label, rows }) => (label, rows),
            Ok(View::Notice(label)) => (
                format!(
                    "{} · shown by line number",
                    label.split(". Use the Git patch").next().unwrap_or(&label)
                ),
                unaligned_rows(old_text, new_text),
            ),
            Ok(View::Raw { .. }) => unreachable!("render_report does not create raw patches"),
            Err(_) => (
                "Diff alignment unavailable · shown by line number without change highlights"
                    .into(),
                unaligned_rows(old_text, new_text),
            ),
        }
    };
    let syntax = [
        crate::syntax::highlight(old_path, rows.iter().filter_map(|row| row.old.as_ref())),
        crate::syntax::highlight(new_path, rows.iter().filter_map(|row| row.new.as_ref())),
    ];
    Ok(FullFile {
        label,
        rows,
        syntax,
    })
}

fn unaligned_rows(old: &str, new: &str) -> Vec<Row> {
    let mut old = old.lines();
    let mut new = new.lines();
    let mut rows = Vec::new();
    loop {
        let line = |text: &str| Line {
            number: rows.len() + 1,
            text: text.into(),
            changes: Vec::new(),
        };
        let row = Row {
            old: old.next().map(line),
            new: new.next().map(line),
        };
        if row.old.is_none() && row.new.is_none() {
            break;
        }
        rows.push(row);
    }
    rows
}

fn build_view(engine: Result<Engine, String>, repo: &Repo, file: &File) -> Result<View> {
    ensure!(
        file.old
            .iter()
            .chain(file.new.iter())
            .all(|entry| entry.is_regular()),
        "This change involves a symlink, submodule, or another non-regular Git entry"
    );
    if let (Some(old), Some(new)) = (&file.old, &file.new)
        && old.oid == new.oid
    {
        return Ok(View::Notice(
            "No file content changes. Use the Git patch for path and file mode changes.".into(),
        ));
    }
    let old = repo
        .blob(file.old.as_ref())
        .context("Before image unavailable for side-by-side diff")?;
    let new = repo
        .blob(file.new.as_ref())
        .context("After image unavailable for side-by-side diff")?;
    let display_path = if file.new.is_some() {
        &file.new_path
    } else {
        &file.old_path
    };
    view_bytes(engine, display_path, &old, &new)
}

fn view_bytes(
    engine: Result<Engine, String>,
    path: &OsStr,
    old: &[u8],
    new: &[u8],
) -> Result<View> {
    if old == new {
        return Ok(View::Notice(
            "No file content changes. Use the Git patch for file details.".into(),
        ));
    }
    let engine = engine
        .map_err(anyhow::Error::msg)
        .context("Structural engine unavailable")?;
    let report = engine.compare(path, old, new)?;
    render_report(report, old, new)
}

fn render_report(report: Report, old: &[u8], new: &[u8]) -> Result<View> {
    let Report {
        language,
        status,
        aligned_lines,
        chunks,
    } = report;
    ensure!(
        language != "Binary" && !old.contains(&0) && !new.contains(&0),
        "Binary change"
    );
    let old = std::str::from_utf8(old).context("Before image is not UTF-8 text")?;
    let new = std::str::from_utf8(new).context("After image is not UTF-8 text")?;
    let plain = language == "Text" || language.starts_with("Text (");
    let label = if plain {
        format!("Text diff · {language}")
    } else {
        format!("Structural diff · {language}")
    };
    let old_lines: Vec<_> = old.lines().collect();
    let new_lines: Vec<_> = new.lines().collect();
    match status {
        Status::Unchanged if plain => {
            bail!("{label}: no inline changes reported; showing exact Git patch")
        }
        Status::Unchanged => {
            return Ok(View::Notice(format!(
                "No syntax changes detected · {language}. Use the Git patch for the exact changes."
            )));
        }
        Status::Created if old.is_empty() => {
            return Ok(View::Rows {
                label,
                rows: one_side(&new_lines, false),
            });
        }
        Status::Deleted if new.is_empty() => {
            return Ok(View::Rows {
                label,
                rows: one_side(&old_lines, true),
            });
        }
        Status::Changed => {}
        _ => bail!("Difftastic did not provide a two-sided alignment"),
    }

    ensure!(
        !aligned_lines.is_empty(),
        "Difftastic did not provide a line alignment"
    );
    // The JSON chunk rows can be sorted differently from the display. Index
    // highlights by side/line, and take ordering only from aligned_lines.
    let (mut old_changes, mut new_changes) = (BTreeMap::new(), BTreeMap::new());
    for change in chunks.into_iter().flatten() {
        for (side, changes) in [
            (change.lhs, &mut old_changes),
            (change.rhs, &mut new_changes),
        ] {
            if let Some(side) = side
                && !side.changes.is_empty()
            {
                changes
                    .entry(side.line_number)
                    .or_insert_with(Vec::new)
                    .extend(side.changes);
            }
        }
    }
    let mut rows = Vec::with_capacity(aligned_lines.len());
    let (mut old_index, mut new_index) = (0, 0);
    for (lhs, rhs) in aligned_lines {
        // Upstream may include a phantom line after a terminal newline.
        let lhs = real_line(lhs, &old_lines, old.ends_with('\n'))?;
        let rhs = real_line(rhs, &new_lines, new.ends_with('\n'))?;
        let before = aligned_line(lhs, &old_lines, &mut old_index, &mut old_changes)?;
        let after = aligned_line(rhs, &new_lines, &mut new_index, &mut new_changes)?;
        if before.is_some() || after.is_some() {
            rows.push(Row {
                old: before,
                new: after,
            });
        }
    }
    ensure!(
        old_index == old_lines.len() && new_index == new_lines.len(),
        "Difftastic alignment omitted source lines"
    );
    ensure!(
        old_changes.is_empty() && new_changes.is_empty(),
        "Difftastic omitted highlighted lines from alignment"
    );
    ensure!(
        rows.iter().any(Row::changed),
        "Difftastic reported changes without any visible highlights"
    );
    Ok(View::Rows { label, rows })
}

fn real_line(
    index: Option<usize>,
    lines: &[&str],
    terminal_newline: bool,
) -> Result<Option<usize>> {
    match index {
        None => Ok(None),
        Some(index) if index < lines.len() => Ok(Some(index)),
        Some(index) if index == lines.len() && terminal_newline => Ok(None),
        _ => bail!("Difftastic referred to a line outside the source"),
    }
}

fn aligned_line(
    index: Option<usize>,
    lines: &[&str],
    next: &mut usize,
    spans: &mut BTreeMap<usize, Vec<Span>>,
) -> Result<Option<Line>> {
    let Some(index) = index else {
        return Ok(None);
    };
    ensure!(
        index == *next,
        "Difftastic line alignment does not match the source"
    );
    *next += 1;
    let text = lines[index];
    let mut changes = Vec::new();
    for span in spans.remove(&index).unwrap_or_default() {
        let actual = text
            .get(span.start..span.end)
            .context("Highlight is not on source byte boundaries")?;
        // --tab-width=1 preserves byte positions, but Difftastic reports the
        // tab as a single space. Reject other unexpected source transforms.
        ensure!(
            actual == span.content || actual.replace('\t', " ") == span.content,
            "Difftastic highlight does not match the original source"
        );
        if span.start < span.end {
            changes.push((span.start, span.end));
        }
    }
    changes.sort_unstable();
    changes.dedup();
    ensure!(
        changes.windows(2).all(|pair| pair[0].1 <= pair[1].0),
        "Overlapping Difftastic highlights"
    );
    Ok(Some(Line {
        number: index + 1,
        text: text.to_owned(),
        changes,
    }))
}

fn one_side(lines: &[&str], old: bool) -> Vec<Row> {
    lines
        .iter()
        .enumerate()
        .map(|(i, text)| {
            let line = Some(Line {
                number: i + 1,
                text: (*text).to_owned(),
                changes: vec![(0, text.len())],
            });
            if old {
                Row {
                    old: line,
                    new: None,
                }
            } else {
                Row {
                    old: None,
                    new: line,
                }
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_syntax_unchanged_from_text_fallback() -> Result<()> {
        if std::env::var_os("DIFFDOG_DIFFT").is_none() {
            return Ok(());
        }
        let engine = Engine::discover()?;
        let old = b"fn main() { call(1); }\n";
        let new = b"fn main() {\n    call(1);\n}\n";
        let report = engine.compare(OsStr::new("source.rs"), old, new)?;
        assert!(
            matches!(render_report(report, old, new)?, View::Notice(label) if label.starts_with("No syntax changes detected"))
        );
        let invalid = b"fn main( {\n";
        let report = engine.compare(OsStr::new("source.rs"), old, invalid)?;
        assert!(
            matches!(render_report(report, old, invalid)?, View::Rows { label, .. } if label.starts_with("Text diff · Text ("))
        );
        let old = b"hello world\n";
        let new = b"hello reader\n";
        let report = engine.compare(OsStr::new("document.txt"), old, new)?;
        assert!(
            matches!(render_report(report, old, new)?, View::Rows { label, .. } if label == "Text diff · Text")
        );
        Ok(())
    }

    #[test]
    fn reflow_with_one_argument_changed() -> Result<()> {
        let old = "fn demo() {\r\n\tcall(\"café\", 10);\r\n}\r\n";
        let new = "fn demo() {\r\n\tcall(\r\n\t\t\"café\",\r\n\t\t20\r\n\t);\r\n}\r\n";
        let report = if std::env::var_os("DIFFDOG_DIFFT").is_some() {
            Engine::discover()?.compare(OsStr::new("demo.rs"), old.as_bytes(), new.as_bytes())?
        } else {
            serde_json::from_str(include_str!("../tests/fixtures/reflow.json"))?
        };
        let View::Rows { label, rows } = render_report(report, old.as_bytes(), new.as_bytes())?
        else {
            bail!("Expected structural diff");
        };
        assert_eq!(label, "Structural diff · Rust");
        let changes = |old: bool| {
            rows.iter()
                .filter_map(|row| {
                    if old {
                        row.old.as_ref()
                    } else {
                        row.new.as_ref()
                    }
                })
                .flat_map(|line| {
                    line.changes
                        .iter()
                        .map(|&(start, end)| (line.number, &line.text[start..end]))
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(changes(true), [(2, "10")]);
        assert_eq!(changes(false), [(4, "20")]);
        assert_eq!(rows.len(), 6);
        Ok(())
    }
}
