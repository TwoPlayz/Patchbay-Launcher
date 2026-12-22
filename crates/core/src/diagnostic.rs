//! Problems, described the way a person needs them: what is wrong, where, and what to do.
//!
//! Every fallible function in this crate returns a [`Diagnostic`] (or a list of them), so the
//! command line, the launcher and MSBuild all show the same text and the same stable code.

mod render;
mod table;

pub use render::{Format, render, render_human, render_json, render_msbuild, summary};
pub use table::{ALL, Code, codes, find};

use std::fmt;
use std::ops::Range;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    Note,
    Warning,
    Error,
}

impl Severity {
    pub fn name(self) -> &'static str {
        match self {
            Self::Note => "note",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: &'static Code,
    pub severity: Severity,
    pub message: String,
    pub labels: Vec<Label>,
    /// What to do about it.
    pub help: Vec<String>,
    /// Background worth knowing.
    pub notes: Vec<String>,
}

/// A place in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    pub file: Arc<SourceFile>,
    pub span: Span,
    /// Shown next to the marked text, may be empty.
    pub text: String,
    /// The place the problem is about, as opposed to a related one.
    pub primary: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFile {
    pub name: String,
    /// Absent when only the position is known, for example from a debug symbol file.
    pub text: Option<String>,
}

/// Start (inclusive) and end (exclusive).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Span {
    pub start: Position,
    pub end: Position,
}

/// Line and column count from 1. Columns count characters, not bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Position {
    pub line: usize,
    pub column: usize,
}

impl Diagnostic {
    /// Uses the severity the code normally has.
    pub fn new(code: &'static Code, message: impl Into<String>) -> Self {
        Self {
            code,
            severity: code.severity,
            message: message.into(),
            labels: Vec::new(),
            help: Vec::new(),
            notes: Vec::new(),
        }
    }

    pub fn severity(mut self, severity: Severity) -> Self {
        self.severity = severity;
        self
    }

    pub fn at(mut self, file: &Arc<SourceFile>, span: Span) -> Self {
        self.labels.push(Label {
            file: file.clone(),
            span,
            text: String::new(),
            primary: true,
        });
        self
    }

    pub fn label(mut self, label: Label) -> Self {
        self.labels.push(label);
        self
    }

    pub fn help(mut self, text: impl Into<String>) -> Self {
        self.help.push(text.into());
        self
    }

    pub fn note(mut self, text: impl Into<String>) -> Self {
        self.notes.push(text.into());
        self
    }

    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }

    /// Adds "did you mean" if one of the candidates looks like what was written.
    pub fn suggest<'a>(self, wrong: &str, candidates: impl IntoIterator<Item = &'a str>) -> Self {
        match closest(wrong, candidates) {
            Some(name) => self.help(format!("did you mean `{name}`?")),
            None => self,
        }
    }
}

/// The message and code without position, for logs and plain message boxes.
impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.message, self.code.id)
    }
}

impl std::error::Error for Diagnostic {}

impl SourceFile {
    pub fn new(name: impl Into<String>, text: impl Into<String>) -> Arc<Self> {
        Arc::new(Self {
            name: name.into(),
            text: Some(text.into()),
        })
    }

    pub fn without_text(name: impl Into<String>) -> Arc<Self> {
        Arc::new(Self {
            name: name.into(),
            text: None,
        })
    }

    /// Converts a byte range of the text, as parsers report it.
    pub fn span(&self, bytes: Range<usize>) -> Span {
        let text = self.text.as_deref().unwrap_or_default();
        let position = |offset: usize| {
            let mut end = offset.min(text.len());
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            let before = &text[..end];
            let line_start = before.rfind('\n').map_or(0, |at| at + 1);
            Position {
                line: before.matches('\n').count() + 1,
                column: before[line_start..].chars().count() + 1,
            }
        };
        Span {
            start: position(bytes.start),
            end: position(bytes.end.max(bytes.start)),
        }
    }

    /// Converts positions whose columns count UTF-16 units, as .NET debug symbols do.
    pub fn span_from_utf16(&self, start: Position, end: Position) -> Span {
        let convert = |position: Position| {
            let Some(line) = self.line(position.line) else {
                return position;
            };
            let mut units = position.column.saturating_sub(1);
            let characters = line.chars().take_while(|c| {
                let fits = units > 0;
                units = units.saturating_sub(c.len_utf16());
                fits
            });
            let column = characters.count() + 1;
            Position {
                column: column + units,
                ..position
            }
        };
        Span {
            start: convert(start),
            end: convert(end),
        }
    }

    pub(crate) fn line(&self, number: usize) -> Option<&str> {
        let line = self
            .text
            .as_deref()?
            .split('\n')
            .nth(number.checked_sub(1)?)?;
        Some(line.strip_suffix('\r').unwrap_or(line))
    }
}

impl Span {
    pub fn new(start_line: usize, start_column: usize, end_line: usize, end_column: usize) -> Self {
        Self {
            start: Position {
                line: start_line,
                column: start_column,
            },
            end: Position {
                line: end_line,
                column: end_column,
            },
        }
    }
}

/// The candidate that is most likely meant, if any is close enough to be worth mentioning.
pub fn closest<'a>(wrong: &str, candidates: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let folded = wrong.to_lowercase();
    // A third of the word may differ; two letters always may, so that short words get help too.
    let limit = (wrong.chars().count() / 3).max(2);
    candidates
        .into_iter()
        .map(|name| {
            (
                strsim::damerau_levenshtein(&folded, &name.to_lowercase()),
                name,
            )
        })
        .filter(|(distance, name)| *distance <= limit && *distance < name.chars().count())
        .min()
        .map(|(_, name)| name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_offsets_become_lines_and_character_columns() {
        let file = SourceFile::new("a.toml", "x = 1\r\nnäme = \"\u{1F3B8}b\"\n");
        let start = file.text.as_ref().unwrap().find('b').unwrap();
        // The guitar is one character, two UTF-16 units and four bytes.
        assert_eq!(file.span(start..start + 1), Span::new(2, 10, 2, 11));
        let utf16 = file.span_from_utf16(
            Position {
                line: 2,
                column: 11,
            },
            Position {
                line: 2,
                column: 12,
            },
        );
        assert_eq!(utf16, Span::new(2, 10, 2, 11));
        assert_eq!(
            file.span(9999..9999).start.line,
            3,
            "an offset behind the end is no panic"
        );
    }

    #[test]
    fn suggestions_are_close_or_absent() {
        assert_eq!(
            closest("Updaet", ["Start", "Update", "OnUpdate"]),
            Some("Update")
        );
        assert_eq!(closest("versoin", ["name", "version"]), Some("version"));
        assert_eq!(closest("wibble", ["name", "version"]), None);
        assert_eq!(closest("ab", ["id"]), None);
    }
}
