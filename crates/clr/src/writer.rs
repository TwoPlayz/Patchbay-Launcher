//! Creates .NET assemblies.

use crate::bytes::{MAX_COMPRESSED, put_compressed};
use crate::code::Code;
use crate::constant::{Constant, NamedValue, Value, encode_attribute};
use crate::schema::{
    ADD, CUSTOM_ATTRIBUTE_TYPE, Coded, Column, GETTER, HAS_CONSTANT, HAS_CUSTOM_ATTRIBUTE,
    HAS_SEMANTICS, MAX_ROWS, MEMBER_REF_PARENT, METHOD_DEF_OR_REF, REMOVE, RESOLUTION_SCOPE,
    SETTER, Sizes, StringToken, TABLE_COUNT, TYPE_DEF_OR_REF, TYPE_OR_METHOD_DEF, Table, Token,
};
use crate::signature::{self, MemberSig, MethodSig, PropertySig, Type};
use std::collections::{HashMap, HashSet};
use std::fmt;

/// The runtime cannot load types with longer names, and C# refuses all longer names.
const MAX_NAME: usize = 1023;

/// What cannot be written, such as a name with a zero character.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteError(String);

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the assembly cannot be written: {}", self.0)
    }
}

impl std::error::Error for WriteError {}

/// Collects definitions and writes them as one DLL.
///
/// Types must be defined before their members, the type around a nested type before it. Apart
/// from that the order is free: members can be added to any type at any time, and code can use
/// methods whose body comes later. Tokens are valid inside this builder; those of fields, methods,
/// parameters, properties and events may differ from the ones in the finished file.
///
/// Nothing fails while building. The first thing that cannot be written is remembered and
/// reported by [`finish`](Self::finish). The same input always gives the same bytes.
pub struct AssemblyBuilder {
    tables: [Vec<u32>; TABLE_COUNT],
    strings: Heap,
    blobs: Heap,
    user_strings: Heap,
    /// Token of rows that are written once however often they are asked for, by content.
    known: HashMap<(Table, [u32; 3]), Token>,
    type_names: HashSet<(u32, u32, u32)>,
    /// The type (for parameters the method) each row belongs to.
    owners: HashMap<Table, Vec<u32>>,
    generic_counts: HashMap<Token, u32>,
    bodies: Vec<u8>,
    /// Where `bodies` contains tokens of own fields and methods.
    member_tokens: Vec<u32>,
    problem: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct TypeDefinition<'a> {
    /// Empty for nested types.
    pub namespace: &'a str,
    pub name: &'a str,
    /// ECMA-335 `TypeAttributes`.
    pub flags: u32,
    /// `TypeDef`, `TypeRef` or `TypeSpec`; can also be set later with
    /// [`AssemblyBuilder::set_base`].
    pub base: Option<Token>,
    pub enclosing: Option<Token>,
}

#[derive(Debug, Clone)]
pub struct MethodDefinition<'a> {
    pub name: &'a str,
    /// ECMA-335 `MethodAttributes`.
    pub flags: u16,
    /// ECMA-335 `MethodImplAttributes`.
    pub impl_flags: u16,
    pub signature: &'a MethodSig,
    /// Names and flags of the parameters, in order.
    pub params: &'a [ParamDefinition<'a>],
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ParamDefinition<'a> {
    pub name: &'a str,
    /// ECMA-335 `ParamAttributes`.
    pub flags: u16,
}

/// Offsets of entries that were already added, by content.
struct Heap {
    bytes: Vec<u8>,
    offsets: HashMap<Box<[u8]>, u32>,
}

impl Heap {
    fn new() -> Self {
        Self {
            bytes: vec![0],
            offsets: HashMap::from([(Box::default(), 0)]),
        }
    }

    fn intern(&mut self, content: &[u8], put: impl FnOnce(&mut Vec<u8>, &[u8])) -> u32 {
        if let Some(&offset) = self.offsets.get(content) {
            return offset;
        }
        let offset = self.bytes.len() as u32;
        put(&mut self.bytes, content);
        self.offsets.insert(content.into(), offset);
        offset
    }
}

fn put_sized(out: &mut Vec<u8>, content: &[u8]) {
    put_compressed(out, content.len() as u32);
    out.extend(content);
}

