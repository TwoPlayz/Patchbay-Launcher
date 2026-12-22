//! A parsed assembly and convenient access to what it defines and uses.

use crate::constant::{AttributeDecoder, AttributeValues, Constant, utf16};
use crate::error::{Result, malformed, unsupported};
use crate::il::{self, Body};
use crate::metadata::Metadata;
use crate::names::TypeName;
use crate::pdb::Pdb;
use crate::pe::{DebugEntry, Directory, Pe};
use crate::schema::{ADD, GETTER, REMOVE, SETTER, StringToken, Table, Token};
use crate::signature::{self, MemberSig, MethodSig, PropertySig, Type};
use std::collections::HashMap;
use std::fmt;
use std::ops::Range;
use std::sync::Arc;

/// Types can be nested this deep. Protects against types that contain each other.
const MAX_NESTING: usize = 64;
/// All full type names together. Nesting lets a small file spell out very long names.
const MAX_NAME_TEXT: usize = 256 << 20;
/// The bodies of all methods together. Methods may share a body, so a small file can hold more code
/// than its size.
const MAX_CODE: usize = 256 << 20;

const METHOD_CODE_KIND: u16 = 0x3;
const METHOD_UNMANAGED: u16 = 0x4;
const STATIC: u16 = 0x10;

/// A .NET assembly, read from bytes that need not be trusted.
///
/// [`parse`](Self::parse) checks the structure as a whole, so walking through types and members
/// afterwards cannot fail. Signatures, code and attribute arguments are decoded on demand and
/// report their own errors.
pub struct Assembly {
    pub(crate) metadata: Metadata,
    pe: Pe,
    name: Arc<str>,
    /// By row, starting with row 1.
    type_names: Vec<TypeName>,
    type_ref_names: Vec<TypeName>,
    types_by_name: HashMap<Arc<str>, u32>,
    /// Rows of the type's properties, sorted by type.
    properties: Vec<(u32, Range<u32>)>,
    events: Vec<(u32, Range<u32>)>,
    has_native_methods: bool,
}

impl Assembly {
    pub fn parse(file: Vec<u8>) -> Result<Self> {
        let pe = Pe::parse(&file)?;
        let root = pe.range(pe.cli.metadata, "the metadata")?;
        let metadata = Metadata::parse(file, root)?;
        if let Some(table) = Table::ALL
            .iter()
            .find(|table| table.is_debug() && metadata.rows(**table) > 0)
        {
            return Err(malformed(format!(
                "table {table:?} does not belong into an assembly"
            )));
        }
        metadata.validate(Table::ALL.iter().copied().filter(|table| !table.is_debug()))?;
        if metadata.rows(Table::Module) != 1 {
            return Err(malformed("the file does not describe exactly one module"));
        }
        match metadata.rows(Table::Assembly) {
            1 => {}
            0 => return Err(unsupported("a module that is only a part of an assembly")),
            _ => return Err(malformed("the file describes several assemblies")),
        }

        let mut assembly = Self {
            name: metadata.text(Table::Assembly, 1, 7).into(),
            type_names: Vec::new(),
            type_ref_names: Vec::new(),
            types_by_name: HashMap::new(),
            properties: member_lists(&metadata, Table::PropertyMap, Table::Property)?,
            events: member_lists(&metadata, Table::EventMap, Table::Event)?,
            has_native_methods: false,
            metadata,
            pe,
        };
        assembly.name_types()?;
        assembly.check_code()?;
        Ok(assembly)
    }

    fn name_types(&mut self) -> Result<()> {
        let metadata = &self.metadata;
        let mut budget = MAX_NAME_TEXT;

        let outer_type = |row| {
            let nested = metadata.rows_of(Table::NestedClass, Token::new(Table::TypeDef, row));
            (!nested.is_empty()).then(|| metadata.value(Table::NestedClass, nested.start, 1))
        };
        let own = |_| Ok(self.name.clone());
        let types = full_names(metadata, Table::TypeDef, &mut budget, outer_type, own)?;

        let references: Vec<Arc<str>> = (1..=metadata.rows(Table::AssemblyRef))
            .map(|row| metadata.text(Table::AssemblyRef, row, 6).into())
            .collect();
        let scope = |row| metadata.token(Table::TypeRef, row, 0);
        let outer_ref = |row| {
            scope(row)
                .filter(|token| token.is(Table::TypeRef))
                .map(Token::row)
        };
        let assembly = |row| match scope(row) {
            Some(token) if token.is(Table::AssemblyRef) => Ok(references
                .get(token.row() as usize - 1)
                .cloned()
                .unwrap_or_default()),
            Some(token) if token.is(Table::Module) => Ok(self.name.clone()),
            Some(_) => Err(unsupported("an assembly made of several files")),
            None => Err(malformed("a type reference does not say where the type is")),
        };
        let type_refs = full_names(metadata, Table::TypeRef, &mut budget, outer_ref, assembly)?;

        for (row, ty) in (1..).zip(&types) {
            if self.types_by_name.insert(ty.name.clone(), row).is_some() {
                return Err(malformed(format!("the type `{ty}` is defined twice")));
            }
        }
        self.type_names = types;
        self.type_ref_names = type_refs;
        Ok(())
    }

