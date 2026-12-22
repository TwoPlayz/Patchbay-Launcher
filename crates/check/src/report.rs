//! Turns places in a DLL into places in the author's source code.

use crate::subject::Mod;
use crate::types::short_name;
use patchbay_clr::{Location, Method, Token, TypeDef};
use patchbay_core::diagnostic::{Diagnostic, Label, Position, SourceFile, Span};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Source files are shown in excerpts; nobody writes larger ones by hand.
const MAX_SOURCE: u64 = 4 << 20;
/// How far above a method its attributes can start.
const MAX_ATTRIBUTE_LINES: usize = 60;

/// Something in one DLL of the mod.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    /// Position in [`Mod::dlls`].
    pub dll: usize,
    /// A method or type, or the assembly.
    pub owner: Token,
    /// Of the instruction, if the owner is a method.
    pub offset: u32,
}

/// Collects diagnostics for one mod.
pub struct Report<'a> {
    subject: &'a Mod,
    root: Option<PathBuf>,
    files: RefCell<HashMap<String, Arc<SourceFile>>>,
    pub diagnostics: Vec<Diagnostic>,
}

impl<'a> Report<'a> {
    pub fn new(subject: &'a Mod) -> Self {
        let root = subject
            .sources
            .as_ref()
            .map(|root| std::path::absolute(root).unwrap_or_else(|_| root.clone()));
        Self {
            subject,
            root,
            files: RefCell::default(),
            diagnostics: Vec::new(),
        }
    }

    pub fn add(&mut self, diagnostic: Diagnostic) {
        self.diagnostics.push(diagnostic);
    }

    /// Reports a problem at the first of these places and mentions some of the others.
    pub fn add_at(&mut self, diagnostic: Diagnostic, places: &[Place]) {
        let mut diagnostic = diagnostic;
        if let Some((first, others)) = places.split_first() {
            diagnostic = self.at(diagnostic, *first);
            let mut lines: Vec<Label> = Vec::new();
            for label in others.iter().filter_map(|place| self.label(*place)) {
                let is_new = |known: &Label| {
                    known.span.start.line != label.span.start.line || known.file != label.file
                };
                if lines.len() < 3 && diagnostic.labels.iter().chain(&lines).all(is_new) {
                    lines.push(Label {
                        primary: false,
                        text: "also here".to_owned(),
                        ..label
                    });
                }
            }
            diagnostic.labels.extend(lines);
        }
        self.add(diagnostic);
    }

    /// Reports a problem at a place the build step wrote down: file, start and end.
    pub fn add_in_file(
        &mut self,
        diagnostic: Diagnostic,
        at: Option<&(String, u32, u32, u32, u32)>,
        place: Place,
    ) {
        let diagnostic = match at {
            Some((file, line, column, end_line, end_column)) => {
                let file = self.file(file);
                let position = |line: &u32, column: &u32| Position {
                    line: *line as usize,
                    column: *column as usize,
                };
                let span =
                    file.span_from_utf16(position(line, column), position(end_line, end_column));
                diagnostic.at(&file, span)
            }
            None => self.at(diagnostic, place),
        };
        self.add(diagnostic);
    }

    fn at(&self, diagnostic: Diagnostic, place: Place) -> Diagnostic {
        match self.label(place) {
            Some(label) => diagnostic.label(label),
            None => diagnostic.note(format!("this is in {}", self.describe(place))),
        }
    }

    /// Where something is, for DLLs without a PDB.
    pub fn describe(&self, place: Place) -> String {
        let dll = &self.subject.dlls[place.dll];
        match (
            dll.assembly.method(place.owner),
            dll.assembly.type_def(place.owner),
        ) {
            (Some(method), _) => format!("`{}` of {}", method_label(&method), dll.path),
            (_, Some(ty)) => format!("`{}` of {}", short_name(ty.full_name()), dll.path),
            _ => dll.path.clone(),
        }
    }

    /// Whether there is a line of source code for it.
    pub fn is_located(&self, place: Place) -> bool {
        self.label(place).is_some()
    }