impl AssemblyBuilder {
    /// `name` is the assembly's name without `.dll`.
    pub fn new(name: &str, version: [u16; 4]) -> Self {
        let mut builder = Self {
            tables: [const { Vec::new() }; TABLE_COUNT],
            strings: Heap::new(),
            blobs: Heap::new(),
            user_strings: Heap::new(),
            known: HashMap::new(),
            type_names: HashSet::new(),
            owners: HashMap::new(),
            generic_counts: HashMap::new(),
            bodies: Vec::new(),
            member_tokens: Vec::new(),
            problem: None,
        };
        let module = builder.text(&format!("{name}.dll"));
        builder.push(Table::Module, &[0, module, 1, 0, 0]);
        let name = builder.text(name);
        let [major, minor, build, revision] = version.map(u32::from);
        const SHA1: u32 = 0x8004;
        builder.push(
            Table::Assembly,
            &[SHA1, major, minor, build, revision, 0, 0, name, 0],
        );
        builder.define_type(&TypeDefinition {
            name: "<Module>",
            ..Default::default()
        });
        builder
    }

    fn fail(&mut self, problem: impl FnOnce() -> String) {
        self.problem.get_or_insert_with(problem);
    }

    fn row_count(&self, table: Table) -> u32 {
        (self.tables[table as usize].len() / table.columns().len()) as u32
    }

    fn push(&mut self, table: Table, row: &[u32]) -> Token {
        debug_assert_eq!(row.len(), table.columns().len());
        self.tables[table as usize].extend(row);
        Token::new(table, self.row_count(table))
    }

    /// The row with this content, added if there is none yet.
    fn intern_row(&mut self, table: Table, row: &[u32], key: [u32; 3]) -> Token {
        if let Some(&token) = self.known.get(&(table, key)) {
            return token;
        }
        let token = self.push(table, row);
        self.known.insert((table, key), token);
        token
    }

    fn text(&mut self, text: &str) -> u32 {
        if text.len() > MAX_NAME {
            self.fail(|| {
                format!(
                    "the name `{}...` is too long",
                    text.chars().take(80).collect::<String>()
                )
            });
        }
        if text.contains('\0') {
            self.fail(|| format!("the name {text:?} contains a zero character"));
        }
        self.strings.intern(text.as_bytes(), |out, text| {
            out.extend(text);
            out.push(0);
        })
    }

    fn blob(&mut self, content: &[u8]) -> u32 {
        if content.len() > MAX_COMPRESSED as usize {
            self.fail(|| "a signature, constant or attribute is too long".into());
            return 0;
        }
        self.blobs.intern(content, put_sized)
    }

    fn coded(&mut self, coded: &'static Coded, token: Token) -> u32 {
        let value = coded.encode(token).filter(|_| token.row() != 0);
        if value.is_none() {
            self.fail(|| format!("{token:?} is used in the wrong place"));
        }
        value.unwrap_or(0)
    }

    /// Row number of a token that must belong to `table`.
    fn row(&mut self, table: Table, token: Token) -> u32 {
        if !token.is(table) || token.row() == 0 || token.row() > self.row_count(table) {
            self.fail(|| format!("{token:?} is not in table {table:?}"));
            return 1;
        }
        token.row()
    }

    /// Changes a column of a row that `row` has checked.
    fn set(&mut self, table: Table, row: u32, column: usize, value: u32) {
        let index = (row as usize - 1) * table.columns().len() + column;
        if let Some(slot) = self.tables[table as usize].get_mut(index) {
            *slot = value;
        }
    }

    /// Text for `ldstr`.
    pub fn user_string(&mut self, text: &str) -> StringToken {
        let mut content: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        // The last byte says whether comparing needs more than looking at the bytes.
        let special = text.chars().any(
            |char| matches!(char, '\u{1}'..='\u{8}' | '\u{e}'..='\u{1f}' | '\'' | '-' | '\u{7f}'..),
        );
        content.push(special.into());
        let offset = if content.len() > MAX_COMPRESSED as usize {
            u32::MAX
        } else {
            self.user_strings.intern(&content, put_sized)
        };
        if offset > MAX_ROWS {
            self.fail(|| "there is too much text in the code".into());
        }
        StringToken(StringToken::FIRST | offset & MAX_ROWS)
    }

    /// `key_token` is the 8 byte public key token, or empty.
    pub fn assembly_ref(&mut self, name: &str, version: [u16; 4], key_token: &[u8]) -> Token {
        let name = self.text(name);
        let key = self.blob(key_token);
        let [major, minor, build, revision] = version.map(u32::from);
        let row = [major, minor, build, revision, 0, key, name, 0, 0];
        self.intern_row(
            Table::AssemblyRef,
            &row,
            [major << 16 | minor, build << 16 | revision, name],
        )
    }