    fn check_code(&mut self) -> Result<()> {
        let mut total = 0;
        let mut native = false;
        for method in self.methods() {
            if method.rva() == 0 {
                continue;
            }
            if method.is_native() {
                native = true;
                continue;
            }
            let size = il::decoding_size(&self.metadata, method.body_data()?)
                .map_err(|error| malformed(format!("{error} (method `{}`)", method.full_name())))?;
            total += size;
            if total > MAX_CODE {
                return Err(malformed("the methods are too long in total"));
            }
        }
        self.has_native_methods = native;
        Ok(())
    }

    /// The bytes the assembly was read from.
    pub fn file(&self) -> &[u8] {
        &self.metadata.file
    }

    /// Without `.dll`.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn version(&self) -> [u16; 4] {
        [1, 2, 3, 4].map(|column| self.metadata.value(Table::Assembly, 1, column) as u16)
    }

    /// Empty for everything but translations.
    pub fn culture(&self) -> &str {
        self.metadata.text(Table::Assembly, 1, 8)
    }

    /// Empty if the assembly has no strong name.
    pub fn public_key(&self) -> &[u8] {
        self.metadata.blob(Table::Assembly, 1, 6)
    }

    /// Identifies this build of the assembly.
    pub fn module_version_id(&self) -> Option<[u8; 16]> {
        self.metadata.guid(Table::Module, 1, 2)
    }

    /// `IMAGE_FILE_MACHINE_*`; 0x14c together with an IL-only file means "any CPU".
    pub fn machine(&self) -> u16 {
        self.pe.machine
    }

    /// `COMIMAGE_FLAGS_*` of the CLI header.
    pub fn cli_flags(&self) -> u32 {
        self.pe.cli.flags
    }

    /// Why the file contains machine code that this crate cannot look into, if it does. `None`
    /// means that everything the assembly itself does is in its IL.
    pub fn native_code(&self) -> Option<&'static str> {
        self.pe.native_code().or(self
            .has_native_methods
            .then_some("it contains methods in native code"))
    }

    pub fn row_count(&self, table: Table) -> u32 {
        self.metadata.rows(table)
    }

    /// Tokens of all rows of a table, such as every `MemberRef` to find what the code uses.
    pub fn tokens(&self, table: Table) -> impl Iterator<Item = Token> + use<> {
        (1..=self.metadata.rows(table)).map(move |row| Token::new(table, row))
    }

    /// Assemblies this one needs.
    pub fn references(&self) -> impl Iterator<Item = AssemblyRef<'_>> {
        self.tokens(Table::AssemblyRef).map(|token| {
            let row = token.row();
            let metadata = &self.metadata;
            AssemblyRef {
                token,
                name: metadata.text(Table::AssemblyRef, row, 6),
                version: [0, 1, 2, 3]
                    .map(|column| metadata.value(Table::AssemblyRef, row, column) as u16),
                culture: metadata.text(Table::AssemblyRef, row, 7),
                key: metadata.blob(Table::AssemblyRef, row, 5),
            }
        })
    }

    /// Native libraries named by P/Invoke methods.
    pub fn native_libraries(&self) -> impl Iterator<Item = &str> {
        self.tokens(Table::ModuleRef)
            .map(|token| self.metadata.text(Table::ModuleRef, token.row(), 0))
    }

    /// All types, nested ones included. The first is `<Module>`, which holds global methods and the
    /// code that runs when the assembly is loaded.
    pub fn types(&self) -> impl Iterator<Item = TypeDef<'_>> {
        (1..=self.metadata.rows(Table::TypeDef)).map(|row| TypeDef {
            assembly: self,
            row,
        })
    }

    /// The type with this full name, such as ``Ns.Outer`1+Inner``.
    pub fn find_type(&self, full_name: &str) -> Option<TypeDef<'_>> {
        self.types_by_name.get(full_name).map(|&row| TypeDef {
            assembly: self,
            row,
        })
    }

    pub fn type_def(&self, token: Token) -> Option<TypeDef<'_>> {
        self.has(token, Table::TypeDef).then(|| TypeDef {
            assembly: self,
            row: token.row(),
        })
    }

    /// All methods of all types.
    pub fn methods(&self) -> impl Iterator<Item = Method<'_>> {
        (1..=self.metadata.rows(Table::MethodDef)).map(|row| Method {
            assembly: self,
            row,
        })
    }

    pub fn method(&self, token: Token) -> Option<Method<'_>> {
        self.has(token, Table::MethodDef).then(|| Method {
            assembly: self,
            row: token.row(),
        })
    }

    pub fn field(&self, token: Token) -> Option<Field<'_>> {
        self.has(token, Table::Field).then(|| Field {
            assembly: self,
            row: token.row(),
        })
    }

    fn has(&self, token: Token, table: Table) -> bool {
        token.is(table) && self.metadata.contains(token)
    }

    /// Text of a literal in the code. Halves of surrogate pairs, which C# allows alone, are
    /// replaced by U+FFFD.
    pub fn user_string(&self, token: StringToken) -> Option<String> {
        self.metadata.user_string(token).map(utf16)
    }

    /// Name of a `TypeDef` or `TypeRef`.
    pub fn type_name(&self, token: Token) -> Option<&TypeName> {
        let names = match token.table()? {
            Table::TypeDef => &self.type_names,
            Table::TypeRef => &self.type_ref_names,
            _ => return None,
        };
        names.get((token.row() as usize).checked_sub(1)?)
    }

    /// Replaces the tokens in a type by names.
    pub fn name_type(&self, ty: &Type) -> Type<TypeName> {
        ty.map(&mut |token| self.name_of(token))
    }

    pub fn name_method(&self, signature: &MethodSig) -> MethodSig<TypeName> {
        signature.map(&mut |token| self.name_of(token))
    }

    fn name_of(&self, token: &Token) -> TypeName {
        // Decoded signatures only contain tokens that exist.
        self.type_name(*token)
            .cloned()
            .unwrap_or_else(|| TypeName::new("", "?"))
    }

    /// What a `TypeDef`, `TypeRef` or `TypeSpec` stands for. A reference does not say whether the
    /// type is a struct; then the result is `Type::Class`.
    pub fn resolve_type(&self, token: Token) -> Result<Type<TypeName>> {
        signature::check_token(&self.metadata, token)?;
        if token.is(Table::TypeSpec) {
            let blob = self.metadata.blob(Table::TypeSpec, token.row(), 0);
            return signature::decode_type_spec(&self.metadata, blob).map(|ty| self.name_type(&ty));
        }
        let name = self
            .type_name(token)
            .cloned()
            .ok_or_else(|| malformed(format!("{token:?} is used as a type")))?;
        let is_value = self.type_def(token).is_some_and(|ty| ty.is_value_type());
        Ok(if is_value {
            Type::Value(name)
        } else {
            Type::Class(name)
        })
    }

    /// What the operand of a `call`, `ldfld`, `newobj` and so on stands for: a `MethodDef`,
    /// `Field`, `MemberRef` or `MethodSpec`.
    pub fn resolve_member(&self, token: Token) -> Result<Member> {
        signature::check_token(&self.metadata, token)?;
        let metadata = &self.metadata;
        let row = token.row();
        match token.table() {
            Some(Table::MethodDef) => {
                let method = Method {
                    assembly: self,
                    row,
                };
                Ok(Member {
                    declaring: self.resolve_type(method.declaring_type().token())?,
                    name: method.name().to_owned(),
                    signature: MemberSig::Method(self.name_method(&method.signature()?)),
                    generic_arguments: Vec::new(),
                })
            }
            Some(Table::Field) => {
                let field = Field {
                    assembly: self,
                    row,
                };
                Ok(Member {
                    declaring: self.resolve_type(field.declaring_type().token())?,
                    name: field.name().to_owned(),
                    signature: MemberSig::Field(self.name_type(&field.signature()?)),
                    generic_arguments: Vec::new(),
                })
            }
            Some(Table::MemberRef) => {
                let parent = metadata
                    .token(Table::MemberRef, row, 0)
                    .ok_or_else(|| malformed("a member reference names no type"))?;
                let parent = match self.method(parent) {
                    // A call with variable arguments refers to the method itself.
                    Some(method) => method.declaring_type().token(),
                    None if parent.is(Table::ModuleRef) => {
                        return Err(unsupported("an assembly made of several files"));
                    }
                    None => parent,
                };
                let signature =
                    signature::decode_member(metadata, metadata.blob(Table::MemberRef, row, 2))?;
                Ok(Member {
                    declaring: self.resolve_type(parent)?,
                    name: metadata.text(Table::MemberRef, row, 1).to_owned(),
                    signature: signature.map(&mut |token| self.name_of(token)),
                    generic_arguments: Vec::new(),
                })
            }
            Some(Table::MethodSpec) => {
                let method = metadata
                    .token(Table::MethodSpec, row, 0)
                    .ok_or_else(|| malformed("a generic call names no method"))?;
                // At most one step deeper: the column cannot name another `MethodSpec`.
                let mut member = self.resolve_member(method)?;
                let arguments = signature::decode_method_spec(
                    metadata,
                    metadata.blob(Table::MethodSpec, row, 1),
                )?;
                match &member.signature {
                    MemberSig::Method(method)
                        if method.generic_count as usize == arguments.len() => {}
                    _ => {
                        return Err(malformed(
                            "a generic call has the wrong number of arguments",
                        ));
                    }
                }
                member.generic_arguments = arguments.iter().map(|ty| self.name_type(ty)).collect();
                Ok(member)
            }
            _ => Err(malformed(format!("{token:?} is used as a method or field"))),
        }
    }

    /// Signature of a `calli`, given its `StandAloneSig`.
    pub fn resolve_call_site(&self, token: Token) -> Result<MethodSig<TypeName>> {
        signature::check_token(&self.metadata, token)?;
        if !token.is(Table::StandAloneSig) {
            return Err(malformed(format!("{token:?} is used as a signature")));
        }
        let blob = self.metadata.blob(Table::StandAloneSig, token.row(), 0);
        signature::decode_method(&self.metadata, blob).map(|signature| self.name_method(&signature))
    }

    /// Custom attributes on anything; use [`Token::ASSEMBLY`] and [`Token::MODULE`] for those on
    /// the whole assembly.
    pub fn attributes(&self, token: Token) -> impl Iterator<Item = Attribute<'_>> {
        let rows = self.metadata.rows_of(Table::CustomAttribute, token);
        rows.map(|row| Attribute {
            assembly: self,
            row,
        })
    }

    /// Generic parameters of a type (including those of the types around it) or method.
    pub fn generic_params(&self, token: Token) -> impl Iterator<Item = GenericParam<'_>> {
        let metadata = &self.metadata;
        metadata.rows_of(Table::GenericParam, token).map(|row| {
            let own = Token::new(Table::GenericParam, row);
            GenericParam {
                token: own,
                index: metadata.value(Table::GenericParam, row, 0) as u16,
                flags: metadata.value(Table::GenericParam, row, 1) as u16,
                name: metadata.text(Table::GenericParam, row, 3),
                constraints: metadata
                    .rows_of(Table::GenericParamConstraint, own)
                    .filter_map(|row| metadata.token(Table::GenericParamConstraint, row, 1))
                    .collect(),
            }
        })
    }

    fn constant(&self, token: Token) -> Result<Option<Constant>> {
        let rows = self.metadata.rows_of(Table::Constant, token);
        if rows.is_empty() {
            return Ok(None);
        }
        let code = self.metadata.value(Table::Constant, rows.start, 0) as u8;
        Constant::decode(code, self.metadata.blob(Table::Constant, rows.start, 2)).map(Some)
    }

    /// Files embedded in the assembly.
    pub fn resources(&self) -> impl Iterator<Item = Resource<'_>> {
        (1..=self.metadata.rows(Table::ManifestResource)).map(|row| Resource {
            assembly: self,
            row,
        })
    }

    /// Identifies the PDB that belongs to this assembly, compare with [`Pdb::id`].
    pub fn pdb_id(&self) -> Result<Option<[u8; 20]>> {
        Ok(self
            .pe
            .debug_entries(self.file())?
            .into_iter()
            .find_map(|entry| match entry {
                DebugEntry::CodeView { guid, stamp, .. } => {
                    let mut id = [0; 20];
                    id.iter_mut()
                        .zip(guid.into_iter().chain(stamp.to_le_bytes()))
                        .for_each(|(to, from)| *to = from);
                    Some(id)
                }
                DebugEntry::EmbeddedPdb { .. } => None,
            }))
    }

    /// Where the compiler wrote the PDB, as text from the file. Not a path to rely on.
    pub fn pdb_path(&self) -> Result<Option<String>> {
        Ok(self
            .pe
            .debug_entries(self.file())?
            .into_iter()
            .find_map(|entry| match entry {
                DebugEntry::CodeView { path, .. } => Some(path),
                DebugEntry::EmbeddedPdb { .. } => None,
            }))
    }

    /// The PDB inside the DLL, if it was built with `DebugType=embedded`.
    pub fn embedded_pdb(&self) -> Result<Option<Pdb>> {
        for entry in self.pe.debug_entries(self.file())? {
            if let DebugEntry::EmbeddedPdb { data } = entry {
                return Pdb::parse_embedded(self.file().get(data).unwrap_or_default()).map(Some);
            }
        }
        Ok(None)
    }
}