    fn label(&self, place: Place) -> Option<Label> {
        let dll = &self.subject.dlls[place.dll];
        let pdb = dll.pdb.as_ref()?;
        let locate = |method: Token, offset| pdb.locate(method, offset).ok().flatten();
        // A PDB knows no lines for types and fields. The first line of code tells the file at least.
        let first = |ty: TypeDef| {
            let first = |ty: &TypeDef| ty.methods().find_map(|method| locate(method.token(), 0));
            first(&ty).or_else(|| first(&ty.declaring_type()?))
        };
        let location = match dll.assembly.method(place.owner) {
            Some(method) => locate(place.owner, place.offset).or_else(|| {
                // One the author did not write.
                if method.name() == ".ctor" {
                    first(method.declaring_type())
                } else {
                    None
                }
            }),
            None => first(dll.assembly.type_def(place.owner)?),
        }?;
        let (file, span) = self.place_in_file(&location);
        let declared = dll
            .assembly
            .type_def(place.owner)
            .and_then(|ty| find_type(file.text.as_deref()?, ty.name(), span.start.line));
        Some(Label {
            file,
            span: declared.unwrap_or(span),
            text: String::new(),
            primary: true,
        })
    }

    fn place_in_file(&self, location: &Location) -> (Arc<SourceFile>, Span) {
        let file = self.file(&location.file);
        let position = |line: u32, column: u32| Position {
            line: line as usize,
            column: column as usize,
        };
        let patchbay_clr::Span {
            line,
            column,
            end_line,
            end_column,
        } = location.span;
        let span = file.span_from_utf16(position(line, column), position(end_line, end_column));
        (file, span)
    }

    /// Marks the attribute with this name above a patch method. Debug symbols only know the method's
    /// body, so the text of the source is searched upwards from there.
    pub fn add_at_attribute(
        &mut self,
        diagnostic: Diagnostic,
        place: Place,
        attribute: &str,
        target: &str,
    ) {
        let diagnostic = match self.find_attribute(place, attribute, target) {
            Some(label) => diagnostic.label(label),
            None => self.at(diagnostic, place),
        };
        self.add(diagnostic);
    }

    /// The place of an attribute, or of the method if the source is not there.
    pub fn attribute_label(&self, place: Place, attribute: &str, target: &str) -> Option<Label> {
        self.find_attribute(place, attribute, target)
            .or_else(|| self.label(place))
    }

    fn find_attribute(&self, place: Place, attribute: &str, target: &str) -> Option<Label> {
        let body = self.label(place)?;
        let lines: Vec<&str> = body
            .file
            .text
            .as_deref()?
            .lines()
            .take(body.span.start.line)
            .collect();
        let mut nearest = None;
        for (index, line) in lines.iter().enumerate().rev().take(MAX_ATTRIBUTE_LINES) {
            let Some((start, end)) = find_attribute(line, attribute) else {
                continue;
            };
            let column = |byte: usize| line[..byte].chars().count() + 1;
            let span = Span::new(index + 1, column(start), index + 1, column(end));
            let found = Label {
                span,
                ..body.clone()
            };
            // A method can have several attributes of one kind. The right one names the target.
            if has_word(&line[start..end], target) {
                return Some(found);
            }
            nearest.get_or_insert(found);
        }
        nearest
    }

    /// Marks a parameter in the head of a method.
    pub fn add_at_parameter(&mut self, diagnostic: Diagnostic, place: Place, name: &str) {
        let label = self.find_parameter(place, name);
        let diagnostic = match label {
            Some(label) => diagnostic.label(label),
            None => self.at(diagnostic, place),
        };
        self.add(diagnostic);
    }

