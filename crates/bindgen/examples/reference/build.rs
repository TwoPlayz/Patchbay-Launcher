//! Makes `StageTour.dll` from the text that `describe.rs` writes: the same declarations as in the
//! bindings, but no code.

use crate::Result;
use crate::uses::BINDINGS;
use patchbay_clr::{
    AssemblyBuilder, Constant, MethodDefinition, MethodSig, ParamDefinition, PropertySig, Token,
    Type, TypeDefinition, Value,
};
use std::collections::HashMap;
use std::fmt::Display;
use std::str::FromStr;

const PUBLIC: u32 = 1;
const NESTED_PUBLIC: u32 = 2;
const EXPLICIT_LAYOUT: u32 = 0x10;
const SEALED: u32 = 0x100;
const BEFORE_FIELD_INIT: u32 = 0x10_0000;

const PUBLIC_MEMBER: u16 = 6;
const STATIC: u16 = 0x10;
const LITERAL: u16 = 0x8040;
const ENUM_VALUE: u16 = 0x600;
const VIRTUAL: u16 = 0x40;
const HIDE_BY_SIG: u16 = 0x80;
const NEW_SLOT: u16 = 0x100;
const SPECIAL_NAME: u16 = 0x800;
const CONSTRUCTOR: u16 = 0x1800;
/// Code provided by the runtime.
const RUNTIME: u16 = 3;
const PARAM_IN: u16 = 1;
const PARAM_OUT: u16 = 2;

pub fn build(text: &str) -> Result<Vec<u8>> {
    let lines = || {
        text.lines()
            .filter(|line| !line.is_empty() && !line.starts_with("//"))
    };
    let mut builder = Builder::new();
    // Any type can use any other one, so all of them have to exist first.
    for line in lines().filter(|line| !line.starts_with(' ')) {
        match line.strip_prefix("build ") {
            Some(hashes) => builder.set_build(hashes),
            None => builder.define_type(line),
        }
        .map_err(|error| problem(line, error))?;
    }
    for line in lines().filter(|line| !line.starts_with("build ")) {
        match line.strip_prefix("    ") {
            Some(member) => builder.define_member(member),
            None => builder.begin(line),
        }
        .map_err(|error| problem(line, error))?;
    }
    Ok(builder.out.finish()?)
}

fn problem(line: &str, error: impl Display) -> String {
    format!("`{}`: {error}", line.trim())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Class,
    Struct,
    Enum,
    Delegate,
}

struct Builder {
    out: AssemblyBuilder,
    system: Token,
    patchbay: Token,
    types: HashMap<String, (Token, Kind)>,
    /// The type whose members come next.
    current: (Token, Kind),
    /// The number type of the current enum.
    number: Type,
    has_indexer: bool,
}

struct Params<'a> {
    types: Vec<Type>,
    definitions: Vec<ParamDefinition<'a>>,
}

impl Builder {
    fn new() -> Self {
        const MICROSOFT_KEY: [u8; 8] = [0xb0, 0x3f, 0x5f, 0x7f, 0x11, 0xd5, 0x0a, 0x3a];
        let mut out = AssemblyBuilder::new(BINDINGS, [1, 0, 0, 0]);
        let version = [
            env!("CARGO_PKG_VERSION_MAJOR"),
            env!("CARGO_PKG_VERSION_MINOR"),
            env!("CARGO_PKG_VERSION_PATCH"),
        ];
        let [major, minor, patch] =
            version.map(|part| part.parse().expect("Cargo checks the version"));
        let mut builder = Self {
            system: out.assembly_ref("System.Runtime", [10, 0, 0, 0], &MICROSOFT_KEY),
            patchbay: out.assembly_ref("Patchbay", [major, minor, patch, 0], &[]),
            out,
            types: HashMap::new(),
            current: (Token::MODULE, Kind::Class),
            number: Type::I32,
            has_indexer: false,
        };
        // .NET refuses to run an assembly with this mark.
        builder.mark(
            Token::ASSEMBLY,
            "System.Runtime.CompilerServices.ReferenceAssemblyAttribute",
            &[],
        );
        builder
    }

