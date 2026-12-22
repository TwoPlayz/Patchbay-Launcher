//! Method bodies: header, instructions and exception clauses.

use crate::bytes::Cursor;
use crate::error::{Result, malformed};
use crate::metadata::Metadata;
use crate::opcode::{Opcode, OperandKind};
use crate::schema::{StringToken, Table, Token};
use crate::signature::{Type, check_token, decode_locals};

/// Code of one method. The largest generated ones take a few hundred kilobytes.
const MAX_CODE: usize = 4 << 20;
/// Compilers write one section with exception clauses at most.
const MAX_SECTIONS: u32 = 16;
/// Bytes per exception clause.
const SMALL_CLAUSE: usize = 12;
const FAT_CLAUSE: usize = 24;

#[derive(Debug, Clone, PartialEq)]
pub struct Body {
    pub max_stack: u16,
    pub init_locals: bool,
    pub locals: Vec<Type>,
    pub instructions: Vec<Instruction>,
    pub clauses: Vec<Clause>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Instruction {
    /// From the start of the method's code, as in sequence points and stack traces.
    pub offset: u32,
    pub opcode: Opcode,
    pub operand: Operand,
}

/// Every token was checked to exist and to be of a kind the instruction accepts.
#[derive(Debug, Clone, PartialEq)]
pub enum Operand {
    None,
    I32(i32),
    I64(i64),
    F32(f32),
    F64(f64),
    /// Number of an argument or local, or the flags of `unaligned.` and `no.`.
    Variable(u16),
    /// Offset of the instruction to continue at.
    Target(u32),
    Switch(Vec<u32>),
    Token(Token),
    /// Text for [`Assembly::user_string`](crate::Assembly::user_string).
    String(StringToken),
}

/// A `try` with its handler. Offsets lie on instructions, ends may be the end of the code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clause {
    pub kind: ClauseKind,
    pub try_start: u32,
    pub try_end: u32,
    pub handler_start: u32,
    pub handler_end: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClauseKind {
    Catch(Token),
    Filter { start: u32 },
    Finally,
    Fault,
}

struct Header<'a> {
    max_stack: u16,
    init_locals: bool,
    more_sections: bool,
    locals: Option<Token>,
    code: &'a [u8],
}

fn header<'a>(cursor: &mut Cursor<'a>) -> Result<Header<'a>> {
    let first = cursor.u8()?;
    match first & 3 {
        2 => Ok(Header {
            max_stack: 8,
            init_locals: false,
            more_sections: false,
            locals: None,
            code: cursor.bytes(usize::from(first >> 2))?,
        }),
        3 => {
            if cursor.u8()? >> 4 != 3 {
                return Err(cursor.error("has a header of the wrong size"));
            }
            let max_stack = cursor.u16()?;
            let code_size = cursor.u32()? as usize;
            let locals = cursor.u32()?;
            Ok(Header {
                max_stack,
                init_locals: first & 0x10 != 0,
                more_sections: first & 0x08 != 0,
                locals: (locals != 0).then_some(Token(locals)),
                code: cursor.bytes(code_size)?,
            })
        }
        _ => Err(cursor.error("has an unknown header")),
    }
}

/// How many bytes decoding the body at the start of `data` has to look at. Finding that out takes
/// no time worth mentioning.
pub fn decoding_size(metadata: &Metadata, data: &[u8]) -> Result<usize> {
    let mut cursor = Cursor::new(data, "a method body");
    let header = header(&mut cursor)?;
    if header.code.len() > MAX_CODE {
        return Err(cursor.error("is too long"));
    }
    let locals = header.locals.map_or(0, |token| {
        metadata.blob(Table::StandAloneSig, token.row(), 0).len()
    });
    let mut more_sections = header.more_sections;
    let mut sections = 0;
    while more_sections {
        sections += 1;
        if sections > MAX_SECTIONS {
            return Err(cursor.error("has too many sections"));
        }
        cursor.align()?;
        let (fat, count, more) = section_header(&mut cursor)?;
        cursor.bytes(count * if fat { FAT_CLAUSE } else { SMALL_CLAUSE })?;
        more_sections = more;
    }
    Ok(cursor.position() + locals)
}

