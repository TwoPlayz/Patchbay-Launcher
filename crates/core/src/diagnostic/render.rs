//! Diagnostics as text for people, JSON for programs, and the line format MSBuild understands.

use super::{Diagnostic, Label, Severity};
use serde_json::json;
use std::fmt::Write;
use std::str::FromStr;
use unicode_width::UnicodeWidthChar;

const TAB_WIDTH: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Human { color: bool },
    Json,
    Msbuild,
}

/// Parses the value of `--format`. Colour is the caller's decision, so `human` starts without.
impl FromStr for Format {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        match text {
            "human" => Ok(Self::Human { color: false }),
            "json" => Ok(Self::Json),
            "msbuild" => Ok(Self::Msbuild),
            _ => Err(format!(
                "`{text}` is not a format; use human, json or msbuild"
            )),
        }
    }
}

/// Everything ends with a line break; nothing at all is an empty string.
pub fn render(diagnostics: &[Diagnostic], format: Format) -> String {
    let mut out = String::new();
    for diagnostic in diagnostics {
        match format {
            Format::Human { color } => {
                out += &render_human(diagnostic, color);
                out.push('\n');
            }
            Format::Json => out += &render_json(diagnostic),
            Format::Msbuild => out += &render_msbuild(diagnostic),
        }
    }
    out
}

/// "2 errors, 1 warning", or `None` if there are neither.
pub fn summary(diagnostics: &[Diagnostic]) -> Option<String> {
    let count = |severity: Severity| {
        let number = diagnostics
            .iter()
            .filter(|d| d.severity == severity)
            .count();
        let plural = if number == 1 { "" } else { "s" };
        (number > 0).then(|| format!("{number} {}{plural}", severity.name()))
    };
    let parts: Vec<_> = [Severity::Error, Severity::Warning]
        .into_iter()
        .filter_map(count)
        .collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}

struct Style {
    color: bool,
}

const BOLD: &str = "1";
const FRAME: &str = "1;34";

impl Style {
    fn paint(&self, code: &str, text: &str) -> String {
        if self.color && !text.is_empty() {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }

    fn severity(severity: Severity) -> &'static str {
        match severity {
            Severity::Error => "1;31",
            Severity::Warning => "1;33",
            Severity::Note => "1;36",
        }
    }
}

pub fn render_human(diagnostic: &Diagnostic, color: bool) -> String {
    let style = Style { color };
    let tint = Style::severity(diagnostic.severity);
    let head = format!("{}[{}]", diagnostic.severity.name(), diagnostic.code.id);
    let message = format!(": {}", clean(&diagnostic.message));
    let mut out = format!(
        "{}{}\n",
        style.paint(tint, &head),
        style.paint(BOLD, &message)
    );

    let last_line = diagnostic
        .labels
        .iter()
        .map(|label| label.span.end.line)
        .max()
        .unwrap_or(0);
    let gutter = last_line.to_string().len();
    let bar = style.paint(FRAME, "|");

    // The main place first, related places after it; one frame per file.
    let mut labels: Vec<&Label> = diagnostic.labels.iter().collect();
    labels.sort_by_key(|label| !label.primary);
    let mut done: Vec<&str> = Vec::new();
    for first in &labels {
        if done.contains(&first.file.name.as_str()) {
            continue;
        }
        let arrow = if done.is_empty() { "-->" } else { ":::" };
        done.push(&first.file.name);
        let _ = writeln!(
            out,
            "{:gutter$}{} {}:{}:{}",
            "",
            style.paint(FRAME, arrow),
            clean(&first.file.name),
            first.span.start.line,
            first.span.start.column
        );
        let mut marks: Vec<Mark> = labels
            .iter()
            .filter(|label| label.file.name == first.file.name)
            .flat_map(|label| marks(label))
            .collect();
        if marks.is_empty() {
            continue;
        }
        marks.sort_by_key(|mark| (mark.line, mark.start));
        let _ = writeln!(out, "{:gutter$} {bar}", "");
        let mut shown = 0;
        for mark in marks {
            if mark.line != shown {
                if shown != 0 && mark.line > shown + 1 {
                    let _ = writeln!(out, "{}", style.paint(FRAME, "..."));
                }
                let number = style.paint(FRAME, &format!("{:>gutter$}", mark.line));
                let _ = writeln!(
                    out,
                    "{}",
                    format!("{number} {bar} {}", mark.source).trim_end()
                );
                shown = mark.line;
            }
            let sign = if mark.primary { "^" } else { "-" };
            let mut under = sign.repeat(mark.width);
            if !mark.text.is_empty() {
                let _ = write!(under, " {}", mark.text);
            }
            let under = style.paint(if mark.primary { tint } else { FRAME }, &under);
            let _ = writeln!(out, "{:gutter$} {bar} {:2$}{under}", "", "", mark.start);
        }
        let _ = writeln!(out, "{:gutter$} {bar}", "");
    }
    let sections = [("help", &diagnostic.help), ("note", &diagnostic.notes)];
    for (kind, texts) in sections {
        for text in texts {
            let indent = format!("\n{:1$}", "", gutter + 4 + kind.len() + 2);
            let _ = writeln!(
                out,
                "{:gutter$} {} {}: {}",
                "",
                style.paint(FRAME, "="),
                style.paint(BOLD, kind),
                clean_lines(text).join(&indent)
            );
        }
    }
    out
}