    /// Mods record the build they were compiled for, which the SDK reads here.
    fn set_build(&mut self, hashes: &str) -> Result<()> {
        let (game, metadata) = hashes.split_once(' ').ok_or("expected two hashes")?;
        self.mark(
            Token::ASSEMBLY,
            "Patchbay.Interop.GameBuildAttribute",
            &[game, metadata],
        );
        Ok(())
    }

    fn mark(&mut self, target: Token, attribute: &str, values: &[&str]) {
        let attribute = self.outside(attribute);
        let params = values.iter().map(|_| Type::String).collect();
        let signature = MethodSig::new(true, Type::Void, params);
        let constructor = self.out.method_ref(attribute, ".ctor", signature);
        let values: Vec<_> = values.iter().map(|&value| Value::string(value)).collect();
        self.out.add_attribute(target, constructor, &values, &[]);
    }

    /// A type of .NET or Patchbay.
    fn outside(&mut self, name: &str) -> Token {
        let (namespace, own) = name.rsplit_once('.').unwrap_or(("", name));
        let is_ours = name.starts_with("Patchbay.");
        let scope = if is_ours { self.patchbay } else { self.system };
        self.out.type_ref(scope, namespace, own)
    }

    fn define_type(&mut self, line: &str) -> Result<()> {
        let mut line = Line(line);
        let kind = match line.word() {
            "class" => Kind::Class,
            "struct" => Kind::Struct,
            "enum" => Kind::Enum,
            "delegate" => Kind::Delegate,
            _ => return Err("this is no type".into()),
        };
        line.expect(" ")?;
        let name = line.word();
        let (enclosing, namespace, own) = match name.rsplit_once('+') {
            Some((outer, own)) => {
                let outer = self.types.get(outer);
                let (outer, _) = outer.ok_or("the type around it has to come first")?;
                (Some(*outer), "", own)
            }
            None => {
                let (namespace, own) = name.rsplit_once('.').unwrap_or(("", name));
                (None, namespace, own)
            }
        };
        let access = if enclosing.is_some() {
            NESTED_PUBLIC
        } else {
            PUBLIC
        };
        let (flags, base) = match kind {
            Kind::Class => (BEFORE_FIELD_INIT, None),
            Kind::Struct => (
                SEALED | EXPLICIT_LAYOUT | BEFORE_FIELD_INIT,
                Some("System.ValueType"),
            ),
            Kind::Enum => (SEALED, Some("System.Enum")),
            Kind::Delegate => (SEALED, Some("System.MulticastDelegate")),
        };
        let base = base.map(|base| self.outside(base));
        let token = self.out.define_type(&TypeDefinition {
            namespace,
            name: own,
            flags: flags | access,
            base,
            enclosing,
        });
        // A type repeats the parameters of the types around it.
        let mut generics = 0;
        for part in name.split('+') {
            if let Some((_, count)) = part.split_once('`') {
                generics += count.parse::<u32>()?;
            }
        }
        for index in 0..generics {
            self.out.add_generic_param(token, &format!("T{index}"), 0);
        }
        self.types.insert(name.to_owned(), (token, kind));
        Ok(())
    }

    /// The rest of a type's own line.
    fn begin(&mut self, line: &str) -> Result<()> {
        let mut line = Line(line);
        line.word();
        line.expect(" ")?;
        self.current = self.types[line.word()];
        self.has_indexer = false;
        let (token, kind) = self.current;
        match kind {
            Kind::Class => {
                line.expect(" : ")?;
                let base = self.ty(&mut line)?;
                let base = self.out.type_token(&base);
                self.out.set_base(token, base);
            }
            Kind::Struct => {
                line.expect(" size ")?;
                self.out.set_layout(token, 0, line.word().parse()?);
            }
            Kind::Enum => {
                line.expect(" : ")?;
                self.number = self.ty(&mut line)?;
                let flags = PUBLIC_MEMBER | ENUM_VALUE;
                self.out.define_field(token, "value__", flags, &self.number);
            }
            Kind::Delegate => {
                let signature = MethodSig::new(true, Type::Void, vec![Type::Object, Type::IntPtr]);
                self.define_method(".ctor", CONSTRUCTOR, &signature, &[]);
            }
        }
        line.end()
    }