/// Decodes the body at the start of `data`.
pub fn decode(metadata: &Metadata, data: &[u8]) -> Result<Body> {
    let mut cursor = Cursor::new(data, "a method body");
    let header = header(&mut cursor)?;
    let locals = match header.locals {
        Some(token) if token.is(Table::StandAloneSig) && metadata.contains(token) => decode_locals(
            metadata,
            metadata.blob(Table::StandAloneSig, token.row(), 0),
        )?,
        Some(_) => return Err(cursor.error("has no valid list of locals")),
        None => Vec::new(),
    };
    let instructions = instructions(metadata, header.code)?;
    let end = header.code.len() as u32;
    let starts_at = |offset: u32| {
        instructions
            .binary_search_by_key(&offset, |instruction| instruction.offset)
            .is_ok()
    };
    for instruction in &instructions {
        let targets = match &instruction.operand {
            Operand::Target(target) => std::slice::from_ref(target),
            Operand::Switch(targets) => targets,
            _ => &[],
        };
        if !targets.iter().all(|&target| starts_at(target)) {
            return Err(malformed("a jump does not lead to an instruction"));
        }
    }

    let mut clauses = Vec::new();
    let mut more_sections = header.more_sections;
    while more_sections {
        cursor.align()?;
        more_sections = section(metadata, &mut cursor, &mut clauses)?;
    }
    for clause in &clauses {
        let filter = match clause.kind {
            ClauseKind::Filter { start } => start,
            _ => clause.handler_start,
        };
        let ranges = [
            (clause.try_start, clause.try_end),
            (clause.handler_start, clause.handler_end),
        ];
        let valid = starts_at(filter)
            && ranges
                .iter()
                .all(|&(from, to)| from < to && starts_at(from) && (to == end || starts_at(to)));
        if !valid {
            return Err(malformed("an exception handler does not fit the code"));
        }
    }
    Ok(Body {
        max_stack: header.max_stack,
        init_locals: header.init_locals,
        locals,
        instructions,
        clauses,
    })
}

/// Whether the clauses have the long form, how many there are, and whether another section follows.
fn section_header(cursor: &mut Cursor) -> Result<(bool, usize, bool)> {
    let flags = cursor.u8()?;
    if flags & 0x3f != 1 {
        return Err(cursor.error("has an unknown section"));
    }
    let fat = flags & 0x40 != 0;
    let size = if fat {
        usize::from(cursor.u8()?) | usize::from(cursor.u16()?) << 8
    } else {
        let size = cursor.u8()?;
        cursor.u16()?;
        size.into()
    };
    // Some compilers count the header, some do not, so only whole clauses are looked at.
    let count = size.saturating_sub(4) / if fat { FAT_CLAUSE } else { SMALL_CLAUSE };
    Ok((fat, count, flags & 0x80 != 0))
}

/// Reads one section with exception clauses; returns whether another one follows.
fn section(metadata: &Metadata, cursor: &mut Cursor, clauses: &mut Vec<Clause>) -> Result<bool> {
    let (fat, count, more) = section_header(cursor)?;
    for _ in 0..count {
        let wide = |cursor: &mut Cursor| {
            if fat {
                cursor.u32()
            } else {
                cursor.u16().map(u32::from)
            }
        };
        let range = |cursor: &mut Cursor| -> Result<(u32, u32)> {
            let start = wide(cursor)?;
            let length = if fat {
                cursor.u32()
            } else {
                cursor.u8().map(u32::from)
            }?;
            Ok((start, start.saturating_add(length)))
        };
        let kind = wide(cursor)?;
        let (try_start, try_end) = range(cursor)?;
        let (handler_start, handler_end) = range(cursor)?;
        let extra = cursor.u32()?;
        let kind = match kind {
            0 => {
                let token = Token(extra);
                check_kind(metadata, OperandKind::Type, token)?;
                ClauseKind::Catch(token)
            }
            1 => ClauseKind::Filter { start: extra },
            2 => ClauseKind::Finally,
            4 => ClauseKind::Fault,
            _ => return Err(cursor.error("has an unknown exception handler")),
        };
        clauses.push(Clause {
            kind,
            try_start,
            try_end,
            handler_start,
            handler_end,
        });
    }
    Ok(more)
}

