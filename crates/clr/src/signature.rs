//! Signatures: types as they appear in fields, methods, locals and generic arguments.

use crate::bytes::{Cursor, put_compressed, put_compressed_signed};
use crate::error::{Result, malformed, unsupported};
use crate::metadata::Metadata;
use crate::schema::{TYPE_DEF_OR_REF, Table, Token};

/// `List<List<...>>` nests one level per `<`; real code stays far below this.
const MAX_DEPTH: u32 = 64;
/// Types in one signature. A method can have 65535 locals, nothing else comes close.
const MAX_TYPES: u32 = 1 << 17;

/// A type in a signature. `N` is how classes and structs are named: a [`Token`] as stored in the
/// file, or a [`TypeName`](crate::TypeName) after resolving.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Type<N = Token> {
    Void,
    Bool,
    Char,
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
    F32,
    F64,
    IntPtr,
    UIntPtr,
    String,
    Object,
    TypedReference,
    Class(N),
    /// Struct or enum.
    Value(N),
    /// A generic type with its arguments.
    Generic {
        value_type: bool,
        name: N,
        arguments: Vec<Self>,
    },
    /// `T[]`
    Array(Box<Self>),
    /// `T[,]` and other arrays that are not plain vectors.
    MultiArray {
        element: Box<Self>,
        rank: u32,
        sizes: Vec<u32>,
        lower_bounds: Vec<i32>,
    },
    Pointer(Box<Self>),
    ByRef(Box<Self>),
    /// The n-th generic parameter of the declaring type.
    TypeParam(u32),
    /// The n-th generic parameter of the method.
    MethodParam(u32),
    FunctionPointer(Box<MethodSig<N>>),
    /// `modreq` (`required`) or `modopt`, such as the `InAttribute` on `in` parameters.
    Modified {
        required: bool,
        modifier: N,
        ty: Box<Self>,
    },
    /// Only for locals: a `fixed` variable.
    Pinned(Box<Self>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CallingConvention {
    Managed,
    C,
    StdCall,
    ThisCall,
    FastCall,
    VarArg,
    /// Platform default, or named by a `modopt` on the return type.
    Unmanaged,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MethodSig<N = Token> {
    pub has_this: bool,
    pub explicit_this: bool,
    pub convention: CallingConvention,
    /// Number of generic parameters of the method itself.
    pub generic_count: u32,
    pub ret: Type<N>,
    pub params: Vec<Type<N>>,
    /// For a call of a `VarArg` method: how many parameters the method declares.
    pub fixed_params: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PropertySig<N = Token> {
    pub has_this: bool,
    pub ty: Type<N>,
    /// Index parameters.
    pub params: Vec<Type<N>>,
}

/// What a `MemberRef` points at.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MemberSig<N = Token> {
    Field(Type<N>),
    Method(MethodSig<N>),
}

impl<N> Type<N> {
    pub fn array(element: Self) -> Self {
        Self::Array(Box::new(element))
    }

    pub fn by_ref(target: Self) -> Self {
        Self::ByRef(Box::new(target))
    }

    pub fn pointer(target: Self) -> Self {
        Self::Pointer(Box::new(target))
    }

    /// Class, struct or generic definition; `None` for arrays, primitives and the like.
    pub fn name(&self) -> Option<&N> {
        match self {
            Self::Class(name) | Self::Value(name) | Self::Generic { name, .. } => Some(name),
            Self::Modified { ty, .. } | Self::Pinned(ty) => ty.name(),
            _ => None,
        }
    }

    /// The same type without `modreq`, `modopt` and `pinned` around it.
    pub fn unmodified(&self) -> &Self {
        match self {
            Self::Modified { ty, .. } | Self::Pinned(ty) => ty.unmodified(),
            other => other,
        }
    }

    /// Replaces every name.
    pub fn map<M>(&self, name: &mut impl FnMut(&N) -> M) -> Type<M> {
        let mut boxed = |ty: &Self| Box::new(ty.map(name));
        match self {
            Self::Void => Type::Void,
            Self::Bool => Type::Bool,
            Self::Char => Type::Char,
            Self::I8 => Type::I8,
            Self::U8 => Type::U8,
            Self::I16 => Type::I16,
            Self::U16 => Type::U16,
            Self::I32 => Type::I32,
            Self::U32 => Type::U32,
            Self::I64 => Type::I64,
            Self::U64 => Type::U64,
            Self::F32 => Type::F32,
            Self::F64 => Type::F64,
            Self::IntPtr => Type::IntPtr,
            Self::UIntPtr => Type::UIntPtr,
            Self::String => Type::String,
            Self::Object => Type::Object,
            Self::TypedReference => Type::TypedReference,
            Self::Array(element) => Type::Array(boxed(element)),
            Self::MultiArray {
                element,
                rank,
                sizes,
                lower_bounds,
            } => Type::MultiArray {
                element: boxed(element),
                rank: *rank,
                sizes: sizes.clone(),
                lower_bounds: lower_bounds.clone(),
            },
            Self::Pointer(target) => Type::Pointer(boxed(target)),
            Self::ByRef(target) => Type::ByRef(boxed(target)),
            Self::Pinned(target) => Type::Pinned(boxed(target)),
            Self::TypeParam(index) => Type::TypeParam(*index),
            Self::MethodParam(index) => Type::MethodParam(*index),
            Self::Class(class) => Type::Class(name(class)),
            Self::Value(value) => Type::Value(name(value)),
            Self::Generic {
                value_type,
                name: definition,
                arguments,
            } => Type::Generic {
                value_type: *value_type,
                name: name(definition),
                arguments: arguments
                    .iter()
                    .map(|argument| argument.map(name))
                    .collect(),
            },
            Self::FunctionPointer(signature) => {
                Type::FunctionPointer(Box::new(signature.map(name)))
            }
            Self::Modified {
                required,
                modifier,
                ty,
            } => Type::Modified {
                required: *required,
                modifier: name(modifier),
                ty: Box::new(ty.map(name)),
            },
        }
    }
}

impl<N> MethodSig<N> {
    /// An ordinary method without generic parameters.
    pub fn new(has_this: bool, ret: Type<N>, params: Vec<Type<N>>) -> Self {
        Self {
            has_this,
            explicit_this: false,
            convention: CallingConvention::Managed,
            generic_count: 0,
            ret,
            params,
            fixed_params: None,
        }
    }

    pub fn map<M>(&self, name: &mut impl FnMut(&N) -> M) -> MethodSig<M> {
        MethodSig {
            has_this: self.has_this,
            explicit_this: self.explicit_this,
            convention: self.convention,
            generic_count: self.generic_count,
            ret: self.ret.map(name),
            params: self.params.iter().map(|param| param.map(name)).collect(),
            fixed_params: self.fixed_params,
        }
    }
}

impl<N> MemberSig<N> {
    pub fn map<M>(&self, name: &mut impl FnMut(&N) -> M) -> MemberSig<M> {
        match self {
            Self::Field(ty) => MemberSig::Field(ty.map(name)),
            Self::Method(signature) => MemberSig::Method(signature.map(name)),
        }
    }
}

mod code {
    pub const VOID: u8 = 0x01;
    pub const BOOL: u8 = 0x02;
    pub const CHAR: u8 = 0x03;
    pub const I8: u8 = 0x04;
    pub const U8: u8 = 0x05;
    pub const I16: u8 = 0x06;
    pub const U16: u8 = 0x07;
    pub const I32: u8 = 0x08;
    pub const U32: u8 = 0x09;
    pub const I64: u8 = 0x0a;
    pub const U64: u8 = 0x0b;
    pub const F32: u8 = 0x0c;
    pub const F64: u8 = 0x0d;
    pub const STRING: u8 = 0x0e;
    pub const POINTER: u8 = 0x0f;
    pub const BY_REF: u8 = 0x10;
    pub const VALUE_TYPE: u8 = 0x11;
    pub const CLASS: u8 = 0x12;
    pub const TYPE_PARAM: u8 = 0x13;
    pub const MULTI_ARRAY: u8 = 0x14;
    pub const GENERIC: u8 = 0x15;
    pub const TYPED_REFERENCE: u8 = 0x16;
    pub const INT_PTR: u8 = 0x18;
    pub const UINT_PTR: u8 = 0x19;
    pub const FUNCTION_POINTER: u8 = 0x1b;
    pub const OBJECT: u8 = 0x1c;
    pub const ARRAY: u8 = 0x1d;
    pub const METHOD_PARAM: u8 = 0x1e;
    pub const REQUIRED_MODIFIER: u8 = 0x1f;
    pub const OPTIONAL_MODIFIER: u8 = 0x20;
    pub const SENTINEL: u8 = 0x41;
    pub const PINNED: u8 = 0x45;
}

const FIELD: u8 = 0x06;
const LOCALS: u8 = 0x07;
const PROPERTY: u8 = 0x08;
const METHOD_SPEC: u8 = 0x0a;
const KIND: u8 = 0x0f;
const GENERIC: u8 = 0x10;
const HAS_THIS: u8 = 0x20;
const EXPLICIT_THIS: u8 = 0x40;

/// Where a type stands, because `void` and `pinned` are only legal in some places.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Ordinary,
    /// Return type or target of a pointer: may be `void`.
    MaybeVoid,
    Local,
}

/// Decodes one signature. The whole blob must be used up, so no two readers can see it differently.
struct Decoder<'a> {
    cursor: Cursor<'a>,
    metadata: &'a Metadata,
    types: u32,
    depth: u32,
}

