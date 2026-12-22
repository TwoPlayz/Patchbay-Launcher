//! Everything a mod can refer to, and how the runtime finds it.
//!
//! What a type is follows from the assembly it comes from, never from its name alone: a mod may
//! define its own `System.IO.File`, which is harmless, or reach the real one through a DLL of its own
//! that only forwards to it, which is not.

use crate::game::Game;
use crate::subject::{Mod, Platform};
use crate::types::{Sig, Ty, substitute};
use patchbay_clr::{Assembly, Field, Member, MemberSig, Method, Table, Type, TypeDef, TypeName};
use patchbay_core::manifest::ModId;
use std::collections::HashMap;
use std::sync::Arc;

pub const BINDINGS: &str = "StageTour";
/// Loaded in the game as well, but none of a mod's business.
const RUNTIME: &str = "patchbay.runtime";
/// Classes derive from each other at most this often. Ends circles, which only a crafted DLL has.
const MAX_BASES: usize = 64;

/// Where an assembly comes from.
#[derive(Clone, Copy)]
pub enum Origin<'a> {
    Game(&'a Assembly),
    /// `Patchbay.dll` and `Patchbay.Game.dll`.
    Patchbay(&'a Assembly),
    /// Inner parts of Patchbay that exist while the game runs.
    Runtime,
    /// A DLL of the mod itself.
    Own(&'a Assembly),
    /// A DLL of a mod this one declares to use.
    Dependency(&'a Assembly),
    /// A DLL of another mod, which will not be found without a declaration.
    Undeclared(&'a ModId),
    Framework,
    Missing,
}

impl<'a> Origin<'a> {
    /// The parsed assembly. .NET itself is only known by name.
    pub fn assembly(self) -> Option<&'a Assembly> {
        match self {
            Self::Game(assembly)
            | Self::Patchbay(assembly)
            | Self::Own(assembly)
            | Self::Dependency(assembly) => Some(assembly),
            _ => None,
        }
    }
}

/// What a type name leads to.
pub enum Resolved<'a> {
    Defined(Origin<'a>, TypeDef<'a>),
    Framework,
    /// The assembly exists but has no such type.
    NoType(Origin<'a>),
    /// The assembly itself is not there, which is reported once for all its types.
    NoAssembly,
}

/// What a member reference leads to.
pub enum Found<'a> {
    Method(Origin<'a>, Method<'a>),
    Field(Origin<'a>, Field<'a>),
    /// Declared by this type of .NET, or by one above it.
    Framework(TypeName),
    /// `Get`, `Set` and `Address` of arrays with several dimensions.
    Array,
    /// The type exists and has no such member.
    Missing(Origin<'a>, TypeDef<'a>),
    /// Already reported for the type.
    NoType,
}

pub struct World<'a> {
    pub game: &'a Game,
    pub subject: &'a Mod,
    origins: HashMap<String, Origin<'a>>,
}

impl<'a> World<'a> {
    /// `others` are the mods that will be loaded together with this one.
    pub fn new(
        game: &'a Game,
        platform: &'a Platform,
        subject: &'a Mod,
        others: &[&'a Mod],
    ) -> Self {
        let manifest = &subject.manifest.manifest;
        // The order of the runtime: what is shared, the mod itself, then the mods it uses. The first one
        // counts. A DLL with a name of .NET is refused, so it does not matter that .NET comes first here.
        let mut origins = HashMap::new();
        let mut add = |name: &str, origin| {
            origins.entry(name.to_ascii_lowercase()).or_insert(origin);
        };
        add(BINDINGS, Origin::Game(game.bindings()));
        add(RUNTIME, Origin::Runtime);
        for assembly in &platform.assemblies {
            add(assembly.name(), Origin::Patchbay(assembly));
        }
        for name in &platform.framework {
            add(name, Origin::Framework);
        }
        for dll in &subject.dlls {
            add(dll.file_name(), Origin::Own(&dll.assembly));
        }
        for declared in [true, false] {
            for other in others {
                let id = &other.manifest.manifest.id;
                if *id == manifest.id
                    || (manifest.dependencies.contains_key(id)
                        || manifest.optional.contains_key(id))
                        != declared
                {
                    continue;
                }
                for dll in &other.dlls {
                    let origin = if declared {
                        Origin::Dependency(&dll.assembly)
                    } else {
                        Origin::Undeclared(id)
                    };
                    add(dll.file_name(), origin);
                }
            }
        }
        Self {
            game,
            subject,
            origins,
        }
    }

    /// .NET compares assembly names without regard to case.
    pub fn origin(&self, assembly: &str) -> Origin<'a> {
        match self.origins.get(assembly) {
            Some(origin) => *origin,
            None => self
                .origins
                .get(&assembly.to_ascii_lowercase())
                .copied()
                .unwrap_or(Origin::Missing),
        }
    }

    pub fn resolve(&self, name: &TypeName) -> Resolved<'a> {
        let origin = self.origin(&name.assembly);
        match origin.assembly() {
            Some(assembly) => match assembly.find_type(&name.name) {
                Some(ty) => Resolved::Defined(origin, ty),
                None if assembly.row_count(Table::ExportedType) > 0 => self.forwarded(name),
                None => Resolved::NoType(origin),
            },
            None if matches!(origin, Origin::Framework) => Resolved::Framework,
            None => Resolved::NoAssembly,
        }
    }

    /// What a type is that a DLL passes on as its own. It keeps its name, so types of the game and of
    /// Patchbay are recognised, and stay subject to all their rules. Anything else counts as .NET.
    fn forwarded(&self, name: &TypeName) -> Resolved<'a> {
        self.origins
            .values()
            .filter_map(|origin| match origin {
                Origin::Game(assembly) | Origin::Patchbay(assembly) => {
                    Some((*origin, assembly.find_type(&name.name)?))
                }
                _ => None,
            })
            .next()
            .map_or(Resolved::Framework, |(origin, ty)| {
                Resolved::Defined(origin, ty)
            })
    }

    pub fn definition(&self, name: &TypeName) -> Option<TypeDef<'a>> {
        match self.resolve(name) {
            Resolved::Defined(_, ty) => Some(ty),
            _ => None,
        }
    }

    /// Whether this is a type of .NET, whichever of its many assemblies the reference names.
    pub fn is_framework(&self, name: &TypeName, full_name: &str) -> bool {
        *name.name == *full_name && matches!(self.resolve(name), Resolved::Framework)
    }

    /// Whether this is a type of Patchbay's own assemblies.
    pub fn is_patchbay(&self, name: &TypeName, full_name: &str) -> bool {
        *name.name == *full_name
            && matches!(
                self.resolve(name),
                Resolved::Defined(Origin::Patchbay(_), _)
            )
    }

    /// The type in a form that is equal for equal types. .NET spreads its types over assemblies that
    /// forward to each other, so for those the assembly says nothing.
    pub fn canonical(&self, ty: &Ty) -> Ty {
        ty.map(&mut |name| match self.resolve(name) {
            Resolved::Framework => TypeName {
                assembly: Arc::from(""),
                name: name.name.clone(),
            },
            Resolved::Defined(Origin::Game(assembly) | Origin::Patchbay(assembly), _) => {
                TypeName::new(&assembly.name().to_ascii_lowercase(), &name.name)
            }
            _ => TypeName::new(&name.assembly.to_ascii_lowercase(), &name.name),
        })
    }

    pub fn canonical_signature(&self, signature: &Sig) -> Sig {
        Sig {
            ret: self.canonical(&signature.ret),
            params: signature
                .params
                .iter()
                .map(|param| self.canonical(param))
                .collect(),
            ..signature.clone()
        }
    }

    /// The type itself and its base classes, as far as they are known: the last one is `System.Object`
    /// or another type of .NET.
    pub fn bases(&self, ty: &Ty) -> Vec<Ty> {
        let mut chain = vec![ty.clone()];
        while let Some(base) = chain.last().and_then(|ty| self.base(ty)) {
            chain.push(base);
            if chain.len() > MAX_BASES {
                break;
            }
        }
        chain
    }

    fn base(&self, ty: &Ty) -> Option<Ty> {
        let Resolved::Defined(origin, definition) = self.resolve(ty.name()?) else {
            return None;
        };
        let assembly = origin.assembly()?;
        let base = assembly.resolve_type(definition.base()?).ok()?;
        Some(match ty {
            Type::Generic { arguments, .. } => substitute(&base, arguments),
            _ => base,
        })
    }

    /// Finds a member the way the runtime does: in the type, then in its base classes, by name and
    /// exact signature.
    pub fn find(&self, member: &Member) -> Found<'a> {
        if member.declaring_name().is_none() {
            return Found::Array;
        }
        // Signatures speak of the parameters of their own type, so those of the first type stay as they are.
        let mut first = None;
        for (level, ty) in self.bases(&member.declaring).iter().enumerate() {
            let Some(name) = ty.name() else {
                return Found::Array;
            };
            let (origin, definition) = match self.resolve(name) {
                Resolved::Defined(origin, definition) => (origin, definition),
                Resolved::Framework => {
                    // Constructors are not inherited.
                    if level > 0 && member.name == ".ctor" {
                        break;
                    }
                    // The members of `object` are few and known, and the bindings and Patchbay build on
                    // nothing else in .NET.
                    let is_object = matches!(&*name.name, "System.Object" | "System.ValueType")
                        || matches!(first, Some((Origin::Game(_) | Origin::Patchbay(_), _)));
                    if level > 0 && is_object && !is_object_member(&member.name) {
                        break;
                    }
                    return Found::Framework(name.clone());
                }
                _ if level == 0 => return Found::NoType,
                _ => break,
            };
            let arguments = match ty {
                Type::Generic { arguments, .. } if level > 0 => arguments.as_slice(),
                _ => &[],
            };
            if let Some(found) = self.find_in(member, origin, definition, arguments) {
                return found;
            }
            first.get_or_insert((origin, definition));
            if member.name == ".ctor" {
                break;
            }
        }
        match first {
            Some((origin, definition)) => Found::Missing(origin, definition),
            None => Found::NoType,
        }
    }

    fn find_in(
        &self,
        member: &Member,
        origin: Origin<'a>,
        definition: TypeDef<'a>,
        arguments: &[Ty],
    ) -> Option<Found<'a>> {
        let assembly = origin.assembly()?;
        match &member.signature {
            MemberSig::Field(wanted) => {
                let wanted = self.canonical(wanted);
                let field = definition.fields().find(|field| {
                    field.name() == member.name
                        && field.signature().is_ok_and(|ty| {
                            self.canonical(&substitute(&assembly.name_type(&ty), arguments))
                                == wanted
                        })
                })?;
                Some(Found::Field(origin, field))
            }
            MemberSig::Method(wanted) => {
                let wanted = self.canonical_signature(wanted);
                let method = definition.methods().find(|method| {
                    method.name() == member.name
                        && method.signature().is_ok_and(|signature| {
                            let mut signature = assembly.name_method(&signature);
                            for ty in signature.params.iter_mut().chain([&mut signature.ret]) {
                                *ty = substitute(ty, arguments);
                            }
                            self.canonical_signature(&signature) == wanted
                        })
                })?;
                Some(Found::Method(origin, method))
            }
        }
    }
}

fn is_object_member(name: &str) -> bool {
    matches!(
        name,
        "ToString"
            | "Equals"
            | "GetHashCode"
            | "GetType"
            | "ReferenceEquals"
            | "MemberwiseClone"
            | "Finalize"
    )
}