    /// `scope` is the `AssemblyRef` that contains the type, or the `TypeRef` around a nested type.
    pub fn type_ref(&mut self, scope: Token, namespace: &str, name: &str) -> Token {
        let scope = self.coded(&RESOLUTION_SCOPE, scope);
        let row = [scope, self.text(name), self.text(namespace)];
        self.intern_row(Table::TypeRef, &row, row)
    }

    /// Token of any type, for instructions, base types, member references and constraints.
    pub fn type_token(&mut self, ty: &Type) -> Token {
        if let Type::Class(token) | Type::Value(token) = ty {
            return *token;
        }
        let blob = self.blob(&signature::encode_type_spec(ty));
        self.intern_row(Table::TypeSpec, &[blob], [blob, 0, 0])
    }

    /// Reference to a member of `parent`, which is a type of any kind. Also the way to use a
    /// member of a generic type of this assembly, whose parent is the type with its arguments.
    pub fn member_ref(&mut self, parent: Token, name: &str, signature: &MemberSig) -> Token {
        let parent = self.coded(&MEMBER_REF_PARENT, parent);
        let row = [
            parent,
            self.text(name),
            self.blob(&signature::encode_member(signature)),
        ];
        self.intern_row(Table::MemberRef, &row, row)
    }

    pub fn method_ref(&mut self, parent: Token, name: &str, signature: MethodSig) -> Token {
        self.member_ref(parent, name, &MemberSig::Method(signature))
    }

    pub fn field_ref(&mut self, parent: Token, name: &str, ty: Type) -> Token {
        self.member_ref(parent, name, &MemberSig::Field(ty))
    }

    /// A generic method (`MethodDef` or `MemberRef`) with its arguments.
    pub fn method_spec(&mut self, method: Token, arguments: &[Type]) -> Token {
        let method = self.coded(&METHOD_DEF_OR_REF, method);
        let row = [method, self.blob(&signature::encode_method_spec(arguments))];
        self.intern_row(Table::MethodSpec, &row, [row[0], row[1], 0])
    }

    /// Signature for `calli`.
    pub fn call_site(&mut self, signature: &MethodSig) -> Token {
        let blob = self.blob(&signature::encode_method(signature));
        self.intern_row(Table::StandAloneSig, &[blob], [blob, 0, 0])
    }

    pub fn define_type(&mut self, definition: &TypeDefinition) -> Token {
        let enclosing = definition
            .enclosing
            .map_or(0, |token| self.row(Table::TypeDef, token));
        let name = self.text(definition.name);
        let namespace = self.text(definition.namespace);
        if !self.type_names.insert((enclosing, namespace, name)) {
            self.fail(|| {
                format!(
                    "the type `{}` in `{}` is defined twice",
                    definition.name, definition.namespace
                )
            });
        }
        let ty = self.push(
            Table::TypeDef,
            &[definition.flags, name, namespace, 0, 0, 0],
        );
        if let Some(base) = definition.base {
            self.set_base(ty, base);
        }
        if enclosing != 0 {
            self.push(Table::NestedClass, &[ty.row(), enclosing]);
        }
        ty
    }

    pub fn set_base(&mut self, ty: Token, base: Token) {
        let row = self.row(Table::TypeDef, ty);
        let base = self.coded(&TYPE_DEF_OR_REF, base);
        self.set(Table::TypeDef, row, 3, base);
    }

    pub fn add_interface(&mut self, ty: Token, interface: Token) {
        let row = [
            self.row(Table::TypeDef, ty),
            self.coded(&TYPE_DEF_OR_REF, interface),
        ];
        self.push(Table::InterfaceImpl, &row);
    }

    /// Alignment and size in bytes; 0 leaves the choice to the runtime.
    pub fn set_layout(&mut self, ty: Token, pack: u16, size: u32) {
        let row = [pack.into(), size, self.row(Table::TypeDef, ty)];
        self.push(Table::ClassLayout, &row);
    }

    /// Adds the next generic parameter of a type or method. A nested type repeats those of the
    /// types around it.
    pub fn add_generic_param(&mut self, owner: Token, name: &str, flags: u16) -> Token {
        let count = self.generic_counts.entry(owner).or_default();
        let index = *count;
        *count += 1;
        let row = [
            index,
            flags.into(),
            self.coded(&TYPE_OR_METHOD_DEF, owner),
            self.text(name),
        ];
        self.push(Table::GenericParam, &row)
    }