pub fn decode_field(metadata: &Metadata, blob: &[u8]) -> Result<Type> {
    Decoder::run(metadata, blob, "a field signature", |decoder| {
        decoder.expect(FIELD)?;
        decoder.ty(Place::Ordinary)
    })
}

pub fn decode_method(metadata: &Metadata, blob: &[u8]) -> Result<MethodSig> {
    Decoder::run(metadata, blob, "a method signature", Decoder::method)
}

pub fn decode_member(metadata: &Metadata, blob: &[u8]) -> Result<MemberSig> {
    if blob.first() == Some(&FIELD) {
        decode_field(metadata, blob).map(MemberSig::Field)
    } else {
        decode_method(metadata, blob).map(MemberSig::Method)
    }
}

pub fn decode_property(metadata: &Metadata, blob: &[u8]) -> Result<PropertySig> {
    Decoder::run(metadata, blob, "a property signature", |decoder| {
        let head = decoder.cursor.u8()?;
        if head & !HAS_THIS != PROPERTY {
            return Err(decoder.cursor.error("has the wrong kind"));
        }
        let count = decoder.cursor.count()?;
        let ty = decoder.ty(Place::Ordinary)?;
        let params = decoder.types(count, Place::Ordinary)?;
        Ok(PropertySig {
            has_this: head & HAS_THIS != 0,
            ty,
            params,
        })
    })
}

