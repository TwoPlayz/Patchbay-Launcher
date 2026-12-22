//! Portable PDBs: which line of which file an instruction came from.

use crate::bytes::Cursor;
use crate::error::{Error, Result, malformed, unsupported};
use crate::metadata::Metadata;
use crate::schema::{Table, Token};
use flate2::read::DeflateDecoder;
use std::fmt;
use std::io::Read;

/// Far more than real debug information needs; protects against data that unpacks forever.
const MAX_UNPACKED: u32 = 256 << 20;
/// Longest path of a source file.
const MAX_PATH: usize = 32 << 10;
/// Bytes of line information for one method.
const MAX_POINTS: usize = 16 << 20;

pub struct Pdb {
    metadata: Metadata,
    id: [u8; 20],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SequencePoint {
    /// First IL offset this point applies to.
    pub offset: u32,
    /// For [`Pdb::document_name`].
    pub document: Token,
    /// `None` for code the compiler added, which belongs to no line.
    pub span: Option<Span>,
}

/// Lines and columns count from 1. The end column is the first one after the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub line: u32,
    pub column: u32,
    pub end_line: u32,
    pub end_column: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    /// As the compiler saw it.
    pub file: String,
    pub span: Span,
}

impl fmt::Debug for Pdb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Pdb").field(&self.id).finish()
    }
}

impl Pdb {
    /// Reads a separate `.pdb` file.
    pub fn parse(file: Vec<u8>) -> Result<Self> {
        if file.starts_with(b"Microsoft C/C++") {
            return Err(unsupported(
                "a Windows PDB (build with `DebugType` set to `portable`)",
            ));
        }
        let size = file.len();
        let metadata = Metadata::parse(file, 0..size)?;
        metadata.validate([Table::Document, Table::MethodDebugInformation].into_iter())?;
        let header = metadata.file.get(metadata.pdb.clone()).unwrap_or_default();
        let id = header
            .first_chunk()
            .copied()
            .ok_or_else(|| malformed("the file is not a PDB"))?;
        Ok(Self { metadata, id })
    }

    pub(crate) fn parse_embedded(data: &[u8]) -> Result<Self> {
        let mut cursor = Cursor::new(data, "the embedded PDB");
        if cursor.bytes(4)? != b"MPDB" {
            return Err(cursor.error("has the wrong signature"));
        }
        let size = cursor.u32()?;
        if size > MAX_UNPACKED {
            return Err(cursor.error("is too large"));
        }
        let mut file = Vec::new();
        let packed = cursor.bytes(cursor.remaining())?;
        let unpacked = DeflateDecoder::new(packed)
            .take(u64::from(size) + 1)
            .read_to_end(&mut file);
        if !matches!(unpacked, Ok(length) if length == size as usize) {
            return Err(cursor.error("cannot be unpacked"));
        }
        Self::parse(file)
    }

    /// Equals [`Assembly::pdb_id`](crate::Assembly::pdb_id) of the assembly it was built with. The
    /// line numbers of another build would point at the wrong places.
    pub fn id(&self) -> [u8; 20] {
        self.id
    }

    /// All source files.
    pub fn documents(&self) -> impl Iterator<Item = Token> + use<> {
        (1..=self.metadata.rows(Table::Document)).map(|row| Token::new(Table::Document, row))
    }

    pub fn document_name(&self, document: Token) -> Result<String> {
        const WHAT: &str = "the name of a source file";
        if !document.is(Table::Document) || !self.metadata.contains(document) {
            return Err(malformed(format!("{document:?} does not exist")));
        }
        let mut cursor = Cursor::new(self.metadata.blob(Table::Document, document.row(), 0), WHAT);
        if cursor.is_empty() {
            return Ok(String::new());
        }
        let separator = cursor.u8()?;
        let mut name = Vec::new();
        let mut first = true;
        while !cursor.is_empty() {
            if !first && separator != 0 {
                name.push(separator);
            }
            first = false;
            let part = self.metadata.blob_at(cursor.compressed()?);
            name.extend(part.ok_or_else(|| cursor.error("lies outside the file"))?);
            if name.len() > MAX_PATH {
                return Err(cursor.error("is too long"));
            }
        }
        String::from_utf8(name).map_err(|_| cursor.error("is not valid UTF-8"))
    }