impl fmt::Debug for Assembly {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Assembly").field(&self.name).finish()
    }
}

/// Rows of the properties or events of each type, sorted by type.
fn member_lists(metadata: &Metadata, map: Table, target: Table) -> Result<Vec<(u32, Range<u32>)>> {
    let mut lists: Vec<_> = (1..=metadata.rows(map))
        .map(|row| {
            (
                metadata.value(map, row, 0),
                metadata.list(map, row, 1, target),
            )
        })
        .collect();
    lists.sort_by_key(|(ty, _)| *ty);
    let twice = lists
        .iter()
        .zip(lists.iter().skip(1))
        .any(|((a, _), (b, _))| a == b);
    if twice {
        return Err(malformed(format!("table {map:?} names a type twice")));
    }
    if lists.is_empty() && metadata.rows(target) > 0 {
        return Err(malformed(format!(
            "table {target:?} contains rows that belong to no type"
        )));
    }
    Ok(lists)
}

/// Full names of all rows of `TypeDef` or `TypeRef`, whose name is in column 1 and namespace in
/// column 2.
fn full_names(
    metadata: &Metadata,
    table: Table,
    budget: &mut usize,
    outer: impl Fn(u32) -> Option<u32>,
    assembly: impl Fn(u32) -> Result<Arc<str>>,
) -> Result<Vec<TypeName>> {
    // With the number of types around each.
    let mut names: Vec<Option<(TypeName, usize)>> = vec![None; metadata.rows(table) as usize];
    let slot = |row: u32| row as usize - 1;
    let too_deep = || malformed("types are nested too deeply");
    let mut pending = Vec::new();
    for row in 1..=metadata.rows(table) {
        // From the inside out, up to a type whose name is known or that is not nested.
        let mut next = Some(row);
        while let Some(row) = next.filter(|&row| names.get(slot(row)).is_some_and(Option::is_none))
        {
            if pending.len() > MAX_NESTING {
                return Err(too_deep());
            }
            pending.push(row);
            next = outer(row);
        }
        let mut around = next.and_then(|row| names.get(slot(row)).cloned().flatten());
        while let Some(row) = pending.pop() {
            let name = metadata.text(table, row, 1);
            let namespace = metadata.text(table, row, 2);
            let (ty, depth) = match around {
                Some((
                    TypeName {
                        assembly,
                        name: around,
                    },
                    depth,
                )) => (
                    TypeName {
                        assembly,
                        name: format!("{around}+{name}").into(),
                    },
                    depth + 1,
                ),
                None if namespace.is_empty() => (
                    TypeName {
                        assembly: assembly(row)?,
                        name: name.into(),
                    },
                    0,
                ),
                None => (
                    TypeName {
                        assembly: assembly(row)?,
                        name: format!("{namespace}.{name}").into(),
                    },
                    0,
                ),
            };
            if depth > MAX_NESTING {
                return Err(too_deep());
            }
            *budget = budget
                .checked_sub(ty.name.len())
                .ok_or_else(|| malformed("the type names are too long in total"))?;
            if let Some(slot) = names.get_mut(slot(row)) {
                *slot = Some((ty.clone(), depth));
            }
            around = Some((ty, depth));
        }
    }
    Ok(names.into_iter().flatten().map(|(ty, _)| ty).collect())
}
/// A resolved reference to a method or field.
#[derive(Debug, Clone, PartialEq)]
pub struct Member {
    /// With arguments if the type is generic. An array for the methods of `T[,]`.
    pub declaring: Type<TypeName>,
    pub name: String,
    /// As declared: type parameters are not replaced by the arguments of `declaring`.
    pub signature: MemberSig<TypeName>,
    /// Of a call of a generic method.
    pub generic_arguments: Vec<Type<TypeName>>,
}