    pub fn add_constraint(&mut self, param: Token, ty: Token) {
        let row = [
            self.row(Table::GenericParam, param),
            self.coded(&TYPE_DEF_OR_REF, ty),
        ];
        self.push(Table::GenericParamConstraint, &row);
    }

    fn push_member(&mut self, table: Table, owner: Token, row: &[u32]) -> Token {
        let owner_table = if table == Table::Param {
            Table::MethodDef
        } else {
            Table::TypeDef
        };
        let owner = self.row(owner_table, owner);
        self.owners.entry(table).or_default().push(owner);
        self.push(table, row)
    }

    /// `flags` are ECMA-335 `FieldAttributes`.
    pub fn define_field(&mut self, ty: Token, name: &str, flags: u16, field_type: &Type) -> Token {
        let row = [
            flags.into(),
            self.text(name),
            self.blob(&signature::encode_field(field_type)),
        ];
        self.push_member(Table::Field, ty, &row)
    }

    /// Position of a field in a type with explicit layout.
    pub fn set_field_offset(&mut self, field: Token, offset: u32) {
        let row = [offset, self.row(Table::Field, field)];
        self.push(Table::FieldLayout, &row);
    }

    /// Value of a literal field, or default of an optional parameter.
    pub fn set_constant(&mut self, target: Token, value: &Constant) {
        let row = [
            value.code().into(),
            self.coded(&HAS_CONSTANT, target),
            self.blob(&value.encode()),
        ];
        self.push(Table::Constant, &row);
    }

    /// Without [`set_body`](Self::set_body) the method has no code, which is right for abstract
    /// methods and delegates.
    pub fn define_method(&mut self, ty: Token, definition: &MethodDefinition) -> Token {
        let row = [
            u32::MAX,
            definition.impl_flags.into(),
            definition.flags.into(),
            self.text(definition.name),
            self.blob(&signature::encode_method(definition.signature)),
            // The first parameter, until `finish` works out the final list.
            self.row_count(Table::Param) + 1,
        ];
        let method = self.push_member(Table::MethodDef, ty, &row);
        if definition.params.len() > definition.signature.params.len() {
            self.fail(|| format!("the method `{}` names too many parameters", definition.name));
        }
        for (sequence, param) in (1..).zip(definition.params) {
            let row = [param.flags.into(), sequence, self.text(param.name)];
            self.push_member(Table::Param, method, &row);
        }
        method
    }

    /// Token of a parameter named in [`define_method`](Self::define_method), for its attributes and
    /// default. `index` counts from 0.
    pub fn param(&mut self, method: Token, index: u32) -> Token {
        let row = self.row(Table::MethodDef, method);
        let columns = Table::MethodDef.columns().len();
        let first = self.tables[Table::MethodDef as usize]
            .get(row as usize * columns - 1)
            .copied();
        let param = first.unwrap_or(1).saturating_add(index);
        if self
            .owners
            .get(&Table::Param)
            .and_then(|owners| owners.get(param as usize - 1))
            != Some(&row)
        {
            self.fail(|| format!("{method:?} has no parameter {index}"));
        }
        Token::new(Table::Param, param)
    }

    /// Gives a method its code. Locals start out as zero.
    pub fn set_body(&mut self, method: Token, code: &Code, locals: &[Type]) {
        let row = self.row(Table::MethodDef, method);
        if code.underflow {
            self.fail(|| format!("the code of {method:?} takes more from the stack than is there"));
        }
        let size = code.bytes.len();
        let tiny = size < 64 && code.max_stack <= 8 && locals.is_empty();
        if !tiny {
            self.bodies.resize(self.bodies.len().next_multiple_of(4), 0);
        }
        let start = self.bodies.len() as u32;
        if tiny {
            self.bodies.push((size as u8) << 2 | 2);
        } else {
            let locals = if locals.is_empty() {
                0
            } else {
                let blob = self.blob(&signature::encode_locals(locals));
                self.intern_row(Table::StandAloneSig, &[blob], [blob, 0, 0])
                    .0
            };
            const FAT: u16 = 0x3003;
            const INIT_LOCALS: u16 = 0x10;
            self.bodies.extend((FAT | INIT_LOCALS).to_le_bytes());
            self.bodies
                .extend((code.max_stack.min(0xffff) as u16).to_le_bytes());
            self.bodies.extend((size as u32).to_le_bytes());
            self.bodies.extend(locals.to_le_bytes());
        }
        let code_start = self.bodies.len() as u32;
        self.member_tokens.extend(
            code.member_tokens
                .iter()
                .map(|position| code_start + position),
        );
        self.bodies.extend(&code.bytes);
        self.set(Table::MethodDef, row, 0, start);
    }