    fn find_parameter(&self, place: Place, name: &str) -> Option<Label> {
        let method = self.subject.dlls[place.dll]
            .assembly
            .method(place.owner)?
            .name();
        let body = self.label(place)?;
        let lines: Vec<&str> = body
            .file
            .text
            .as_deref()?
            .lines()
            .take(body.span.start.line)
            .collect();
        let head = (0..lines.len())
            .rev()
            .take(MAX_ATTRIBUTE_LINES)
            .find(|&index| {
                find_word(lines[index], method)
                    .is_some_and(|at| lines[index][at + method.len()..].starts_with('('))
            })?;
        for (index, line) in lines.iter().enumerate().skip(head) {
            let from = if index == head {
                find_word(line, method)? + method.len()
            } else {
                0
            };
            let mut rest = from;
            while let Some(at) = find_word(&line[rest..], name).map(|at| at + rest) {
                let end = at + name.len();
                if line[end..].trim_start().starts_with([',', ')']) {
                    let column = |byte: usize| line[..byte].chars().count() + 1;
                    let span = Span::new(index + 1, column(at), index + 1, column(end));
                    return Some(Label { span, ..body });
                }
                rest = end;
            }
        }
        None
    }

    /// The source file behind a name in the PDB. The name can be anything, a path on another computer
    /// or in a network, so only files inside the author's own folder are opened.
    fn file(&self, document: &str) -> Arc<SourceFile> {
        if let Some(known) = self.files.borrow().get(document) {
            return known.clone();
        }
        let file = self.read(document).unwrap_or_else(|| {
            let name = document.rsplit(['/', '\\']).next().unwrap_or(document);
            SourceFile::without_text(name)
        });
        self.files
            .borrow_mut()
            .insert(document.to_owned(), file.clone());
        file
    }

    fn read(&self, document: &str) -> Option<Arc<SourceFile>> {
        let root = self.root.as_deref()?;
        let parts: Vec<&str> = document
            .split(['/', '\\'])
            .filter(|part| !part.is_empty())
            .collect();
        if parts.iter().any(|part| *part == "." || *part == "..") {
            return None;
        }
        let relative = if document.get(1..2) == Some(":") {
            below(root, &parts)?
        } else {
            // A build can shorten paths, such as to `/_/src/Mod.cs`. The longest ending that exists counts.
            (0..parts.len())
                .map(|skip| &parts[skip..])
                .find(|rest| is_file(root, rest))?
        };
        if !is_file(root, relative) {
            return None;
        }
        let path = join(root, relative);
        if path.metadata().ok()?.len() > MAX_SOURCE {
            return None;
        }
        let text = String::from_utf8_lossy(&std::fs::read(path).ok()?).into_owned();
        let text = text
            .strip_prefix('\u{feff}')
            .map(str::to_owned)
            .unwrap_or(text);
        Some(SourceFile::new(relative.join("/"), text))
    }
}

/// `Patches.BeforeUpdate`, `FancyHighway.OnLoad`. For code the compiler moved into a type of its own,
/// such as lambdas and async methods, the method the author wrote.
pub fn method_label(method: &Method) -> String {
    let mut ty = method.declaring_type();
    let mut name = method.name().to_owned();
    while let Some(outer) = ty.declaring_type().filter(|_| ty.name().starts_with('<')) {
        if let Some((written, _)) = ty.name()[1..]
            .split_once('>')
            .filter(|(written, _)| !written.is_empty())
        {
            name = written.to_owned();
        }
        ty = outer;
    }
    if let Some((written, _)) = name.strip_prefix('<').and_then(|name| name.split_once('>')) {
        name = written.to_owned();
    }
    format!("{}.{name}", short_name(ty.full_name()))
}

/// The parts of a path below a folder, compared as Windows does.
fn below<'p, 'd>(root: &Path, parts: &'p [&'d str]) -> Option<&'p [&'d str]> {
    let root = root.to_str()?;
    let root: Vec<&str> = root
        .split(['/', '\\'])
        .filter(|part| !part.is_empty())
        .collect();
    let is_below = parts.len() > root.len()
        && root
            .iter()
            .zip(parts)
            .all(|(a, b)| a.eq_ignore_ascii_case(b));
    is_below.then(|| &parts[root.len()..])
}

fn join(root: &Path, parts: &[&str]) -> PathBuf {
    parts
        .iter()
        .fold(root.to_owned(), |path, part| path.join(part))
}

fn is_file(root: &Path, parts: &[&str]) -> bool {
    // A part with a colon would be another drive or a hidden stream.
    !parts.iter().any(|part| part.contains(':')) && join(root, parts).is_file()
}