impl Member {
    /// The class or struct without generic arguments; `None` for the methods of arrays.
    pub fn declaring_name(&self) -> Option<&TypeName> {
        self.declaring.name()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssemblyRef<'a> {
    pub token: Token,
    pub name: &'a str,
    pub version: [u16; 4],
    pub culture: &'a str,
    /// The public key or its token; may be empty.
    pub key: &'a [u8],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenericParam<'a> {
    pub token: Token,
    pub index: u16,
    /// ECMA-335 `GenericParamAttributes`.
    pub flags: u16,
    pub name: &'a str,
    /// Types for [`Assembly::resolve_type`].
    pub constraints: Vec<Token>,
}

#[derive(Clone, Copy)]
pub struct TypeDef<'a> {
    assembly: &'a Assembly,
    row: u32,
}

impl<'a> TypeDef<'a> {
    pub fn token(&self) -> Token {
        Token::new(Table::TypeDef, self.row)
    }

    /// ``Ns.Outer`1+Inner``
    pub fn full_name(&self) -> &'a str {
        self.assembly
            .type_name(self.token())
            .map_or("", |ty| &ty.name)
    }

    /// Only the last part, such as `Inner`.
    pub fn name(&self) -> &'a str {
        self.assembly.metadata.text(Table::TypeDef, self.row, 1)
    }

    pub fn namespace(&self) -> &'a str {
        self.assembly.metadata.text(Table::TypeDef, self.row, 2)
    }

    /// ECMA-335 `TypeAttributes`.
    pub fn flags(&self) -> u32 {
        self.assembly.metadata.value(Table::TypeDef, self.row, 0)
    }

    /// Base type; `None` for interfaces, `System.Object` and `<Module>`.
    pub fn base(&self) -> Option<Token> {
        self.assembly.metadata.token(Table::TypeDef, self.row, 3)
    }

    fn extends(&self, name: &str) -> bool {
        self.base()
            .and_then(|token| self.assembly.type_name(token))
            .is_some_and(|base| &*base.name == name)
    }

    pub fn is_enum(&self) -> bool {
        self.extends("System.Enum")
    }

    /// Struct or enum.
    pub fn is_value_type(&self) -> bool {
        self.is_enum() || (self.extends("System.ValueType") && self.full_name() != "System.Enum")
    }

    /// The number type behind an enum.
    pub fn enum_type(&self) -> Option<Type<TypeName>> {
        let value = self
            .is_enum()
            .then(|| self.fields().find(|field| !field.is_static()))??;
        value
            .signature()
            .ok()
            .map(|ty| self.assembly.name_type(&ty))
    }

    /// The type around a nested type.
    pub fn declaring_type(&self) -> Option<Self> {
        let metadata = &self.assembly.metadata;
        let rows = metadata.rows_of(Table::NestedClass, self.token());
        (!rows.is_empty()).then(|| Self {
            assembly: self.assembly,
            row: metadata.value(Table::NestedClass, rows.start, 1),
        })
    }

    pub fn interfaces(&self) -> impl Iterator<Item = Token> + use<'a> {
        let metadata = &self.assembly.metadata;
        metadata
            .rows_of(Table::InterfaceImpl, self.token())
            .filter_map(|row| metadata.token(Table::InterfaceImpl, row, 1))
    }

    /// Alignment and size in bytes, if given explicitly.
    pub fn layout(&self) -> Option<(u16, u32)> {
        let metadata = &self.assembly.metadata;
        let rows = metadata.rows_of(Table::ClassLayout, self.token());
        let value = |column| metadata.value(Table::ClassLayout, rows.start, column);
        (!rows.is_empty()).then(|| (value(0) as u16, value(1)))
    }

    pub fn fields(&self) -> impl Iterator<Item = Field<'a>> + use<'a> {
        let assembly = self.assembly;
        let rows = assembly
            .metadata
            .list(Table::TypeDef, self.row, 4, Table::Field);
        rows.map(move |row| Field { assembly, row })
    }

    pub fn methods(&self) -> impl Iterator<Item = Method<'a>> + use<'a> {
        let assembly = self.assembly;
        let rows = assembly
            .metadata
            .list(Table::TypeDef, self.row, 5, Table::MethodDef);
        rows.map(move |row| Method { assembly, row })
    }

    pub fn properties(&self) -> impl Iterator<Item = Property<'a>> + use<'a> {
        let assembly = self.assembly;
        list_of(&assembly.properties, self.row).map(move |row| Property { assembly, row })
    }

    pub fn events(&self) -> impl Iterator<Item = Event<'a>> + use<'a> {
        let assembly = self.assembly;
        list_of(&assembly.events, self.row).map(move |row| Event { assembly, row })
    }

    pub fn generic_params(&self) -> impl Iterator<Item = GenericParam<'a>> + use<'a> {
        self.assembly.generic_params(self.token())
    }

    pub fn attributes(&self) -> impl Iterator<Item = Attribute<'a>> + use<'a> {
        self.assembly.attributes(self.token())
    }

    /// Methods that implement a virtual method of another name: the body, then what it overrides.
    pub fn overrides(&self) -> impl Iterator<Item = (Token, Token)> + use<'a> {
        let metadata = &self.assembly.metadata;
        metadata
            .rows_of(Table::MethodImpl, self.token())
            .filter_map(|row| {
                let column = |column| metadata.token(Table::MethodImpl, row, column);
                Some((column(1)?, column(2)?))
            })
    }
}