    fn define_member(&mut self, line: &str) -> Result<()> {
        let mut line = Line(line);
        let (token, kind) = self.current;
        if line.eat("nameof ") {
            let signature = MethodSig::new(true, Type::Void, vec![]);
            self.define_method(line.word(), 0, &signature, &[]);
            return line.end();
        }
        if kind == Kind::Enum {
            let number = self.number.clone();
            return self.define_constant(&mut line, Type::Value(token), &number);
        }
        if line.eat("const ") {
            let ty = self.ty(&mut line)?;
            line.expect(" ")?;
            return self.define_constant(&mut line, ty.clone(), &ty);
        }
        if line.0.starts_with(".ctor") {
            let name = line.word();
            let params = self.params(&mut line)?;
            let signature = MethodSig::new(true, Type::Void, params.types);
            self.define_method(name, CONSTRUCTOR, &signature, &params.definitions);
            return line.end();
        }

        let has_this = !line.eat("static ");
        let place = if has_this { 0 } else { STATIC };
        let slot = if line.eat("override ") { VIRTUAL } else { 0 };
        if line.eat("event ") {
            let delegate = self.ty(&mut line)?;
            line.expect(" ")?;
            let name = line.word();
            let signature = MethodSig::new(has_this, Type::Void, vec![delegate.clone()]);
            let [add, remove] = ["subscribe", "unsubscribe"].map(|verb| {
                let name = format!("{verb}_{name}");
                self.define_method(&name, place | SPECIAL_NAME, &signature, &[])
            });
            let delegate = self.out.type_token(&delegate);
            self.out.define_event(token, name, delegate, add, remove);
            return line.end();
        }

        let ty = self.ty(&mut line)?;
        line.expect(" ")?;
        let name = line.word();
        if line.eat(" at ") {
            let field = self.out.define_field(token, name, PUBLIC_MEMBER, &ty);
            self.out.set_field_offset(field, line.word().parse()?);
        } else if line.0.starts_with(['<', '(']) {
            let generic_count = line.generics()?;
            let params = self.params(&mut line)?;
            let mut signature = MethodSig {
                generic_count,
                ..MethodSig::new(has_this, ty, params.types)
            };
            let special = if name.starts_with("op_") {
                SPECIAL_NAME
            } else {
                0
            };
            if kind == Kind::Delegate {
                self.mark_in_params(&mut signature, &params.definitions);
            }
            self.define_method(
                name,
                place | slot | special,
                &signature,
                &params.definitions,
            );
        } else {
            self.define_property(&mut line, name, has_this, ty)?;
        }
        line.end()
    }

    fn define_constant(&mut self, line: &mut Line, ty: Type, number: &Type) -> Result<()> {
        let name = line.word();
        line.expect(" = ")?;
        let value = constant(number, std::mem::take(&mut line.0))?;
        let flags = PUBLIC_MEMBER | STATIC | LITERAL;
        let field = self.out.define_field(self.current.0, name, flags, &ty);
        self.out.set_constant(field, &value);
        Ok(())
    }