pub fn decode_locals(metadata: &Metadata, blob: &[u8]) -> Result<Vec<Type>> {
    Decoder::run(
        metadata,
        blob,
        "a signature of local variables",
        |decoder| {
            decoder.expect(LOCALS)?;
            let count = decoder.cursor.count()?;
            decoder.types(count, Place::Local)
        },
    )
}

pub fn decode_method_spec(metadata: &Metadata, blob: &[u8]) -> Result<Vec<Type>> {
    Decoder::run(metadata, blob, "a list of generic arguments", |decoder| {
        decoder.expect(METHOD_SPEC)?;
        let count = decoder.cursor.count()?;
        decoder.types(count, Place::Ordinary)
    })
}

pub fn decode_type_spec(metadata: &Metadata, blob: &[u8]) -> Result<Type> {
    Decoder::run(metadata, blob, "a type signature", |decoder| {
        decoder.ty(Place::Ordinary)
    })
}

impl<'a> Decoder<'a> {
    fn run<T>(
        metadata: &'a Metadata,
        blob: &'a [u8],
        what: &'static str,
        decode: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let mut decoder = Self {
            cursor: Cursor::new(blob, what),
            metadata,
            types: 0,
            depth: 0,
        };
        let value = decode(&mut decoder)?;
        if decoder.cursor.is_empty() {
            Ok(value)
        } else {
            Err(decoder.cursor.error("is longer than its content"))
        }
    }

    fn expect(&mut self, kind: u8) -> Result<()> {
        if self.cursor.u8()? == kind {
            Ok(())
        } else {
            Err(self.cursor.error("has the wrong kind"))
        }
    }

    fn types(&mut self, count: usize, place: Place) -> Result<Vec<Type>> {
        (0..count).map(|_| self.ty(place)).collect()
    }

