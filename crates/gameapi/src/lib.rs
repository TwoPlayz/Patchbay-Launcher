//! Index of every type, method and field in one build of the game.
//!
//! The loader writes it from inside the game (index mode), where IL2CPP itself reports what
//! exists. Three things are built on it: the C# bindings mods compile against, the checker that
//! tells an author or player what a mod needs and the game does not have, and the validation of
//! patch targets.
//!
//! An index holds names, signatures and layout only, never code or assets from the game.

mod file;
mod lookup;

pub use file::ReadError;
pub use lookup::{Lookup, TypeName};

use serde::{Deserialize, Serialize};

/// Index into [`GameApi::strings`].
pub type StrId = u32;
/// Index into [`GameApi::types`].
pub type TypeId = u32;
/// Index into [`GameApi::signatures`].
pub type SigId = u32;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameApi {
    pub build: Build,
    pub strings: Vec<String>,
    /// Every distinct type used in a signature. Entries only refer to earlier entries.
    pub signatures: Vec<TypeSig>,
    /// In the order IL2CPP lists them.
    pub assemblies: Vec<Assembly>,
    /// Grouped by assembly, in the order IL2CPP lists them. Nested types often come before the type
    /// around them.
    pub types: Vec<TypeDef>,
}

/// Identifies the build. Two builds are the same only if both hashes are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Build {
    /// Lower-case hexadecimal SHA-256 of `GameAssembly.dll`.
    pub game_assembly: String,
    /// Lower-case hexadecimal SHA-256 of `global-metadata.dat`.
    pub metadata: String,
    /// Such as `6000.3.19f1`.
    pub unity: String,
}

impl Build {
    /// Short name used for folders and in the registry.
    pub fn id(&self) -> String {
        format!("{}-{}", &self.game_assembly[..12], &self.metadata[..12])
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assembly {
    /// Without `.dll`.
    pub name: StrId,
    pub first_type: TypeId,
    pub type_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TypeSig {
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
    /// A class, struct, enum, interface or delegate that is not generic, or a generic definition.
    Named(TypeId),
    /// A generic type with its arguments.
    Generic(TypeId, Vec<SigId>),
    /// `T[]`
    Array(SigId),
    /// `T[,]` and higher.
    MultiArray(SigId, u8),
    Pointer(SigId),
    /// `ref`, `in` and `out`; see [`Param::flags`].
    ByRef(SigId),
    /// The n-th generic parameter of the declaring type.
    TypeParam(u16),
    /// The n-th generic parameter of the method.
    MethodParam(u16),
    FunctionPointer,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TypeDef {
    pub assembly: u32,
    /// Position in `il2cpp_image_get_class`.
    pub index: u32,
    /// Empty for nested types, as in metadata.
    pub namespace: StrId,
    /// Metadata name: ``List`1``, `<Start>d__192`.
    pub name: StrId,
    pub declaring: Option<TypeId>,
    pub parent: Option<SigId>,
    pub interfaces: Vec<SigId>,
    /// ECMA-335 `TypeAttributes`.
    pub flags: u32,
    pub kind: TypeKind,
    /// Names of the generic parameters, including those inherited from the declaring type.
    pub generics: Vec<StrId>,
    /// For structs and enums: bytes of the value itself. Zero for everything else and for generic
    /// definitions, whose size depends on the arguments.
    pub size: u32,
    /// Position in this list = position in `il2cpp_class_get_fields`.
    pub fields: Vec<FieldDef>,
    /// Position in this list = position in `il2cpp_class_get_methods`.
    pub methods: Vec<MethodDef>,
    pub properties: Vec<PropertyDef>,
    pub events: Vec<EventDef>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TypeKind {
    Class,
    Struct,
    Enum,
    Interface,
    Delegate,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldDef {
    pub name: StrId,
    pub ty: SigId,
    /// ECMA-335 `FieldAttributes`.
    pub flags: u16,
    /// Bytes from the start of the object, or for structs from the start of the value (the object
    /// header is already subtracted). For static fields the offset in the static area. -1 for
    /// literals, thread statics and generic definitions.
    pub offset: i32,
    /// Value of a constant or enum member.
    pub constant: Option<Constant>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Constant {
    /// `sbyte`, `short`, `int`, `long` and enums based on them.
    Int(i64),
    /// `byte`, `ushort`, `uint`, `ulong`, enums based on them, `char` and `bool` (0 or 1).
    UInt(u64),
    /// `float` and `double`.
    Float(f64),
    /// Half surrogate pairs, which UTF-8 cannot express, are replaced by U+FFFD.
    Text(StrId),
    /// The only constant that other reference types can have.
    Null,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MethodDef {
    pub name: StrId,
    pub params: Vec<Param>,
    pub ret: SigId,
    /// ECMA-335 `MethodAttributes`.
    pub flags: u16,
    /// ECMA-335 `MethodImplAttributes`.
    pub impl_flags: u16,
    /// Names of the method's own generic parameters.
    pub generics: Vec<StrId>,
    /// Offset of the code in `GameAssembly.dll`. Zero if there is none: abstract, stripped, or a
    /// generic definition.
    pub rva: u32,
    /// How many methods of the whole game have this address, itself included. The compiler merges
    /// identical functions; hooking a shared address would hit all of them. Counts plain methods
    /// and every compiled instantiation of generic code. Zero if `rva` is zero.
    pub sharers: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Param {
    /// Empty if the metadata has no name, as for some parameters the C# compiler added.
    pub name: StrId,
    pub ty: SigId,
    /// ECMA-335 `ParamAttributes`: 1 is `in`, 2 is `out`, 16 is optional.
    pub flags: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PropertyDef {
    pub name: StrId,
    /// Position in [`TypeDef::methods`].
    pub getter: Option<u32>,
    pub setter: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventDef {
    pub name: StrId,
    pub add: Option<u32>,
    pub remove: Option<u32>,
}

/// ECMA-335 attribute bits used throughout the workspace.
pub mod flags {
    pub const TYPE_ABSTRACT: u32 = 0x80;
    pub const TYPE_SEALED: u32 = 0x100;
    pub const MEMBER_ACCESS: u16 = 0x7;
    pub const STATIC: u16 = 0x10;
    pub const FIELD_INIT_ONLY: u16 = 0x20;
    pub const FIELD_LITERAL: u16 = 0x40;
    pub const METHOD_VIRTUAL: u16 = 0x40;
    pub const METHOD_ABSTRACT: u16 = 0x400;
    pub const PARAM_IN: u16 = 1;
    pub const PARAM_OUT: u16 = 2;
}

impl MethodDef {
    pub fn is_static(&self) -> bool {
        self.flags & flags::STATIC != 0
    }

    pub fn is_virtual(&self) -> bool {
        self.flags & flags::METHOD_VIRTUAL != 0
    }
}

impl FieldDef {
    pub fn is_static(&self) -> bool {
        self.flags & flags::STATIC != 0
    }

    pub fn is_literal(&self) -> bool {
        self.flags & flags::FIELD_LITERAL != 0
    }
}