fn list_of(lists: &[(u32, Range<u32>)], ty: u32) -> Range<u32> {
    let found = lists.binary_search_by_key(&ty, |(ty, _)| *ty).ok();
    found
        .and_then(|index| lists.get(index))
        .map_or(0..0, |(_, rows)| rows.clone())
}

#[derive(Clone, Copy)]
pub struct Field<'a> {
    assembly: &'a Assembly,
    row: u32,
}

impl<'a> Field<'a> {
    pub fn token(&self) -> Token {
        Token::new(Table::Field, self.row)
    }

    pub fn name(&self) -> &'a str {
        self.assembly.metadata.text(Table::Field, self.row, 1)
    }

    /// ECMA-335 `FieldAttributes`.
    pub fn flags(&self) -> u16 {
        self.assembly.metadata.value(Table::Field, self.row, 0) as u16
    }

    pub fn is_static(&self) -> bool {
        self.flags() & STATIC != 0
    }

    pub fn declaring_type(&self) -> TypeDef<'a> {
        let row = self
            .assembly
            .metadata
            .list_owner(Table::TypeDef, 4, self.row);
        TypeDef {
            assembly: self.assembly,
            row,
        }
    }

    pub fn signature(&self) -> Result<Type> {
        let metadata = &self.assembly.metadata;
        signature::decode_field(metadata, metadata.blob(Table::Field, self.row, 2))
    }

    /// Value of a `const` field or enum member.
    pub fn constant(&self) -> Result<Option<Constant>> {
        self.assembly.constant(self.token())
    }

    /// Position in a struct with explicit layout.
    pub fn offset(&self) -> Option<u32> {
        let metadata = &self.assembly.metadata;
        let rows = metadata.rows_of(Table::FieldLayout, self.token());
        (!rows.is_empty()).then(|| metadata.value(Table::FieldLayout, rows.start, 0))
    }

    pub fn attributes(&self) -> impl Iterator<Item = Attribute<'a>> + use<'a> {
        self.assembly.attributes(self.token())
    }
}