    /// Runs `decode` one level deeper.
    fn nested<T>(&mut self, decode: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.depth == MAX_DEPTH {
            return Err(self.cursor.error("is nested too deeply"));
        }
        self.depth += 1;
        let value = decode(self);
        self.depth -= 1;
        value
    }

    fn boxed(&mut self, place: Place) -> Result<Box<Type>> {
        self.nested(|decoder| decoder.ty(place).map(Box::new))
    }

    fn name(&mut self) -> Result<Token> {
        let token = TYPE_DEF_OR_REF.decode(self.cursor.compressed()?);
        match token {
            Some(token) if token.is(Table::TypeSpec) => Err(unsupported(
                "a constructed type where a plain type name belongs",
            )),
            Some(token) if self.metadata.contains(token) => Ok(token),
            _ => Err(self.cursor.error("names a type that does not exist")),
        }
    }

    fn ty(&mut self, place: Place) -> Result<Type> {
        self.types += 1;
        if self.types > MAX_TYPES {
            return Err(self.cursor.error("contains too many types"));
        }
        Ok(match self.cursor.u8()? {
            code::VOID if place == Place::MaybeVoid => Type::Void,
            code::BOOL => Type::Bool,
            code::CHAR => Type::Char,
            code::I8 => Type::I8,
            code::U8 => Type::U8,
            code::I16 => Type::I16,
            code::U16 => Type::U16,
            code::I32 => Type::I32,
            code::U32 => Type::U32,
            code::I64 => Type::I64,
            code::U64 => Type::U64,
            code::F32 => Type::F32,
            code::F64 => Type::F64,
            code::STRING => Type::String,
            code::OBJECT => Type::Object,
            code::INT_PTR => Type::IntPtr,
            code::UINT_PTR => Type::UIntPtr,
            code::TYPED_REFERENCE => Type::TypedReference,
            code::VALUE_TYPE => Type::Value(self.name()?),
            code::CLASS => Type::Class(self.name()?),
            code::TYPE_PARAM => Type::TypeParam(self.cursor.compressed()?),
            code::METHOD_PARAM => Type::MethodParam(self.cursor.compressed()?),
            code::POINTER => Type::Pointer(self.boxed(Place::MaybeVoid)?),
            code::BY_REF => Type::ByRef(self.boxed(Place::Ordinary)?),
            code::ARRAY => Type::Array(self.boxed(Place::Ordinary)?),
            code::PINNED if place == Place::Local => Type::Pinned(self.boxed(Place::Ordinary)?),
            code::GENERIC => {
                let value_type = match self.cursor.u8()? {
                    code::VALUE_TYPE => true,
                    code::CLASS => false,
                    _ => return Err(self.cursor.error("contains an invalid generic type")),
                };
                let name = self.name()?;
                let count = self.cursor.count()?;
                if count == 0 {
                    return Err(self
                        .cursor
                        .error("contains a generic type without arguments"));
                }
                let arguments = self.nested(|decoder| decoder.types(count, Place::Ordinary))?;
                Type::Generic {
                    value_type,
                    name,
                    arguments,
                }
            }
            code::MULTI_ARRAY => {
                let element = self.boxed(Place::Ordinary)?;
                let rank = self.cursor.compressed()?;
                let sizes = self.cursor.count()?;
                let sizes = (0..sizes)
                    .map(|_| self.cursor.compressed())
                    .collect::<Result<_>>()?;
                let bounds = self.cursor.count()?;
                let lower_bounds = (0..bounds)
                    .map(|_| self.cursor.compressed_signed())
                    .collect::<Result<_>>()?;
                // The runtime allows 32 dimensions.
                if !(1..=32).contains(&rank) {
                    return Err(self.cursor.error("contains an array with an invalid rank"));
                }
                Type::MultiArray {
                    element,
                    rank,
                    sizes,
                    lower_bounds,
                }
            }
            code::FUNCTION_POINTER => Type::FunctionPointer(Box::new(self.nested(Self::method)?)),
            kind @ (code::REQUIRED_MODIFIER | code::OPTIONAL_MODIFIER) => Type::Modified {
                required: kind == code::REQUIRED_MODIFIER,
                modifier: self.name()?,
                ty: self.boxed(place)?,
            },
            code => {
                return Err(self
                    .cursor
                    .error(&format!("contains the invalid type code {code:#04x}")));
            }
        })
    }

