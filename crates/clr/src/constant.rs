//! Constants and the arguments of custom attributes.

use crate::bytes::{Cursor, put_compressed};
use crate::error::{Result, malformed};
use crate::names::{ReflectionName, TypeName};
use crate::signature::{ARRAY_CODE, CLASS_CODE, STRING_CODE, Type, primitive_code};

/// Value of a `const` field, an enum member or a default argument.
#[derive(Debug, Clone, PartialEq)]
pub enum Constant {
    Bool(bool),
    /// A UTF-16 code unit.
    Char(u16),
    I8(i8),
    U8(u8),
    I16(i16),
    U16(u16),
    I32(i32),
    U32(u32),
    I64(i64),
    U64(u64),
    F32(f32),
    F64(f64),
    /// Halves of surrogate pairs, which C# allows alone, are replaced by U+FFFD when reading.
    String(String),
    Null,
}

impl Constant {
    /// Reads a number, `bool` or `char` of the type with this code.
    fn primitive(code: u8, cursor: &mut Cursor) -> Result<Self> {
        Ok(match code {
            0x02 => Self::Bool(cursor.u8()? != 0),
            0x03 => Self::Char(cursor.u16()?),
            0x04 => Self::I8(cursor.u8()? as i8),
            0x05 => Self::U8(cursor.u8()?),
            0x06 => Self::I16(cursor.u16()? as i16),
            0x07 => Self::U16(cursor.u16()?),
            0x08 => Self::I32(cursor.u32()? as i32),
            0x09 => Self::U32(cursor.u32()?),
            0x0a => Self::I64(cursor.u64()? as i64),
            0x0b => Self::U64(cursor.u64()?),
            0x0c => Self::F32(f32::from_bits(cursor.u32()?)),
            0x0d => Self::F64(f64::from_bits(cursor.u64()?)),
            _ => return Err(cursor.error("has an invalid type")),
        })
    }

    pub(crate) fn decode(code: u8, blob: &[u8]) -> Result<Self> {
        let mut cursor = Cursor::new(blob, "a constant");
        let value = match code {
            STRING_CODE => return Ok(Self::String(utf16(blob))),
            CLASS_CODE => {
                cursor.u32()?;
                Self::Null
            }
            _ => Self::primitive(code, &mut cursor)?,
        };
        if cursor.is_empty() {
            Ok(value)
        } else {
            Err(cursor.error("has the wrong size"))
        }
    }

    pub(crate) fn code(&self) -> u8 {
        let ty: Type = match self {
            Self::Bool(_) => Type::Bool,
            Self::Char(_) => Type::Char,
            Self::I8(_) => Type::I8,
            Self::U8(_) => Type::U8,
            Self::I16(_) => Type::I16,
            Self::U16(_) => Type::U16,
            Self::I32(_) => Type::I32,
            Self::U32(_) => Type::U32,
            Self::I64(_) => Type::I64,
            Self::U64(_) => Type::U64,
            Self::F32(_) => Type::F32,
            Self::F64(_) => Type::F64,
            Self::String(_) => return STRING_CODE,
            Self::Null => return CLASS_CODE,
        };
        primitive_code(&ty).expect("all of these are primitive")
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        match self {
            Self::Bool(value) => vec![u8::from(*value)],
            Self::Char(value) | Self::U16(value) => value.to_le_bytes().into(),
            Self::I8(value) => value.to_le_bytes().into(),
            Self::U8(value) => vec![*value],
            Self::I16(value) => value.to_le_bytes().into(),
            Self::I32(value) => value.to_le_bytes().into(),
            Self::U32(value) => value.to_le_bytes().into(),
            Self::I64(value) => value.to_le_bytes().into(),
            Self::U64(value) => value.to_le_bytes().into(),
            Self::F32(value) => value.to_le_bytes().into(),
            Self::F64(value) => value.to_le_bytes().into(),
            Self::String(text) => text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
            Self::Null => vec![0; 4],
        }
    }
}