#[derive(Clone, Copy)]
pub struct Method<'a> {
    assembly: &'a Assembly,
    row: u32,
}

impl<'a> Method<'a> {
    pub fn token(&self) -> Token {
        Token::new(Table::MethodDef, self.row)
    }

    pub fn name(&self) -> &'a str {
        self.assembly.metadata.text(Table::MethodDef, self.row, 3)
    }

    /// `Ns.Type.Method`, for messages.
    pub fn full_name(&self) -> String {
        format!("{}.{}", self.declaring_type().full_name(), self.name())
    }

    /// ECMA-335 `MethodAttributes`.
    pub fn flags(&self) -> u16 {
        self.assembly.metadata.value(Table::MethodDef, self.row, 2) as u16
    }

    /// ECMA-335 `MethodImplAttributes`.
    pub fn impl_flags(&self) -> u16 {
        self.assembly.metadata.value(Table::MethodDef, self.row, 1) as u16
    }

    pub fn is_static(&self) -> bool {
        self.flags() & STATIC != 0
    }

    pub fn declaring_type(&self) -> TypeDef<'a> {
        let row = self
            .assembly
            .metadata
            .list_owner(Table::TypeDef, 5, self.row);
        TypeDef {
            assembly: self.assembly,
            row,
        }
    }

    pub fn signature(&self) -> Result<MethodSig> {
        let metadata = &self.assembly.metadata;
        signature::decode_method(metadata, metadata.blob(Table::MethodDef, self.row, 4))
    }

    /// Named parameters. A parameter without name, flags or default may be missing here; the
    /// signature is what counts.
    pub fn params(&self) -> impl Iterator<Item = Param<'a>> + use<'a> {
        let assembly = self.assembly;
        let rows = assembly
            .metadata
            .list(Table::MethodDef, self.row, 5, Table::Param);
        rows.map(move |row| Param { assembly, row })
    }

    fn rva(&self) -> u32 {
        self.assembly.metadata.value(Table::MethodDef, self.row, 0)
    }

    fn is_native(&self) -> bool {
        self.impl_flags() & (METHOD_CODE_KIND | METHOD_UNMANAGED) != 0
    }

    fn body_data(&self) -> Result<&'a [u8]> {
        let assembly = self.assembly;
        let range = assembly.pe.range_from(self.rva(), "a method body")?;
        let data = assembly.file().get(range).unwrap_or_default();
        if data.first().is_some_and(|first| first & 3 == 3) && !self.rva().is_multiple_of(4) {
            return Err(malformed("a method body is not aligned"));
        }
        Ok(data)
    }

    /// `None` for abstract, P/Invoke and runtime-provided methods.
    pub fn body(&self) -> Result<Option<Body>> {
        if self.rva() == 0 || self.is_native() {
            return Ok(None);
        }
        il::decode(&self.assembly.metadata, self.body_data()?).map(Some)
    }

    /// The native function behind a `[DllImport]` method.
    pub fn pinvoke(&self) -> Option<PInvoke<'a>> {
        let metadata = &self.assembly.metadata;
        let rows = metadata.rows_of(Table::ImplMap, self.token());
        if rows.is_empty() {
            return None;
        }
        let row = rows.start;
        Some(PInvoke {
            flags: metadata.value(Table::ImplMap, row, 0) as u16,
            entry_point: metadata.text(Table::ImplMap, row, 2),
            library: metadata.text(Table::ModuleRef, metadata.value(Table::ImplMap, row, 3), 0),
        })
    }

    pub fn generic_params(&self) -> impl Iterator<Item = GenericParam<'a>> + use<'a> {
        self.assembly.generic_params(self.token())
    }

    pub fn attributes(&self) -> impl Iterator<Item = Attribute<'a>> + use<'a> {
        self.assembly.attributes(self.token())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PInvoke<'a> {
    pub library: &'a str,
    pub entry_point: &'a str,
    /// ECMA-335 `PInvokeAttributes`.
    pub flags: u16,
}