    fn method(&mut self) -> Result<MethodSig> {
        let head = self.cursor.u8()?;
        let convention = match head & KIND {
            0 => CallingConvention::Managed,
            1 => CallingConvention::C,
            2 => CallingConvention::StdCall,
            3 => CallingConvention::ThisCall,
            4 => CallingConvention::FastCall,
            5 => CallingConvention::VarArg,
            9 => CallingConvention::Unmanaged,
            _ => return Err(self.cursor.error("has the wrong kind")),
        };
        if head & 0x80 != 0 {
            return Err(self.cursor.error("has the wrong kind"));
        }
        let generic_count = if head & GENERIC != 0 {
            self.cursor.compressed()?
        } else {
            0
        };
        let count = self.cursor.count()?;
        let ret = self.ty(Place::MaybeVoid)?;
        let mut params = Vec::new();
        let mut fixed_params = None;
        for index in 0..count {
            if self.cursor.peek() == Some(code::SENTINEL) {
                self.cursor.u8()?;
                if fixed_params.replace(index).is_some() || convention != CallingConvention::VarArg
                {
                    return Err(self.cursor.error("has a misplaced `...`"));
                }
            }
            params.push(self.ty(Place::Ordinary)?);
        }
        Ok(MethodSig {
            has_this: head & HAS_THIS != 0,
            explicit_this: head & EXPLICIT_THIS != 0,
            convention,
            generic_count,
            ret,
            params,
            fixed_params,
        })
    }
}

pub fn encode_field(ty: &Type) -> Vec<u8> {
    let mut out = vec![FIELD];
    put_type(&mut out, ty);
    out
}

pub fn encode_method(signature: &MethodSig) -> Vec<u8> {
    let mut out = Vec::new();
    put_method(&mut out, signature);
    out
}

pub fn encode_member(signature: &MemberSig) -> Vec<u8> {
    match signature {
        MemberSig::Field(ty) => encode_field(ty),
        MemberSig::Method(signature) => encode_method(signature),
    }
}

pub fn encode_property(signature: &PropertySig) -> Vec<u8> {
    let mut out = vec![PROPERTY | if signature.has_this { HAS_THIS } else { 0 }];
    put_compressed(&mut out, signature.params.len() as u32);
    put_type(&mut out, &signature.ty);
    signature
        .params
        .iter()
        .for_each(|param| put_type(&mut out, param));
    out
}

pub fn encode_locals(locals: &[Type]) -> Vec<u8> {
    encode_list(LOCALS, locals)
}

pub fn encode_method_spec(arguments: &[Type]) -> Vec<u8> {
    encode_list(METHOD_SPEC, arguments)
}

pub fn encode_type_spec(ty: &Type) -> Vec<u8> {
    let mut out = Vec::new();
    put_type(&mut out, ty);
    out
}

fn encode_list(kind: u8, types: &[Type]) -> Vec<u8> {
    let mut out = vec![kind];
    put_compressed(&mut out, types.len() as u32);
    types.iter().for_each(|ty| put_type(&mut out, ty));
    out
}

fn put_name(out: &mut Vec<u8>, token: Token) {
    let coded = TYPE_DEF_OR_REF
        .encode(token)
        .expect("signatures only name types");
    put_compressed(out, coded);
}