/// One underlined part of a source line. Positions are cells of a terminal.
struct Mark {
    line: usize,
    source: String,
    start: usize,
    width: usize,
    text: String,
    primary: bool,
}

/// A span over several lines is shown by its first and last line.
fn marks(label: &Label) -> Vec<Mark> {
    let (start, end) = (label.span.start, label.span.end);
    let mark = |line: usize, from: usize, to: Option<usize>, text: &str| {
        let source = label.file.line(line)?;
        let to = to.unwrap_or_else(|| source.trim_end().chars().count() + 1);
        let begin = cells(source, from);
        Some(Mark {
            line,
            source: printable(source),
            start: begin,
            width: cells(source, to).saturating_sub(begin).max(1),
            text: clean(text),
            primary: label.primary,
        })
    };
    if end.line <= start.line {
        return mark(start.line, start.column, Some(end.column), &label.text)
            .into_iter()
            .collect();
    }
    let indent = |line: usize| {
        let source = label.file.line(line).unwrap_or_default();
        source.chars().take_while(|c| c.is_whitespace()).count() + 1
    };
    let first = mark(start.line, start.column, None, "");
    // An end at the first column means the span stops at the line break before it.
    let last = if end.column <= indent(end.line) {
        None
    } else {
        mark(end.line, indent(end.line), Some(end.column), &label.text)
    };
    first.into_iter().chain(last).collect()
}

/// Terminal cells in front of a column.
fn cells(line: &str, column: usize) -> usize {
    line.chars().take(column.saturating_sub(1)).map(width).sum()
}

fn width(character: char) -> usize {
    if character == '\t' {
        TAB_WIDTH
    } else {
        visible(character).width().unwrap_or(1)
    }
}

/// Mod authors choose this text. Control characters could move the cursor or fake other output,
/// and direction marks could make a line read differently from what it is.
fn visible(character: char) -> char {
    match character {
        c if c.is_control() => '\u{fffd}',
        '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => '\u{fffd}',
        c => c,
    }
}

fn printable(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    for character in line.chars() {
        if character == '\t' {
            out.extend(std::iter::repeat_n(' ', TAB_WIDTH));
        } else {
            out.push(visible(character));
        }
    }
    out
}

fn clean(text: &str) -> String {
    clean_lines(text).join(" ")
}

fn clean_lines(text: &str) -> Vec<String> {
    text.lines().map(printable).collect()
}

/// One object on one line. Fields are only ever added.
pub fn render_json(diagnostic: &Diagnostic) -> String {
    let labels: Vec<_> = diagnostic
        .labels
        .iter()
        .map(|label| {
            json!({
                "file": label.file.name,
                "line": label.span.start.line,
                "column": label.span.start.column,
                "end_line": label.span.end.line,
                "end_column": label.span.end.column,
                "primary": label.primary,
                "text": label.text,
            })
        })
        .collect();
    let value = json!({
        "code": diagnostic.code.id,
        "severity": diagnostic.severity.name(),
        "message": diagnostic.message,
        "labels": labels,
        "help": diagnostic.help,
        "notes": diagnostic.notes,
    });
    format!("{value}\n")
}