    /// Makes `body` implement `declaration`, a virtual method with another name.
    pub fn override_method(&mut self, ty: Token, body: Token, declaration: Token) {
        let row = [
            self.row(Table::TypeDef, ty),
            self.coded(&METHOD_DEF_OR_REF, body),
            self.coded(&METHOD_DEF_OR_REF, declaration),
        ];
        self.push(Table::MethodImpl, &row);
    }

    pub fn define_property(
        &mut self,
        ty: Token,
        name: &str,
        signature: &PropertySig,
        getter: Option<Token>,
        setter: Option<Token>,
    ) -> Token {
        let row = [
            0,
            self.text(name),
            self.blob(&signature::encode_property(signature)),
        ];
        let property = self.push_member(Table::Property, ty, &row);
        self.accessor(property, GETTER, getter);
        self.accessor(property, SETTER, setter);
        property
    }

    /// `delegate` is a type token.
    pub fn define_event(
        &mut self,
        ty: Token,
        name: &str,
        delegate: Token,
        add: Token,
        remove: Token,
    ) -> Token {
        let row = [0, self.text(name), self.coded(&TYPE_DEF_OR_REF, delegate)];
        let event = self.push_member(Table::Event, ty, &row);
        self.accessor(event, ADD, Some(add));
        self.accessor(event, REMOVE, Some(remove));
        event
    }

    fn accessor(&mut self, owner: Token, role: u32, method: Option<Token>) {
        if let Some(method) = method {
            let row = [
                role,
                self.row(Table::MethodDef, method),
                self.coded(&HAS_SEMANTICS, owner),
            ];
            self.push(Table::MethodSemantics, &row);
        }
    }

    /// Puts a custom attribute on a definition, or on the whole assembly with
    /// [`Token::ASSEMBLY`]. `constructor` is a `MethodDef` or `MemberRef`; the values must fit its
    /// parameters, wrapped in [`Value::Boxed`] where the parameter is `object`.
    pub fn add_attribute(
        &mut self,
        target: Token,
        constructor: Token,
        values: &[Value],
        named: &[NamedValue],
    ) {
        let blob = match encode_attribute(values, named) {
            Ok(blob) => self.blob(&blob),
            Err(problem) => return self.fail(|| problem),
        };
        let row = [
            self.coded(&HAS_CUSTOM_ATTRIBUTE, target),
            self.coded(&CUSTOM_ATTRIBUTE_TYPE, constructor),
            blob,
        ];
        self.push(Table::CustomAttribute, &row);
    }

    /// The finished DLL.
    pub fn finish(mut self) -> Result<Vec<u8>, WriteError> {
        self.order_members();
        self.sort_tables();
        let sizes = self.sizes();
        self.check(&sizes);
        if let Some(problem) = self.problem {
            return Err(WriteError(problem));
        }

        const HEADERS: usize = 0x200;
        const SECTION_RVA: u32 = 0x2000;
        const CLI_HEADER: usize = 72;
        let bodies_rva = SECTION_RVA + CLI_HEADER as u32;
        let method_columns = Table::MethodDef.columns().len();
        for row in self.tables[Table::MethodDef as usize].chunks_exact_mut(method_columns) {
            row[0] = if row[0] == u32::MAX {
                0
            } else {
                bodies_rva + row[0]
            };
        }
        self.bodies.resize(self.bodies.len().next_multiple_of(4), 0);
        let (metadata, guid) = self.metadata(&sizes);

        let metadata_rva = bodies_rva + self.bodies.len() as u32;
        let section_size = CLI_HEADER + self.bodies.len() + metadata.len();
        if section_size > 0x7000_0000 {
            return Err(WriteError("it is larger than two gigabytes".into()));
        }
        let mut file = headers(SECTION_RVA, section_size as u32);
        file.resize(HEADERS, 0);
        // CLI header: IL only, no entry point, no resources.
        let cli = [
            CLI_HEADER as u32,
            5 << 16 | 2,
            metadata_rva,
            metadata.len() as u32,
            1,
        ];
        file.extend(cli.iter().flat_map(|value| value.to_le_bytes()));
        file.resize(HEADERS + CLI_HEADER, 0);
        file.extend(&self.bodies);
        let guid = file.len() + guid;
        file.extend(&metadata);
        file.resize(file.len().next_multiple_of(0x200), 0);
        let id = content_id(&file);
        file[guid..guid + 16].copy_from_slice(&id);
        Ok(file)
    }