fn put_type(out: &mut Vec<u8>, ty: &Type) {
    let (code, inner) = match ty {
        Type::Void => (code::VOID, None),
        Type::Bool => (code::BOOL, None),
        Type::Char => (code::CHAR, None),
        Type::I8 => (code::I8, None),
        Type::U8 => (code::U8, None),
        Type::I16 => (code::I16, None),
        Type::U16 => (code::U16, None),
        Type::I32 => (code::I32, None),
        Type::U32 => (code::U32, None),
        Type::I64 => (code::I64, None),
        Type::U64 => (code::U64, None),
        Type::F32 => (code::F32, None),
        Type::F64 => (code::F64, None),
        Type::String => (code::STRING, None),
        Type::Object => (code::OBJECT, None),
        Type::IntPtr => (code::INT_PTR, None),
        Type::UIntPtr => (code::UINT_PTR, None),
        Type::TypedReference => (code::TYPED_REFERENCE, None),
        Type::Pointer(target) => (code::POINTER, Some(target)),
        Type::ByRef(target) => (code::BY_REF, Some(target)),
        Type::Array(element) => (code::ARRAY, Some(element)),
        Type::Pinned(target) => (code::PINNED, Some(target)),
        Type::Class(token) => {
            out.push(code::CLASS);
            return put_name(out, *token);
        }
        Type::Value(token) => {
            out.push(code::VALUE_TYPE);
            return put_name(out, *token);
        }
        Type::TypeParam(index) => {
            out.push(code::TYPE_PARAM);
            return put_compressed(out, *index);
        }
        Type::MethodParam(index) => {
            out.push(code::METHOD_PARAM);
            return put_compressed(out, *index);
        }
        Type::Generic {
            value_type,
            name,
            arguments,
        } => {
            out.push(code::GENERIC);
            out.push(if *value_type {
                code::VALUE_TYPE
            } else {
                code::CLASS
            });
            put_name(out, *name);
            put_compressed(out, arguments.len() as u32);
            return arguments
                .iter()
                .for_each(|argument| put_type(out, argument));
        }
        Type::MultiArray {
            element,
            rank,
            sizes,
            lower_bounds,
        } => {
            out.push(code::MULTI_ARRAY);
            put_type(out, element);
            put_compressed(out, *rank);
            put_compressed(out, sizes.len() as u32);
            sizes.iter().for_each(|&size| put_compressed(out, size));
            put_compressed(out, lower_bounds.len() as u32);
            return lower_bounds
                .iter()
                .for_each(|&bound| put_compressed_signed(out, bound));
        }
        Type::FunctionPointer(signature) => {
            out.push(code::FUNCTION_POINTER);
            return put_method(out, signature);
        }
        Type::Modified {
            required,
            modifier,
            ty,
        } => {
            out.push(if *required {
                code::REQUIRED_MODIFIER
            } else {
                code::OPTIONAL_MODIFIER
            });
            put_name(out, *modifier);
            return put_type(out, ty);
        }
    };
    out.push(code);
    if let Some(inner) = inner {
        put_type(out, inner);
    }
}

fn put_method(out: &mut Vec<u8>, signature: &MethodSig) {
    let mut head = match signature.convention {
        CallingConvention::Managed => 0,
        CallingConvention::C => 1,
        CallingConvention::StdCall => 2,
        CallingConvention::ThisCall => 3,
        CallingConvention::FastCall => 4,
        CallingConvention::VarArg => 5,
        CallingConvention::Unmanaged => 9,
    };
    if signature.has_this {
        head |= HAS_THIS;
    }
    if signature.explicit_this {
        head |= EXPLICIT_THIS;
    }
    if signature.generic_count > 0 {
        head |= GENERIC;
    }
    out.push(head);
    if signature.generic_count > 0 {
        put_compressed(out, signature.generic_count);
    }
    put_compressed(out, signature.params.len() as u32);
    put_type(out, &signature.ret);
    for (index, param) in signature.params.iter().enumerate() {
        if signature.fixed_params == Some(index) {
            out.push(code::SENTINEL);
        }
        put_type(out, param);
    }
}

/// Codes of the types a constant or attribute argument can have.
pub fn primitive_code(ty: &Type<impl Sized>) -> Option<u8> {
    Some(match ty {
        Type::Bool => code::BOOL,
        Type::Char => code::CHAR,
        Type::I8 => code::I8,
        Type::U8 => code::U8,
        Type::I16 => code::I16,
        Type::U16 => code::U16,
        Type::I32 => code::I32,
        Type::U32 => code::U32,
        Type::I64 => code::I64,
        Type::U64 => code::U64,
        Type::F32 => code::F32,
        Type::F64 => code::F64,
        _ => return None,
    })
}

pub const STRING_CODE: u8 = code::STRING;
pub const CLASS_CODE: u8 = code::CLASS;
pub const ARRAY_CODE: u8 = code::ARRAY;

/// Whether `token` can be named by a signature.
pub fn check_token(metadata: &Metadata, token: Token) -> Result<()> {
    if metadata.contains(token) {
        Ok(())
    } else {
        Err(malformed(format!("{token:?} does not exist")))
    }
}
