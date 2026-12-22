//! Turns a game index into `StageTour.dll`, the assembly mods compile against.
//!
//! The assembly has one public type per game type. Its methods contain no logic: they hand their
//! arguments to `Patchbay.Interop`, which calls the game. `docs/ARCHITECTURE.md` describes the
//! mapping under "Interop contract".
//!
//! The result belongs to exactly the build the index was made from. The same index always gives
//! the same bytes.

mod interop;
mod members;
mod names;
mod origin;
mod types;

pub use origin::{GameMember, game_member, game_type};
pub use patchbay_clr::WriteError;

use interop::Interop;
use patchbay_clr::{AssemblyBuilder, Token, Type, TypeDefinition, Value};
use patchbay_gameapi::{GameApi, TypeId, TypeKind};
use std::collections::{HashMap, HashSet};
use std::fmt;
use types::{Shape, TypeMap};

/// Mods refer to this version, and it stays the same for every build of the game: which build an
/// assembly belongs to is recorded in its `GameBuild` attribute.
const VERSION: [u16; 4] = [1, 0, 0, 0];

#[derive(Debug, Clone, PartialEq)]
pub struct Bindings {
    /// The content of `StageTour.dll`.
    pub dll: Vec<u8>,
    pub statistics: Statistics,
}

/// What the bindings contain, counted in members of the game.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Statistics {
    pub types: usize,
    /// Types of assemblies that are no business of mods, and types that only hold compiler data.
    pub types_left_out: usize,
    pub fields: usize,
    pub methods: usize,
    pub properties: usize,
    pub events: usize,
    /// Members of generated types that C# code cannot use.
    pub skipped: Vec<Skipped>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    /// Such as `Some.Type+Nested: int Method(string text)`.
    pub member: String,
    pub reason: Reason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Reason {
    LeftOutValue,
    ReturnsReference,
    HoldsReference,
    TypedReference,
    TooManyParameters,
    DelegateConstructor,
    SameConstructor,
    Constant,
    OpenGeneric,
    EventDelegate,
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::LeftOutValue => "uses a struct or enum from an assembly that mods cannot access",
            Self::ReturnsReference => "returns a reference to a variable whose type differs in C#",
            Self::HoldsReference => "is a reference to a variable",
            Self::TypedReference => "uses TypedReference",
            Self::TooManyParameters => "has more parameters than Patchbay can pass",
            Self::DelegateConstructor => "creates a delegate, for which C# has lambdas",
            Self::SameConstructor => "has the same parameters in C# as another constructor",
            Self::Constant => "has a value that does not fit its type",
            Self::OpenGeneric => "uses a generic type without its arguments",
            Self::EventDelegate => "is an event whose delegate C# cannot use",
        })
    }
}

/// Generates `StageTour.dll`.
///
/// # Errors
///
/// If the index contains something no .NET assembly can, such as a name of several thousand letters.
pub fn generate(api: &GameApi) -> Result<Bindings, WriteError> {
    let mut out = AssemblyBuilder::new("StageTour", VERSION);
    let interop = Interop::new(&mut out);
    let build =
        [&api.build.game_assembly, &api.build.metadata].map(|hash| Value::string(hash.as_str()));
    out.add_attribute(Token::ASSEMBLY, interop.game_build, &build, &[]);

    let types = TypeMap::new(api, &interop);
    let mut generator = Generator {
        api,
        out,
        interop,
        types,
        wrappers: HashMap::new(),
        nested: HashMap::new(),
        handlers: HashMap::new(),
        statistics: Statistics::default(),
    };
    generator.define_types();
    for id in generator.included() {
        if api.ty(id).kind == TypeKind::Delegate {
            generator.define_handler(id);
        }
    }
    generator.define_wrappers();
    for id in generator.included() {
        generator.define_members(id);
    }
    Ok(Bindings {
        dll: generator.out.finish()?,
        statistics: generator.statistics,
    })
}

struct Generator<'a> {
    api: &'a GameApi,
    out: AssemblyBuilder,
    interop: Interop,
    types: TypeMap<'a>,
    /// For each class its constructor that takes an `ObjectPointer`.
    wrappers: HashMap<Token, Token>,
    /// C# names of the types inside each type.
    nested: HashMap<TypeId, Vec<String>>,
    /// The `Handler` of each delegate type that has one.
    handlers: HashMap<TypeId, Token>,
    statistics: Statistics,
}