/// `file(line,column): error PB0000: text`, which Visual Studio and `dotnet build` turn into a
/// clickable error. MSBuild has no level "note", it would not recognise the line, so a note
/// becomes a message.
pub fn render_msbuild(diagnostic: &Diagnostic) -> String {
    let place = match diagnostic.labels.iter().find(|label| label.primary) {
        Some(label) => format!(
            "{}({},{})",
            clean(&label.file.name),
            label.span.start.line,
            label.span.start.column
        ),
        // MSBuild wants an origin in front of the colon.
        None => "patchbay ".to_owned(),
    };
    let level = match diagnostic.severity {
        Severity::Note => "message",
        severity => severity.name(),
    };
    let mut text = clean(&diagnostic.message);
    for help in &diagnostic.help {
        let _ = write!(text, " ({})", clean(help));
    }
    format!("{place}: {level} {}: {text}\n", diagnostic.code.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostic::{SourceFile, Span, codes};

    fn sample() -> Diagnostic {
        let text = "class MyMod\n{\n    [Before(typeof(MenuManager), \"Updaet\")]\n}\n";
        let file = SourceFile::new("src/MyMod.cs", text);
        Diagnostic::new(
            &codes::MEMBER_MISSING,
            "`MenuManager` has no method `Updaet`",
        )
        .at(&file, Span::new(3, 5, 3, 44))
        .suggest("Updaet", ["Start", "Update"])
    }

    #[test]
    fn human_output_looks_like_rustc() {
        let expected = "\
error[PB2002]: `MenuManager` has no method `Updaet`
 --> src/MyMod.cs:3:5
  |
3 |     [Before(typeof(MenuManager), \"Updaet\")]
  |     ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
  |
  = help: did you mean `Update`?
";
        assert_eq!(render_human(&sample(), false), expected);
    }

    #[test]
    fn colours_do_not_change_the_text() {
        let colored = render_human(&sample(), true);
        assert!(colored.contains("\x1b[1;31merror[PB2002]\x1b[0m"));
        let mut plain = String::new();
        let mut rest = colored.as_str();
        while let Some(start) = rest.find('\x1b') {
            plain += &rest[..start];
            rest = &rest[start + rest[start..].find('m').unwrap() + 1..];
        }
        assert_eq!(plain + rest, render_human(&sample(), false));
    }

    #[test]
    fn carets_line_up_behind_tabs_and_wide_characters() {
        // A tab takes four cells, a CJK character two, an accent on its own none.
        let file = SourceFile::new("a", "\t日e\u{301}X = 1");
        let diagnostic =
            Diagnostic::new(&codes::MANIFEST_SYNTAX, "x").at(&file, Span::new(1, 5, 1, 6));
        let out = render_human(&diagnostic, false);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[3], "1 |     日e\u{301}X = 1");
        assert_eq!(lines[4], format!("  | {}^", " ".repeat(7)));
    }

    #[test]
    fn long_spans_show_first_and_last_line_and_related_places_follow() {
        let file = SourceFile::new("a.cs", "one(\n  two,\n  three,\n  four);\nfive\n");
        let other = SourceFile::without_text("b.cs");
        let label = |file: &std::sync::Arc<SourceFile>, span, text: &str, primary| Label {
            file: file.clone(),
            span,
            text: text.into(),
            primary,
        };
        let diagnostic = Diagnostic::new(&codes::PATCH_TWO_REPLACEMENTS, "m")
            .label(label(&other, Span::new(9, 2, 9, 3), "", false))
            .label(label(&file, Span::new(1, 1, 4, 8), "here", true))
            .label(label(&file, Span::new(5, 1, 5, 5), "and here", false));
        let expected = "\
error[PB3009]: m
 --> a.cs:1:1
  |
1 | one(
  | ^^^^
...
4 |   four);
  |   ^^^^^ here
5 | five
  | ---- and here
  |
 ::: b.cs:9:2
";
        assert_eq!(render_human(&diagnostic, false), expected);
    }

    #[test]
    fn terminal_control_sequences_are_defused() {
        let file = SourceFile::new("a", "name = \"\x1b[2J\u{202e}\"");
        let diagnostic = Diagnostic::new(&codes::MANIFEST_SYNTAX, "bad \x1b[31m\nname")
            .at(&file, Span::new(1, 1, 1, 2))
            .help("x\x07");
        let out = render_human(&diagnostic, false);
        assert!(!out.contains(['\x1b', '\x07', '\u{202e}']), "{out:?}");
        assert!(out.starts_with("error[PB1001]: bad \u{fffd}[31m name\n"));
    }

    #[test]
    fn json_is_one_object_per_line() {
        let out = render(&[sample(), sample()], Format::Json);
        assert_eq!(out.lines().count(), 2);
        let value: serde_json::Value = serde_json::from_str(out.lines().next().unwrap()).unwrap();
        assert_eq!(value["code"], "PB2002");
        assert_eq!(value["severity"], "error");
        assert_eq!(value["labels"][0]["line"], 3);
        assert_eq!(value["labels"][0]["end_column"], 44);
        assert_eq!(value["help"][0], "did you mean `Update`?");
    }

    #[test]
    fn msbuild_lines_have_the_expected_shape() {
        assert_eq!(
            render_msbuild(&sample()),
            "src/MyMod.cs(3,5): error PB2002: `MenuManager` has no method `Updaet` \
             (did you mean `Update`?)\n"
        );
        let nowhere = Diagnostic::new(&codes::SIDE_TOO_LARGE, "a\nb");
        assert_eq!(render_msbuild(&nowhere), "patchbay : warning PB4022: a b\n");
    }

    #[test]
    fn summary_counts() {
        let warning = sample().severity(Severity::Warning);
        assert_eq!(
            summary(&[sample(), warning, sample()]).as_deref(),
            Some("2 errors, 1 warning")
        );
        assert_eq!(summary(&[sample().severity(Severity::Note)]), None);
    }
}