    /// Fields, methods and so on must lie next to each other, in the order of their types.
    fn order_members(&mut self) {
        let members = [
            Table::Field,
            Table::MethodDef,
            Table::Param,
            Table::Property,
            Table::Event,
        ];
        for table in members {
            let Some(owners) = self.owners.get(&table) else {
                continue;
            };
            if !owners.is_sorted() {
                let mut order: Vec<u32> = (0..owners.len() as u32).collect();
                order.sort_by_key(|&index| owners[index as usize]);
                let owners = order.iter().map(|&index| owners[index as usize]).collect();
                self.owners.insert(table, owners);
                self.reorder(table, &order);
            }
        }
        // Rows of methods have moved, so the owners of parameters are taken from there; methods
        // themselves were reordered together with `owners`, which holds types.
        self.fill_lists(Table::TypeDef, 4, Table::Field);
        self.fill_lists(Table::TypeDef, 5, Table::MethodDef);
        self.fill_lists(Table::MethodDef, 5, Table::Param);
        for (map, target) in [
            (Table::PropertyMap, Table::Property),
            (Table::EventMap, Table::Event),
        ] {
            let owners = self.owners.remove(&target).unwrap_or_default();
            for (index, &owner) in owners.iter().enumerate() {
                if index == 0 || owners[index - 1] != owner {
                    self.push(map, &[owner, index as u32 + 1]);
                }
            }
        }
    }

    /// Writes the first row of each list into `column` of the rows that own the lists.
    fn fill_lists(&mut self, owner: Table, column: usize, target: Table) {
        let owners = self.owners.get(&target).map_or(&[][..], Vec::as_slice);
        let columns = owner.columns().len();
        let mut next = 0;
        for (row, values) in (1..).zip(self.tables[owner as usize].chunks_exact_mut(columns)) {
            while owners.get(next).is_some_and(|&owner| owner < row) {
                next += 1;
            }
            values[column] = next as u32 + 1;
        }
    }