#[derive(Clone, Copy)]
pub struct Param<'a> {
    assembly: &'a Assembly,
    row: u32,
}

impl<'a> Param<'a> {
    pub fn token(&self) -> Token {
        Token::new(Table::Param, self.row)
    }

    /// From 1; 0 stands for the return value.
    pub fn sequence(&self) -> u16 {
        self.assembly.metadata.value(Table::Param, self.row, 1) as u16
    }

    pub fn name(&self) -> &'a str {
        self.assembly.metadata.text(Table::Param, self.row, 2)
    }

    /// ECMA-335 `ParamAttributes`.
    pub fn flags(&self) -> u16 {
        self.assembly.metadata.value(Table::Param, self.row, 0) as u16
    }

    pub fn default(&self) -> Result<Option<Constant>> {
        self.assembly.constant(self.token())
    }

    pub fn attributes(&self) -> impl Iterator<Item = Attribute<'a>> + use<'a> {
        self.assembly.attributes(self.token())
    }
}

impl Assembly {
    /// The method that plays this role for a property or event.
    fn accessor(&self, owner: Token, role: u32) -> Option<Method<'_>> {
        self.metadata
            .rows_of(Table::MethodSemantics, owner)
            .find(|&row| self.metadata.value(Table::MethodSemantics, row, 0) & role != 0)
            .map(|row| Method {
                assembly: self,
                row: self.metadata.value(Table::MethodSemantics, row, 1),
            })
    }
}

#[derive(Clone, Copy)]
pub struct Property<'a> {
    assembly: &'a Assembly,
    row: u32,
}