    fn define_property(
        &mut self,
        line: &mut Line,
        name: &str,
        has_this: bool,
        ty: Type,
    ) -> Result<()> {
        let mut signature = PropertySig {
            has_this,
            ty: ty.clone(),
            params: vec![],
        };
        if line.eat("[") {
            signature.params = self.list(line, "]", Self::ty)?;
        }
        let flags = SPECIAL_NAME | if has_this { 0 } else { STATIC };
        line.expect(" { ")?;
        let getter = line.eat("get; ").then(|| {
            let signature = MethodSig::new(has_this, ty.clone(), signature.params.clone());
            self.define_method(&format!("get_{name}"), flags, &signature, &[])
        });
        let setter = line.eat("set; ").then(|| {
            let params = signature.params.iter().cloned().chain([ty]).collect();
            let signature = MethodSig::new(has_this, Type::Void, params);
            self.define_method(&format!("set_{name}"), flags, &signature, &[])
        });
        line.expect("}")?;
        let class = self.current.0;
        self.out
            .define_property(class, name, &signature, getter, setter);
        // This is how C# finds the property behind `list[0]`.
        if !signature.params.is_empty() && !std::mem::replace(&mut self.has_indexer, true) {
            self.mark(class, "System.Reflection.DefaultMemberAttribute", &[name]);
        }
        Ok(())
    }

    fn define_method(
        &mut self,
        name: &str,
        flags: u16,
        signature: &MethodSig,
        params: &[ParamDefinition],
    ) -> Token {
        let (class, kind) = self.current;
        let (flags, impl_flags) = match (kind, name) {
            (Kind::Delegate, ".ctor") => (flags, RUNTIME),
            (Kind::Delegate, _) => (flags | VIRTUAL | NEW_SLOT, RUNTIME),
            _ => (flags, 0),
        };
        let definition = MethodDefinition {
            name,
            flags: flags | PUBLIC_MEMBER | HIDE_BY_SIG,
            impl_flags,
            signature,
            params,
        };
        let method = self.out.define_method(class, &definition);
        for index in 0..signature.generic_count {
            self.out.add_generic_param(method, &format!("M{index}"), 0);
        }
        for (index, _) in (0..)
            .zip(params)
            .filter(|(_, param)| param.flags == PARAM_IN)
        {
            let param = self.out.param(method, index);
            self.mark(
                param,
                "System.Runtime.CompilerServices.IsReadOnlyAttribute",
                &[],
            );
        }
        method
    }

    /// C# insists on this mark for the `in` parameters of a delegate.
    fn mark_in_params(&mut self, signature: &mut MethodSig, params: &[ParamDefinition]) {
        let modifier = self.outside("System.Runtime.InteropServices.InAttribute");
        for (ty, _) in signature
            .params
            .iter_mut()
            .zip(params)
            .filter(|(_, param)| param.flags == PARAM_IN)
        {
            *ty = Type::Modified {
                required: true,
                modifier,
                ty: Box::new(ty.clone()),
            };
        }
    }

    fn params<'a>(&mut self, line: &mut Line<'a>) -> Result<Params<'a>> {
        line.expect("(")?;
        let params = self.list(line, ")", |builder, line| {
            let flags = if line.eat("in ") {
                PARAM_IN
            } else if line.eat("out ") {
                PARAM_OUT
            } else {
                0
            };
            let ty = builder.ty(line)?;
            let ty = if flags == 0 { ty } else { Type::by_ref(ty) };
            let name = if line.eat(" ") { line.word() } else { "" };
            Ok((ty, ParamDefinition { name, flags }))
        })?;
        let (types, definitions) = params.into_iter().unzip();
        Ok(Params { types, definitions })
    }

    /// Entries with commas between them.
    fn list<'a, T>(
        &mut self,
        line: &mut Line<'a>,
        end: &str,
        entry: impl Fn(&mut Self, &mut Line<'a>) -> Result<T>,
    ) -> Result<Vec<T>> {
        let mut entries = Vec::new();
        while !line.eat(end) {
            if !entries.is_empty() {
                line.expect(", ")?;
            }
            entries.push(entry(self, line)?);
        }
        Ok(entries)
    }

    fn ty(&mut self, line: &mut Line) -> Result<Type> {
        if line.eat("ref ") {
            return Ok(Type::by_ref(self.ty(line)?));
        }
        let is_struct = line.eat("struct ");
        let word = line.word();
        if let Some(plain) = plain_type(word) {
            return Ok(plain);
        }
        let (name, value_type) = match self.types.get(word) {
            Some((name, kind)) => (*name, matches!(kind, Kind::Struct | Kind::Enum)),
            None if word.starts_with("System.") || word.starts_with("Patchbay.") => {
                (self.outside(word), is_struct)
            }
            None => return Err(format!("there is no type `{word}`").into()),
        };
        Ok(if line.eat("<") {
            Type::Generic {
                value_type,
                name,
                arguments: self.list(line, ">", Self::ty)?,
            }
        } else if value_type {
            Type::Value(name)
        } else {
            Type::Class(name)
        })
    }
}