    /// Moves the rows of a table and corrects everything that points at them. `order` lists the
    /// old positions, from 0, in their new order.
    fn reorder(&mut self, table: Table, order: &[u32]) {
        let columns = table.columns().len();
        let old = std::mem::take(&mut self.tables[table as usize]);
        self.tables[table as usize] = order
            .iter()
            .flat_map(|&index| &old[index as usize * columns..][..columns])
            .copied()
            .collect();
        let mut new_rows = vec![0; order.len()];
        for (new, &old) in (1..).zip(order) {
            new_rows[old as usize] = new;
        }

        let moved = |token: Token| match new_rows.get((token.row() as usize).wrapping_sub(1)) {
            Some(&row) if token.is(table) => Token::new(table, row),
            _ => token,
        };
        for user in Table::ALL {
            let columns = user.columns();
            for (index, &column) in columns.iter().enumerate() {
                let affected = match column {
                    Column::Row(target) => target == table,
                    Column::Coded(coded) => coded.tables.contains(&Some(table)),
                    _ => false,
                };
                if !affected {
                    continue;
                }
                for value in self.tables[*user as usize]
                    .iter_mut()
                    .skip(index)
                    .step_by(columns.len())
                {
                    match column {
                        Column::Coded(coded) => {
                            let token = coded.decode(*value).filter(|token| token.row() != 0);
                            *value = token
                                .and_then(|token| coded.encode(moved(token)))
                                .unwrap_or(0);
                        }
                        _ => *value = new_rows[*value as usize - 1],
                    }
                }
            }
        }
        if table == Table::MethodDef
            && let Some(owners) = self.owners.get_mut(&Table::Param)
        {
            owners
                .iter_mut()
                .for_each(|owner| *owner = new_rows[*owner as usize - 1]);
        }
        if matches!(table, Table::Field | Table::MethodDef) {
            for &position in &self.member_tokens {
                let bytes = &mut self.bodies[position as usize..][..4];
                let token = Token(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]));
                bytes.copy_from_slice(&moved(token).0.to_le_bytes());
            }
        }
    }

    fn sort_tables(&mut self) {
        // Constraints point at generic parameters, which therefore have to be in place first.
        let others = Table::ALL
            .iter()
            .copied()
            .filter(|&table| table != Table::GenericParam);
        for table in std::iter::once(Table::GenericParam).chain(others) {
            let Some((column, unique)) = table.sorted_by() else {
                continue;
            };
            let columns = table.columns().len();
            let keys: Vec<u32> = self.tables[table as usize]
                .iter()
                .skip(column)
                .step_by(columns)
                .copied()
                .collect();
            let mut order: Vec<u32> = (0..keys.len() as u32).collect();
            if !keys.is_sorted() {
                // Stable, which also keeps the generic parameters of one owner in order.
                order.sort_by_key(|&index| keys[index as usize]);
                self.reorder(table, &order);
            }
            let twice = order
                .windows(2)
                .any(|pair| keys[pair[0] as usize] == keys[pair[1] as usize]);
            if unique && twice {
                self.fail(|| format!("table {table:?} describes the same thing twice"));
            }
        }
    }

    fn sizes(&self) -> Sizes {
        let mut rows = [0; TABLE_COUNT];
        for &table in Table::ALL {
            rows[table as usize] = self.row_count(table);
        }
        let wide = |heap: &Heap| heap.bytes.len() > 0xffff;
        Sizes {
            rows,
            wide_strings: wide(&self.strings),
            wide_guids: false,
            wide_blobs: wide(&self.blobs),
        }
    }

    /// Looks for rows that point at nothing and numbers that do not fit.
    fn check(&mut self, sizes: &Sizes) {
        for &table in Table::ALL {
            if sizes.rows(table) > MAX_ROWS {
                return self.fail(|| format!("table {table:?} is too long"));
            }
            let columns = table.columns();
            for (index, &column) in columns.iter().enumerate() {
                let limit = if sizes.width(column) == 2 {
                    0xffff
                } else {
                    u32::MAX
                };
                let exists = |token: Token| {
                    token
                        .table()
                        .is_some_and(|table| token.row() <= sizes.rows(table))
                };
                let valid = |value: u32| {
                    value <= limit
                        && match column {
                            Column::Row(target) => (1..=sizes.rows(target)).contains(&value),
                            Column::Coded(coded) | Column::CodedOrNone(coded) => {
                                coded.decode(value).is_some_and(exists)
                            }
                            _ => true,
                        }
                };
                let mut values = self.tables[table as usize]
                    .iter()
                    .skip(index)
                    .step_by(columns.len());
                if let Some(row) = values.position(|&value| !valid(value)) {
                    return self.fail(|| match column {
                        // The end of the last list is one more than fits into the narrow column.
                        Column::List(target) => {
                            format!("table {target:?} has exactly 65535 rows; add or remove one")
                        }
                        _ => format!("row {} of table {table:?} has an invalid value", row + 1),
                    });
                }
            }
        }
        let heaps = [&self.strings, &self.blobs, &self.user_strings];
        if heaps.iter().any(|heap| heap.bytes.len() > 0x7000_0000) {
            self.fail(|| "it contains too much text or too many signatures".into());
        }
    }

    /// The metadata, and the position of the module's GUID in it.
    fn metadata(&self, sizes: &Sizes) -> (Vec<u8>, usize) {
        const VERSION: &[u8; 12] = b"v4.0.30319\0\0";
        let tables = self.table_stream(sizes);
        let guid = [0; 16];
        let streams: [(&[u8], &[u8]); 5] = [
            (b"#~\0\0", &tables),
            (b"#Strings\0\0\0\0", &self.strings.bytes),
            (b"#US\0", &self.user_strings.bytes),
            (b"#GUID\0\0\0", &guid),
            (b"#Blob\0\0\0", &self.blobs.bytes),
        ];
        let header_size = 16
            + VERSION.len()
            + 4
            + streams
                .iter()
                .map(|(name, _)| 8 + name.len())
                .sum::<usize>();
        let mut out = Vec::new();
        out.extend(0x424a_5342u32.to_le_bytes());
        out.extend([1, 0, 1, 0, 0, 0, 0, 0]);
        out.extend((VERSION.len() as u32).to_le_bytes());
        out.extend(VERSION);
        out.extend([0, 0, streams.len() as u8, 0]);
        let mut offset = header_size;
        for (name, data) in &streams {
            let size = data.len().next_multiple_of(4);
            out.extend((offset as u32).to_le_bytes());
            out.extend((size as u32).to_le_bytes());
            out.extend(*name);
            offset += size;
        }
        let mut guid_at = 0;
        for (name, data) in &streams {
            if name.starts_with(b"#GUID") {
                guid_at = out.len();
            }
            out.extend(*data);
            out.resize(out.len().next_multiple_of(4), 0);
        }
        (out, guid_at)
    }

    fn table_stream(&self, sizes: &Sizes) -> Vec<u8> {
        let mask = |include: &dyn Fn(Table) -> bool| {
            Table::ALL
                .iter()
                .filter(|table| include(**table))
                .fold(0u64, |mask, table| mask | 1 << *table as u8)
        };
        let present = |table: Table| sizes.rows(table) > 0;
        let mut out = vec![0, 0, 0, 0, 2, 0];
        out.push(
            u8::from(sizes.wide_strings)
                | u8::from(sizes.wide_guids) << 1
                | u8::from(sizes.wide_blobs) << 2,
        );
        out.push(1);
        out.extend(mask(&present).to_le_bytes());
        out.extend(mask(&|table| table.sorted_by().is_some()).to_le_bytes());
        for table in Table::ALL.iter().filter(|table| present(**table)) {
            out.extend(sizes.rows(*table).to_le_bytes());
        }
        for &table in Table::ALL {
            let widths: Vec<usize> = table
                .columns()
                .iter()
                .map(|&column| sizes.width(column))
                .collect();
            for row in self.tables[table as usize].chunks_exact(widths.len()) {
                for (value, &width) in row.iter().zip(&widths) {
                    out.extend(&value.to_le_bytes()[..width]);
                }
            }
        }
        out
    }
}

