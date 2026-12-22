//! Names of types, resolved and as text in attribute arguments.

use crate::error::{Result, malformed};
use std::fmt;
use std::sync::Arc;

/// A class, struct or generic definition, named the same way from every assembly.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TypeName {
    /// Without `.dll`. The assembly a reference names, which may only forward to the real one.
    /// Empty if the source, text in an attribute, does not say.
    pub assembly: Arc<str>,
    /// ``Some.Namespace.Outer`1+Inner``
    pub name: Arc<str>,
}

impl TypeName {
    pub fn new(assembly: &str, name: &str) -> Self {
        Self {
            assembly: assembly.into(),
            name: name.into(),
        }
    }
}

impl fmt::Display for TypeName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

/// The text form of a type, which is how `typeof(...)` is stored in an attribute:
/// ``Ns.List`1[[System.Int32, System.Runtime]][], Some.Assembly, Version=...``.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReflectionName {
    pub ty: TypeName,
    /// Generic arguments.
    pub arguments: Vec<Self>,
    /// From the inside out: `int*[]` is a pointer, then an array.
    pub suffixes: Vec<Suffix>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Suffix {
    Pointer,
    ByRef,
    /// With the number of dimensions.
    Array(u32),
}

const MAX_DEPTH: u32 = 16;

impl ReflectionName {
    pub fn parse(text: &str) -> Result<Self> {
        let mut parser = Parser { text, rest: text };
        let name = parser.ty(true, 0)?;
        if parser.rest.is_empty() {
            Ok(name)
        } else {
            Err(parser.error())
        }
    }
}

struct Parser<'a> {
    text: &'a str,
    rest: &'a str,
}

impl Parser<'_> {
    fn error(&self) -> crate::Error {
        let shown: String = self.text.chars().take(200).collect();
        malformed(format!("`{shown}` is not a type name"))
    }

    fn take(&mut self, expected: char) -> bool {
        match self.rest.strip_prefix(expected) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    /// Text up to the next character with a meaning, without the escapes.
    fn name(&mut self) -> Result<String> {
        let mut name = String::new();
        let mut chars = self.rest.chars();
        while let Some(char) = chars.clone().next() {
            match char {
                ',' | '[' | ']' | '&' | '*' => break,
                '\\' => {
                    chars.next();
                    name.push(chars.next().ok_or_else(|| self.error())?);
                }
                _ => {
                    chars.next();
                    name.push(char);
                }
            }
        }
        self.rest = chars.as_str();
        if name.is_empty() {
            Err(self.error())
        } else {
            Ok(name)
        }
    }

    fn ty(&mut self, with_assembly: bool, depth: u32) -> Result<ReflectionName> {
        if depth > MAX_DEPTH {
            return Err(self.error());
        }
        let name = self.name()?;
        let mut arguments = Vec::new();
        let mut suffixes = Vec::new();
        loop {
            if self.take('*') {
                suffixes.push(Suffix::Pointer);
            } else if self.take('&') {
                suffixes.push(Suffix::ByRef);
            } else if self.take('[') {
                if self.rest.starts_with([']', ',', '*']) {
                    suffixes.push(Suffix::Array(self.array_rank()?));
                } else if arguments.is_empty() && suffixes.is_empty() {
                    arguments = self.arguments(depth)?;
                } else {
                    return Err(self.error());
                }
            } else {
                break;
            }
        }
        let mut assembly = String::new();
        if with_assembly && self.take(',') {
            // Version, culture and key follow the name; they do not matter for finding it.
            let end = if depth == 0 {
                self.rest.len()
            } else {
                self.rest.find(']').unwrap_or(self.rest.len())
            };
            let (full, rest) = self.rest.split_at(end);
            assembly = full.split(',').next().unwrap_or_default().trim().to_owned();
            self.rest = rest;
            if assembly.is_empty() {
                return Err(self.error());
            }
        }
        Ok(ReflectionName {
            ty: TypeName::new(&assembly, &name),
            arguments,
            suffixes,
        })
    }

    fn array_rank(&mut self) -> Result<u32> {
        let mut rank = 1;
        loop {
            if self.take(',') {
                rank += 1;
            } else if self.take(']') {
                return Ok(rank);
            } else if !self.take('*') {
                return Err(self.error());
            }
        }
    }

    fn arguments(&mut self, depth: u32) -> Result<Vec<ReflectionName>> {
        let mut arguments = Vec::new();
        loop {
            // Brackets around an argument make room for the name of its assembly.
            let quoted = self.take('[');
            arguments.push(self.ty(quoted, depth + 1)?);
            if quoted && !self.take(']') {
                return Err(self.error());
            }
            if self.take(']') {
                return Ok(arguments);
            }
            if !self.take(',') {
                return Err(self.error());
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn simple_names() {
        let name = ReflectionName::parse("Ns.Outer+Inner, Game, Version=1.0.0.0, Culture=neutral")
            .unwrap();
        assert_eq!(name.ty, TypeName::new("Game", "Ns.Outer+Inner"));
        assert!(name.arguments.is_empty() && name.suffixes.is_empty());
        assert_eq!(
            ReflectionName::parse("X").unwrap().ty,
            TypeName::new("", "X")
        );
    }

    #[test]
    fn generics_and_arrays() {
        let name =
            ReflectionName::parse("D`2[[System.Int32[,], Core, Version=4],[A.B, Mod]][]*, Lib")
                .unwrap();
        assert_eq!(name.ty, TypeName::new("Lib", "D`2"));
        assert_eq!(name.suffixes, [Suffix::Array(1), Suffix::Pointer]);
        assert_eq!(name.arguments[0].ty, TypeName::new("Core", "System.Int32"));
        assert_eq!(name.arguments[0].suffixes, [Suffix::Array(2)]);
        assert_eq!(name.arguments[1].ty, TypeName::new("Mod", "A.B"));
        let unquoted = ReflectionName::parse("L`1[X]").unwrap();
        assert_eq!(unquoted.arguments[0].ty, TypeName::new("", "X"));
    }

    #[test]
    fn escapes_belong_to_the_name() {
        assert_eq!(
            &*ReflectionName::parse(r"A\,B\\C").unwrap().ty.name,
            r"A,B\C"
        );
    }

    #[test]
    fn broken_names_are_refused() {
        for bad in [
            "", ",X", "A[", "A[[B]", "A[]]", "A[B", r"A\", "A, ", "A[][B]", "A[?]x",
        ] {
            assert!(ReflectionName::parse(bad).is_err(), "{bad}");
        }
        assert!(ReflectionName::parse(&"A[".repeat(100_000)).is_err());
    }
}