/// What is left of a line.
struct Line<'a>(&'a str);

impl<'a> Line<'a> {
    fn eat(&mut self, start: &str) -> bool {
        let rest = self.0.strip_prefix(start);
        self.0 = rest.unwrap_or(self.0);
        rest.is_some()
    }

    fn expect(&mut self, start: &str) -> Result<()> {
        if self.eat(start) {
            return Ok(());
        }
        Err(format!("expected `{start}` before `{}`", self.0).into())
    }

    fn end(&self) -> Result<()> {
        if self.0.is_empty() {
            return Ok(());
        }
        Err(format!("`{}` is too much", self.0).into())
    }

    fn word(&mut self) -> &'a str {
        let end = self.0.find([' ', '<', '>', '(', ')', '[', ']', ',']);
        let (word, rest) = self.0.split_at(end.unwrap_or(self.0.len()));
        self.0 = rest;
        word
    }

    /// How many type parameters a method has, such as 2 for `<M0, M1>`.
    fn generics(&mut self) -> Result<u32> {
        let mut count = 0;
        if self.eat("<") {
            while !self.eat(">") {
                if count > 0 {
                    self.expect(", ")?;
                }
                self.expect(&format!("M{count}"))?;
                count += 1;
            }
        }
        Ok(count)
    }
}

fn plain_type(name: &str) -> Option<Type> {
    let number = |start| name.strip_prefix(start)?.parse().ok();
    Some(match name {
        "void" => Type::Void,
        "bool" => Type::Bool,
        "char" => Type::Char,
        "sbyte" => Type::I8,
        "byte" => Type::U8,
        "short" => Type::I16,
        "ushort" => Type::U16,
        "int" => Type::I32,
        "uint" => Type::U32,
        "long" => Type::I64,
        "ulong" => Type::U64,
        "float" => Type::F32,
        "double" => Type::F64,
        "nint" => Type::IntPtr,
        "nuint" => Type::UIntPtr,
        "string" => Type::String,
        "object" => Type::Object,
        _ => {
            return number('T')
                .map(Type::TypeParam)
                .or(number('M').map(Type::MethodParam));
        }
    })
}

fn constant(ty: &Type, text: &str) -> Result<Constant> {
    fn number<T: FromStr>(text: &str) -> Result<T> {
        text.parse()
            .map_err(|_| format!("`{text}` does not fit the type").into())
    }
    Ok(match ty {
        Type::Bool => Constant::Bool(number(text)?),
        Type::Char => Constant::Char(number(text)?),
        Type::I8 => Constant::I8(number(text)?),
        Type::U8 => Constant::U8(number(text)?),
        Type::I16 => Constant::I16(number(text)?),
        Type::U16 => Constant::U16(number(text)?),
        Type::I32 => Constant::I32(number(text)?),
        Type::U32 => Constant::U32(number(text)?),
        Type::I64 => Constant::I64(number(text)?),
        Type::U64 => Constant::U64(number(text)?),
        Type::F32 => Constant::F32(number(text)?),
        Type::F64 => Constant::F64(number(text)?),
        Type::String => Constant::String(text.to_owned()),
        _ => return Err("this type has no constants".into()),
    })
}