/// DOS and PE headers of an "any CPU" DLL with a single section.
fn headers(section_rva: u32, section_size: u32) -> Vec<u8> {
    const ALIGNMENT: u32 = 0x2000;
    let raw_size = section_size.next_multiple_of(0x200);
    let mut out = vec![0; 0x80];
    out[..2].copy_from_slice(b"MZ");
    out[0x3c] = 0x80;
    let mut put = |bytes: &[u8]| out.extend(bytes);
    put(b"PE\0\0");
    put(&0x14cu16.to_le_bytes()); // machine: any
    put(&1u16.to_le_bytes()); // sections
    put(&[0; 12]); // time stamp and symbols
    put(&224u16.to_le_bytes()); // size of the optional header
    put(&0x2022u16.to_le_bytes()); // executable, large addresses, DLL

    put(&0x10bu16.to_le_bytes()); // PE32
    put(&[48, 0]); // linker version
    for value in [
        raw_size,
        0,
        0,
        0, // entry point
        section_rva,
        0,
        0x1000_0000, // image base
        ALIGNMENT,
        0x200,
        4, // operating system version
        0,
        4, // subsystem version
        0,
        (section_rva + section_size).next_multiple_of(ALIGNMENT), // size in memory
        0x200,                                                    // size of the headers
        0,
        // Console subsystem; relocatable, no execution of data, no SEH, terminal server aware.
        0x8540 << 16 | 3,
        0x10_0000,
        0x1000,
        0x10_0000,
        0x1000,
        0,
        16, // directories
    ] {
        put(&value.to_le_bytes());
    }
    let mut directories = [0u32; 32];
    directories[28] = section_rva;
    directories[29] = 72;
    directories
        .iter()
        .for_each(|value| put(&value.to_le_bytes()));

    put(b".text\0\0\0");
    for value in [
        section_size,
        section_rva,
        raw_size,
        0x200,
        0,
        0,
        0,
        0x6000_0020,
    ] {
        put(&value.to_le_bytes());
    }
    out
}

/// FNV-1a with 128 bits, in the form of a random GUID. Tells builds apart; it is no protection
/// against forgery.
fn content_id(file: &[u8]) -> [u8; 16] {
    let hash = file.iter().fold(
        0x6c62_272e_07bb_0142_62b8_2175_6295_c58d_u128,
        |hash, &byte| {
            (hash ^ u128::from(byte)).wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b)
        },
    );
    let mut id = hash.to_le_bytes();
    id[7] = id[7] & 0x0f | 0x40;
    id[8] = id[8] & 0x3f | 0x80;
    id
}