impl Generator<'_> {
    fn included(&self) -> Vec<TypeId> {
        (0..self.api.types.len() as TypeId)
            .filter(|&id| !self.types.shape(id).is_left_out())
            .collect()
    }

    fn define_types(&mut self) {
        let included = self.included();
        self.statistics.types = included.len();
        self.statistics.types_left_out = self.api.types.len() - included.len();

        // Names that can stay come first, so that a cleaned one never takes the name of another type.
        let mut names = vec![String::new(); self.api.types.len()];
        let mut taken = HashSet::new();
        for keep in [true, false] {
            for &id in &included {
                let def = self.api.ty(id);
                let original = self.api.text(def.name);
                let clean = names::identifier(original);
                if (clean == original) == keep {
                    names[id as usize] = names::unique(clean, |name| {
                        taken.insert((def.declaring, def.namespace, name.to_owned()))
                    });
                }
            }
        }
        for &id in &included {
            self.define_type(id, &names);
            if let Some(outer) = self.api.ty(id).declaring {
                self.nested
                    .entry(outer)
                    .or_default()
                    .push(names[id as usize].clone());
            }
        }
    }

    /// Defines the types around it first, because the file format wants that order.
    fn define_type(&mut self, id: TypeId, names: &[String]) -> Token {
        if let Some(token) = self.types.token(id) {
            return token;
        }
        const PUBLIC: u32 = 1;
        const NESTED_PUBLIC: u32 = 2;
        const EXPLICIT_LAYOUT: u32 = 0x10;
        const SEALED: u32 = 0x100;
        const BEFORE_FIELD_INIT: u32 = 0x10_0000;

        let def = self.api.ty(id);
        let enclosing = def.declaring.map(|outer| self.define_type(outer, names));
        let inherited = def
            .declaring
            .map_or(0, |outer| self.api.ty(outer).generics.len());
        let name = &names[id as usize];
        let (kind, base) = match self.types.shape(id) {
            Shape::Enum => (SEALED, Some(self.interop.enum_base)),
            Shape::Struct => (
                SEALED | EXPLICIT_LAYOUT | BEFORE_FIELD_INIT,
                Some(self.interop.value_base),
            ),
            // The base of a class can be a type that is not defined yet.
            _ => (BEFORE_FIELD_INIT, None),
        };
        let token = self.out.define_type(&TypeDefinition {
            namespace: &names::namespace(self.api.text(def.namespace)),
            name: &names::with_arity(name, def.generics.len() - inherited),
            flags: kind
                | if enclosing.is_some() {
                    NESTED_PUBLIC
                } else {
                    PUBLIC
                },
            base,
            enclosing,
        });
        self.types.set_token(id, token);
        if self.types.shape(id) == Shape::Struct {
            self.out.set_layout(token, 0, def.size);
        }
        for generic in names::parameters(def.generics.iter().map(|&name| self.api.text(name))) {
            self.out.add_generic_param(token, &generic, 0);
        }
        let position = [def.assembly, def.index].map(names::int_value);
        self.out
            .add_attribute(token, self.interop.game_type, &position, &[]);
        self.name_original(token, name, self.api.text(def.name));
        token
    }

    /// Marks a definition whose C# name differs from the one in the game.
    fn name_original(&mut self, target: Token, name: &str, original: &str) {
        if name != original {
            self.out.add_attribute(
                target,
                self.interop.original_name,
                &[Value::string(original)],
                &[],
            );
        }
    }

    /// Sets the base classes and gives every class its constructor for existing objects. These call
    /// each other, so all of them have to exist before any code is written.
    fn define_wrappers(&mut self) {
        let classes: Vec<(Token, Type)> = self
            .included()
            .into_iter()
            .filter(|&id| self.types.shape(id) == Shape::Class)
            .map(|id| {
                (
                    self.types.token(id).expect("all types are defined"),
                    self.types.base(id),
                )
            })
            .collect();
        for (class, base) in &classes {
            let base = self.out.type_token(base);
            self.out.set_base(*class, base);
            self.wrappers
                .insert(*class, self.interop.define_wrapper(&mut self.out, *class));
        }
        for (class, base) in &classes {
            let base = self.wrapper_of(base);
            self.interop
                .write_wrapper(&mut self.out, self.wrappers[class], base);
        }
    }

    /// The constructor of a class that takes an `ObjectPointer`.
    fn wrapper_of(&mut self, class: &Type) -> Token {
        match class {
            Type::Class(token) if self.wrappers.contains_key(token) => self.wrappers[token],
            _ => {
                let class = self.out.type_token(class);
                self.interop.wrapper_ref(&mut self.out, class)
            }
        }
    }

    fn skip(&mut self, member: String, reason: Reason) {
        self.statistics.skipped.push(Skipped { member, reason });
    }
}