/// UTF-16 bytes to text. An odd last byte is ignored.
pub fn utf16(bytes: &[u8]) -> String {
    let units = bytes
        .as_chunks()
        .0
        .iter()
        .map(|&unit| u16::from_le_bytes(unit));
    char::decode_utf16(units)
        .map(|char| char.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// An argument of a custom attribute.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// `Null` stands for a null string, type or array.
    Constant(Constant),
    /// `typeof(...)`, see [`ReflectionName::parse`].
    Type(String),
    Enum {
        ty: TypeName,
        value: Constant,
    },
    Array(Vec<Self>),
    /// A value passed as `object`.
    Boxed(Box<Self>),
}

impl Value {
    pub fn string(text: impl Into<String>) -> Self {
        Self::Constant(Constant::String(text.into()))
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Constant(Constant::String(text)) => Some(text),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NamedValue {
    pub name: String,
    /// `false` if it sets a property.
    pub is_field: bool,
    pub value: Value,
}

/// Arguments of one attribute.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AttributeValues {
    pub positional: Vec<Value>,
    pub named: Vec<NamedValue>,
}

const ENUM_CODE: u8 = 0x55;
const TYPE_CODE: u8 = 0x50;
const BOXED_CODE: u8 = 0x51;
const FIELD_CODE: u8 = 0x53;
const PROPERTY_CODE: u8 = 0x54;
const MAX_DEPTH: u32 = 8;
/// A decoded value takes many times the space of its bytes.
const MAX_ATTRIBUTE: usize = 1 << 20;

/// What to read next.
enum Shape {
    Primitive(u8),
    String,
    Type,
    Enum(TypeName),
    Array(Box<Self>),
    Boxed,
}

pub struct AttributeDecoder<'a> {
    cursor: Cursor<'a>,
    /// Underlying type of an enum.
    enum_type: &'a dyn Fn(&TypeName) -> Option<Type<TypeName>>,
}

impl<'a> AttributeDecoder<'a> {
    pub fn decode(
        blob: &'a [u8],
        params: &[Type<TypeName>],
        enum_type: &'a dyn Fn(&TypeName) -> Option<Type<TypeName>>,
    ) -> Result<AttributeValues> {
        // Compilers may leave out the whole value of an attribute without arguments.
        if blob.is_empty() && params.is_empty() {
            return Ok(AttributeValues::default());
        }
        let mut decoder = Self {
            cursor: Cursor::new(blob, "an attribute"),
            enum_type,
        };
        if blob.len() > MAX_ATTRIBUTE {
            return Err(decoder.cursor.error("is too long"));
        }
        if decoder.cursor.u16()? != 1 {
            return Err(decoder.cursor.error("has an unknown version"));
        }
        let positional = params
            .iter()
            .map(|param| {
                let shape = shape(param)
                    .ok_or_else(|| malformed("an attribute has an impossible parameter"))?;
                decoder.value(&shape, 0)
            })
            .collect::<Result<_>>()?;
        let count = decoder.cursor.u16()?;
        let named = (0..count).map(|_| decoder.named()).collect::<Result<_>>()?;
        if decoder.cursor.is_empty() {
            Ok(AttributeValues { positional, named })
        } else {
            Err(decoder.cursor.error("is longer than its content"))
        }
    }

    fn named(&mut self) -> Result<NamedValue> {
        let is_field = match self.cursor.u8()? {
            FIELD_CODE => true,
            PROPERTY_CODE => false,
            _ => return Err(self.cursor.error("has an invalid named argument")),
        };
        let shape = self.shape(0)?;
        let name = self
            .text()?
            .ok_or_else(|| self.cursor.error("has an argument without a name"))?;
        Ok(NamedValue {
            name,
            is_field,
            value: self.value(&shape, 0)?,
        })
    }

    /// Reads the type of a named argument or of a boxed value.
    fn shape(&mut self, depth: u32) -> Result<Shape> {
        if depth > 1 {
            return Err(self.cursor.error("contains an array of arrays"));
        }
        Ok(match self.cursor.u8()? {
            code @ 0x02..=0x0d => Shape::Primitive(code),
            STRING_CODE => Shape::String,
            TYPE_CODE => Shape::Type,
            BOXED_CODE => Shape::Boxed,
            ARRAY_CODE => Shape::Array(Box::new(self.shape(depth + 1)?)),
            ENUM_CODE => {
                let text = self
                    .text()?
                    .ok_or_else(|| self.cursor.error("has an enum without a name"))?;
                Shape::Enum(ReflectionName::parse(&text)?.ty)
            }
            _ => return Err(self.cursor.error("has an argument of an impossible type")),
        })
    }

    fn value(&mut self, shape: &Shape, depth: u32) -> Result<Value> {
        if depth > MAX_DEPTH {
            return Err(self.cursor.error("is nested too deeply"));
        }
        const NULL: Value = Value::Constant(Constant::Null);
        Ok(match shape {
            Shape::Primitive(code) => {
                Value::Constant(Constant::primitive(*code, &mut self.cursor)?)
            }
            Shape::String => self.text()?.map_or(NULL, Value::string),
            Shape::Type => self.text()?.map_or(NULL, Value::Type),
            Shape::Enum(ty) => {
                let underlying = (self.enum_type)(ty).unwrap_or(Type::I32);
                let code = primitive_code(&underlying)
                    .ok_or_else(|| self.cursor.error("uses an enum without a number type"))?;
                Value::Enum {
                    ty: ty.clone(),
                    value: Constant::primitive(code, &mut self.cursor)?,
                }
            }
            Shape::Array(element) => {
                let count = self.cursor.u32()?;
                if count == u32::MAX {
                    return Ok(NULL);
                }
                // Every element takes at least one byte.
                if count as usize > self.cursor.remaining() {
                    return Err(self.cursor.error("announces more elements than it holds"));
                }
                Value::Array(
                    (0..count)
                        .map(|_| self.value(element, depth + 1))
                        .collect::<Result<_>>()?,
                )
            }
            Shape::Boxed => {
                let shape = self.shape(0)?;
                Value::Boxed(Box::new(self.value(&shape, depth + 1)?))
            }
        })
    }

    fn text(&mut self) -> Result<Option<String>> {
        if self.cursor.peek() == Some(0xff) {
            self.cursor.u8()?;
            return Ok(None);
        }
        let size = self.cursor.compressed()? as usize;
        let text = std::str::from_utf8(self.cursor.bytes(size)?)
            .map_err(|_| self.cursor.error("contains text that is not valid UTF-8"))?;
        Ok(Some(text.to_owned()))
    }
}

fn shape(param: &Type<TypeName>) -> Option<Shape> {
    Some(match param {
        Type::String => Shape::String,
        Type::Object => Shape::Boxed,
        Type::Class(name) if &*name.name == "System.Type" => Shape::Type,
        // Attributes take no other classes, so tools that write `class` for an enum are understood.
        Type::Value(name) | Type::Class(name) => Shape::Enum(name.clone()),
        Type::Array(element) if !matches!(**element, Type::Array(_)) => {
            Shape::Array(Box::new(shape(element)?))
        }
        other => Shape::Primitive(primitive_code(other)?),
    })
}

/// Encodes the arguments of an attribute, or says what cannot be expressed.
pub fn encode_attribute(
    positional: &[Value],
    named: &[NamedValue],
) -> std::result::Result<Vec<u8>, String> {
    let mut out = vec![1, 0];
    for value in positional {
        put_value(&mut out, value)?;
    }
    let count =
        u16::try_from(named.len()).map_err(|_| "an attribute has too many named arguments")?;
    out.extend(count.to_le_bytes());
    for argument in named {
        out.push(if argument.is_field {
            FIELD_CODE
        } else {
            PROPERTY_CODE
        });
        put_shape(&mut out, &argument.value)?;
        put_text(&mut out, &argument.name);
        put_value(&mut out, &argument.value)?;
    }
    Ok(out)
}

fn put_shape(out: &mut Vec<u8>, value: &Value) -> std::result::Result<(), String> {
    match value {
        Value::Constant(Constant::Null) => out.push(STRING_CODE),
        Value::Constant(constant) => out.push(constant.code()),
        Value::Type(_) => out.push(TYPE_CODE),
        Value::Boxed(_) => out.push(BOXED_CODE),
        Value::Enum { ty, .. } => {
            out.push(ENUM_CODE);
            let separator = if ty.assembly.is_empty() { "" } else { ", " };
            put_text(out, &format!("{}{separator}{}", ty.name, ty.assembly));
        }
        Value::Array(elements) => {
            let first = elements
                .first()
                .ok_or("the element type of an empty array is unknown")?;
            out.push(ARRAY_CODE);
            put_shape(out, first)?;
        }
    }
    Ok(())
}

fn put_value(out: &mut Vec<u8>, value: &Value) -> std::result::Result<(), String> {
    match value {
        Value::Constant(Constant::Null) => out.push(0xff),
        Value::Constant(Constant::String(text)) | Value::Type(text) => put_text(out, text),
        Value::Constant(constant)
        | Value::Enum {
            value: constant, ..
        } => out.extend(constant.encode()),
        Value::Array(elements) => {
            out.extend((elements.len() as u32).to_le_bytes());
            for element in elements {
                put_value(out, element)?;
            }
        }
        Value::Boxed(inner) => {
            put_shape(out, inner)?;
            put_value(out, inner)?;
        }
    }
    Ok(())
}

fn put_text(out: &mut Vec<u8>, text: &str) {
    put_compressed(out, text.len() as u32);
    out.extend(text.as_bytes());
}