/// Byte range of `[Before(...)]`, with the brackets if the attribute stands alone in them.
fn find_attribute(line: &str, attribute: &str) -> Option<(usize, usize)> {
    let start =
        find_word(line, attribute).or_else(|| find_word(line, &format!("{attribute}Attribute")))?;
    let before = line[..start].trim_end();
    if !before.ends_with(['[', ',', '.', ':']) {
        return None;
    }
    let mut depth = 0;
    let mut end = line.trim_end().len();
    for (at, char) in line[start..].char_indices() {
        match char {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => continue,
        }
        if depth == 0 {
            end = start + at + 1;
            break;
        }
    }
    let alone = before.ends_with('[') && line[end..].starts_with(']');
    Some(if alone {
        (before.len() - 1, end + 1)
    } else {
        (start, end)
    })
}

/// The name of a type where it is declared, searched upwards from a line of its code.
fn find_type(text: &str, name: &str, from: usize) -> Option<Span> {
    let name = name.split('`').next()?;
    let lines: Vec<&str> = text.lines().take(from).collect();
    lines.iter().enumerate().rev().find_map(|(index, line)| {
        let at = find_word(line, name)?;
        let before = line[..at].split_whitespace().next_back();
        let is_declared = matches!(before, Some("class" | "struct" | "record"));
        let column = line[..at].chars().count() + 1;
        let is_comment = line.trim_start().starts_with("//");
        (is_declared && !is_comment)
            .then(|| Span::new(index + 1, column, index + 1, column + name.chars().count()))
    })
}

fn has_word(line: &str, word: &str) -> bool {
    find_word(line, word).is_some()
}

fn find_word(line: &str, word: &str) -> Option<usize> {
    if word.is_empty() {
        return None;
    }
    let is_letter = |char: char| char.is_alphanumeric() || char == '_';
    line.match_indices(word).map(|(at, _)| at).find(|&at| {
        !line[..at].chars().next_back().is_some_and(is_letter)
            && !line[at + word.len()..]
                .chars()
                .next()
                .is_some_and(is_letter)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attributes_are_found_in_a_line() {
        let line = "    [Before(typeof(Band), nameof(Band.Reset))]";
        assert_eq!(find_attribute(line, "Before"), Some((4, line.len())));
        let line = "    [Obsolete, Before(typeof(Band), \"Reset\")]";
        assert_eq!(
            find_attribute(line, "Before").map(|(start, end)| &line[start..end]),
            Some("Before(typeof(Band), \"Reset\")")
        );
        assert_eq!(
            find_attribute("    static void Before(Band self)", "Before"),
            None
        );
        assert_eq!(
            find_attribute("[BeforeAttribute(typeof(Band),", "Before"),
            Some((1, 30))
        );
    }

    #[test]
    fn types_are_found_where_they_are_declared() {
        let text = "public sealed class Glow : Mod\n{\n    // The class Glow is\n    Glow other;\n}\nclass Glow { }";
        assert_eq!(find_type(text, "Glow", 4), Some(Span::new(1, 21, 1, 25)));
        assert_eq!(
            find_type("readonly struct Pair<T>", "Pair`1", 1),
            Some(Span::new(1, 17, 1, 21))
        );
        assert_eq!(find_type(text, "Mod", 6), None);
    }

    #[test]
    fn words_are_whole() {
        assert_eq!(find_word("int score, int scores", "scores"), Some(15));
        assert_eq!(find_word("my_score", "score"), None);
    }

    #[test]
    fn paths_outside_the_folder_are_not_used() {
        let root = Path::new(r"C:\mods\fancy");
        assert_eq!(
            below(root, &["c:", "Mods", "fancy", "src", "A.cs"]),
            Some(&["src", "A.cs"][..])
        );
        assert_eq!(below(root, &["C:", "mods", "other", "A.cs"]), None);
        assert_eq!(below(root, &["C:", "mods", "fancy"]), None);
        assert!(!is_file(Path::new("."), &["Cargo.toml:hidden"]));
    }
}