    /// The points of a `MethodDef`, by ascending offset. Empty if the method has no source.
    pub fn sequence_points(&self, method: Token) -> Result<Vec<SequencePoint>> {
        const TABLE: Table = Table::MethodDebugInformation;
        let row = method.row();
        if !method.is(Table::MethodDef) || row == 0 || row > self.metadata.rows(TABLE) {
            return Ok(Vec::new());
        }
        let mut cursor = Cursor::new(self.metadata.blob(TABLE, row, 1), "a list of line numbers");
        if cursor.is_empty() {
            return Ok(Vec::new());
        }
        if cursor.remaining() > MAX_POINTS {
            return Err(cursor.error("is too long"));
        }
        cursor.compressed()?;
        let mut document = match self.metadata.token(TABLE, row, 0) {
            Some(document) => document,
            None => self.document(&mut cursor)?,
        };

        let mut points: Vec<SequencePoint> = Vec::new();
        let mut previous: Option<Span> = None;
        while !cursor.is_empty() {
            let distance = cursor.compressed()?;
            let offset = match points.last() {
                // Two points cannot share an offset, so zero announces another file instead.
                Some(_) if distance == 0 => {
                    document = self.document(&mut cursor)?;
                    continue;
                }
                Some(last) => last.offset.checked_add(distance),
                None => Some(distance),
            };
            let offset = offset.ok_or_else(|| cursor.error("contains an invalid offset"))?;
            let span = span(&mut cursor, previous)?;
            previous = span.or(previous);
            points.push(SequencePoint {
                offset,
                document,
                span,
            });
        }
        Ok(points)
    }

    fn document(&self, cursor: &mut Cursor) -> Result<Token> {
        let row = cursor.compressed()?;
        if (1..=self.metadata.rows(Table::Document)).contains(&row) {
            Ok(Token::new(Table::Document, row))
        } else {
            Err(cursor.error("names a source file that does not exist"))
        }
    }

    /// The source of an instruction. For code without a line of its own, the closest line before
    /// it, else the first line of the method.
    pub fn locate(&self, method: Token, offset: u32) -> Result<Option<Location>> {
        let points = self.sequence_points(method)?;
        let visible = || points.iter().filter_map(|point| Some((point, point.span?)));
        let found = visible()
            .take_while(|(point, _)| point.offset <= offset)
            .last()
            .or(visible().next());
        found
            .map(|(point, span)| {
                Ok(Location {
                    file: self.document_name(point.document)?,
                    span,
                })
            })
            .transpose()
    }
}

/// Reads the text range of one point. Everything but the first is stored as a difference.
fn span(cursor: &mut Cursor, previous: Option<Span>) -> Result<Option<Span>> {
    let lines = cursor.compressed()?;
    let columns = if lines == 0 {
        cursor.compressed()? as i32
    } else {
        cursor.compressed_signed()?
    };
    if lines == 0 && columns == 0 {
        return Ok(None);
    }
    let invalid = |cursor: &Cursor| -> Error { cursor.error("contains an invalid position") };
    let (line, column) = match previous {
        None => (Some(cursor.compressed()?), Some(cursor.compressed()?)),
        Some(previous) => (
            previous
                .line
                .checked_add_signed(cursor.compressed_signed()?),
            previous
                .column
                .checked_add_signed(cursor.compressed_signed()?),
        ),
    };
    let line = line.ok_or_else(|| invalid(cursor))?;
    let column = column.ok_or_else(|| invalid(cursor))?;
    let end_line = line.checked_add(lines).ok_or_else(|| invalid(cursor))?;
    let end_column = column
        .checked_add_signed(columns)
        .ok_or_else(|| invalid(cursor))?;
    Ok(Some(Span {
        line,
        column,
        end_line,
        end_column,
    }))
}