impl<'a> Property<'a> {
    pub fn token(&self) -> Token {
        Token::new(Table::Property, self.row)
    }

    pub fn name(&self) -> &'a str {
        self.assembly.metadata.text(Table::Property, self.row, 1)
    }

    /// ECMA-335 `PropertyAttributes`.
    pub fn flags(&self) -> u16 {
        self.assembly.metadata.value(Table::Property, self.row, 0) as u16
    }

    pub fn signature(&self) -> Result<PropertySig> {
        let metadata = &self.assembly.metadata;
        signature::decode_property(metadata, metadata.blob(Table::Property, self.row, 2))
    }

    pub fn getter(&self) -> Option<Method<'a>> {
        self.assembly.accessor(self.token(), GETTER)
    }

    pub fn setter(&self) -> Option<Method<'a>> {
        self.assembly.accessor(self.token(), SETTER)
    }

    pub fn attributes(&self) -> impl Iterator<Item = Attribute<'a>> + use<'a> {
        self.assembly.attributes(self.token())
    }
}

#[derive(Clone, Copy)]
pub struct Event<'a> {
    assembly: &'a Assembly,
    row: u32,
}

impl<'a> Event<'a> {
    pub fn token(&self) -> Token {
        Token::new(Table::Event, self.row)
    }

    pub fn name(&self) -> &'a str {
        self.assembly.metadata.text(Table::Event, self.row, 1)
    }

    /// The delegate, for [`Assembly::resolve_type`].
    pub fn ty(&self) -> Option<Token> {
        self.assembly.metadata.token(Table::Event, self.row, 2)
    }

    pub fn add(&self) -> Option<Method<'a>> {
        self.assembly.accessor(self.token(), ADD)
    }

    pub fn remove(&self) -> Option<Method<'a>> {
        self.assembly.accessor(self.token(), REMOVE)
    }

    pub fn attributes(&self) -> impl Iterator<Item = Attribute<'a>> + use<'a> {
        self.assembly.attributes(self.token())
    }
}

#[derive(Clone, Copy)]
pub struct Attribute<'a> {
    assembly: &'a Assembly,
    row: u32,
}

impl Attribute<'_> {
    /// `MethodDef` or `MemberRef`.
    pub fn constructor(&self) -> Result<Member> {
        self.assembly
            .metadata
            .token(Table::CustomAttribute, self.row, 1)
            .ok_or_else(|| malformed("an attribute names no constructor"))
            .and_then(|token| self.assembly.resolve_member(token))
    }

    /// Full type name such as `System.ObsoleteAttribute`.
    pub fn type_name(&self) -> Result<TypeName> {
        let constructor = self.constructor()?;
        constructor
            .declaring_name()
            .cloned()
            .ok_or_else(|| malformed("an attribute has no type"))
    }

    /// The arguments. How many bytes an enum takes is only known for enums of this assembly;
    /// others are taken for `int`, and an attribute that then does not add up is an error. Use
    /// [`values_with`](Self::values_with) to look them up.
    pub fn values(&self) -> Result<AttributeValues> {
        self.values_with(&|_| None)
    }

    /// Like [`values`](Self::values), with a function that knows the number type of enums from
    /// other assemblies.
    pub fn values_with(
        &self,
        enum_type: &dyn Fn(&TypeName) -> Option<Type<TypeName>>,
    ) -> Result<AttributeValues> {
        let MemberSig::Method(constructor) = self.constructor()?.signature else {
            return Err(malformed("an attribute names a field as its constructor"));
        };
        let own_first = |ty: &TypeName| {
            let own = ty.assembly.is_empty() || ty.assembly == self.assembly.name;
            own.then(|| self.assembly.find_type(&ty.name)?.enum_type())
                .flatten()
                .or_else(|| enum_type(ty))
        };
        let blob = self
            .assembly
            .metadata
            .blob(Table::CustomAttribute, self.row, 2);
        AttributeDecoder::decode(blob, &constructor.params, &own_first)
    }
}

#[derive(Clone, Copy)]
pub struct Resource<'a> {
    assembly: &'a Assembly,
    row: u32,
}

impl<'a> Resource<'a> {
    pub fn name(&self) -> &'a str {
        self.assembly
            .metadata
            .text(Table::ManifestResource, self.row, 2)
    }

    /// `None` if the resource lies in another file.
    pub fn data(&self) -> Result<Option<&'a [u8]>> {
        const WHAT: &str = "an embedded resource";
        let metadata = &self.assembly.metadata;
        if metadata
            .token(Table::ManifestResource, self.row, 3)
            .is_some()
        {
            return Ok(None);
        }
        let pe = &self.assembly.pe;
        let all: Directory = pe.cli.resources;
        let all = self
            .assembly
            .file()
            .get(pe.range(all, WHAT)?)
            .unwrap_or_default();
        let offset = metadata.value(Table::ManifestResource, self.row, 0) as usize;
        let mut cursor = crate::bytes::Cursor::at(all, offset, WHAT);
        let size = cursor.u32()? as usize;
        cursor.bytes(size).map(Some)
    }
}