fn instructions(metadata: &Metadata, code: &[u8]) -> Result<Vec<Instruction>> {
    let mut cursor = Cursor::new(code, "the code of a method");
    let mut instructions = Vec::new();
    while !cursor.is_empty() {
        let offset = cursor.position() as u32;
        let first = cursor.u8()?;
        let code = if first == 0xfe {
            0xfe00 | u16::from(cursor.u8()?)
        } else {
            first.into()
        };
        let opcode = Opcode::from_code(code)
            .ok_or_else(|| cursor.error(&format!("contains the unknown instruction {code:#x}")))?;
        let operand = operand(metadata, &mut cursor, opcode.operand_kind())?;
        instructions.push(Instruction {
            offset,
            opcode,
            operand,
        });
    }
    Ok(instructions)
}

fn operand(metadata: &Metadata, cursor: &mut Cursor, kind: OperandKind) -> Result<Operand> {
    // Jumps count from the end of the instruction.
    let target = |cursor: &Cursor, distance: i32| {
        (cursor.position() as u32)
            .checked_add_signed(distance)
            .ok_or_else(|| cursor.error("jumps out of the method"))
    };
    Ok(match kind {
        OperandKind::None => Operand::None,
        OperandKind::I8 => Operand::I32((cursor.u8()? as i8).into()),
        OperandKind::U8 | OperandKind::ShortVariable => Operand::Variable(cursor.u8()?.into()),
        OperandKind::Variable => Operand::Variable(cursor.u16()?),
        OperandKind::I32 => Operand::I32(cursor.u32()? as i32),
        OperandKind::I64 => Operand::I64(cursor.u64()? as i64),
        OperandKind::F32 => Operand::F32(f32::from_bits(cursor.u32()?)),
        OperandKind::F64 => Operand::F64(f64::from_bits(cursor.u64()?)),
        OperandKind::ShortTarget => {
            let distance = cursor.u8()? as i8;
            Operand::Target(target(cursor, distance.into())?)
        }
        OperandKind::Target => {
            let distance = cursor.u32()? as i32;
            Operand::Target(target(cursor, distance)?)
        }
        OperandKind::Switch => {
            let count = cursor.u32()? as usize;
            let table = cursor.bytes(count.saturating_mul(4))?;
            let mut entries = Cursor::new(table, "a switch");
            let targets = (0..count).map(|_| target(cursor, entries.u32()? as i32));
            Operand::Switch(targets.collect::<Result<_>>()?)
        }
        OperandKind::String => {
            let token = StringToken(cursor.u32()?);
            if metadata.user_string(token).is_none() {
                return Err(cursor.error("loads text that does not exist"));
            }
            Operand::String(token)
        }
        OperandKind::Method
        | OperandKind::Field
        | OperandKind::Type
        | OperandKind::AnyToken
        | OperandKind::Signature => {
            let token = Token(cursor.u32()?);
            check_kind(metadata, kind, token)?;
            Operand::Token(token)
        }
    })
}

fn check_kind(metadata: &Metadata, kind: OperandKind, token: Token) -> Result<()> {
    const METHOD: &[Table] = &[Table::MethodDef, Table::MemberRef, Table::MethodSpec];
    const FIELD: &[Table] = &[Table::Field, Table::MemberRef];
    const TYPE: &[Table] = &[Table::TypeDef, Table::TypeRef, Table::TypeSpec];
    let table = token
        .table()
        .ok_or_else(|| malformed("the code of a method uses an invalid token"))?;
    let fits = match kind {
        OperandKind::Method => METHOD.contains(&table),
        OperandKind::Field => FIELD.contains(&table),
        OperandKind::Type => TYPE.contains(&table),
        OperandKind::AnyToken => {
            METHOD.contains(&table) || FIELD.contains(&table) || TYPE.contains(&table)
        }
        OperandKind::Signature => table == Table::StandAloneSig,
        _ => false,
    };
    if !fits {
        return Err(malformed(format!(
            "the code of a method uses {token:?} in the wrong place"
        )));
    }
    check_token(metadata, token)
}
