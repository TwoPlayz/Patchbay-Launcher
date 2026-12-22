//! What a mod turns into JSON and back.
//!
//! `JsonSerializer` calls all public properties of what it gets, and of everything these lead to. With an
//! object of the game it would get around every rule about single members, and a mod could read there what
//! it may not ask for. So it is only for data: numbers, texts, lists and the mod's own classes made of them.

use crate::dotnet::{self, Kind};
use crate::types::{Ty, display, short_name, substitute};
use crate::world::{Origin, Resolved, World};
use patchbay_clr::{Assembly, Attribute, Error, Table, Token, Type, TypeDef};

const PUBLIC: u16 = 6;
const ACCESS: u16 = 7;
/// Of .NET, with what they are made of.
const DATA: &[&str] = &[
    "System.DateOnly",
    "System.DateTime",
    "System.DateTimeOffset",
    "System.Decimal",
    "System.Guid",
    "System.Half",
    "System.Int128",
    "System.Memory`1",
    "System.Nullable`1",
    "System.ReadOnlyMemory`1",
    "System.TimeOnly",
    "System.TimeSpan",
    "System.UInt128",
    "System.Uri",
    "System.Version",
];
/// The generic ones in here say what they contain.
const LISTS: &str = "System.Collections.";

/// Every generic use of `System.Text.Json` with something that is not data, and what that is. A method has to
/// name its types in this table to use them, wherever the call is.
pub fn unfit_uses(world: &World, assembly: &Assembly) -> Result<Vec<(Token, String)>, Error> {
    let mut found = Vec::new();
    for token in assembly.tokens(Table::MethodSpec) {
        let member = assembly.resolve_member(token)?;
        let is_json = member.declaring_name().is_some_and(|name| {
            name.name.starts_with("System.Text.Json.")
                && matches!(world.resolve(name), Resolved::Framework)
        });
        if is_json {
            let mut seen = Vec::new();
            let part = member
                .generic_arguments
                .iter()
                .find_map(|ty| unfit(world, ty, &mut seen));
            found.extend(part.map(|part| (token, part)));
        }
    }
    Ok(found)
}

/// The part of a type that is not data.
fn unfit(world: &World, ty: &Ty, seen: &mut Vec<Ty>) -> Option<String> {
    let ty = ty.unmodified();
    let (name, arguments) = match ty {
        Type::Array(element) | Type::MultiArray { element, .. } => {
            return unfit(world, element, seen);
        }
        Type::Class(name) | Type::Value(name) => (name, &[][..]),
        Type::Generic {
            name, arguments, ..
        } => (name, &arguments[..]),
        Type::TypeParam(_) | Type::MethodParam(_) => {
            return Some("a type that is only known later".to_owned());
        }
        // It stands for anything, and .NET looks at what is really there.
        Type::Object => return Some("`object`".to_owned()),
        Type::IntPtr
        | Type::UIntPtr
        | Type::Pointer(_)
        | Type::ByRef(_)
        | Type::FunctionPointer(_) => {
            return Some(format!("`{}`", display(ty)));
        }
        _ => return None,
    };
    let is_data = match world.resolve(name) {
        Resolved::Framework => {
            let is_list = name.name.starts_with(LISTS) && !arguments.is_empty();
            let is_tuple = ["System.Tuple`", "System.ValueTuple`"]
                .iter()
                .any(|start| name.name.starts_with(start));
            let is_plain = ["System.Text.Json.", "System.Numerics."]
                .iter()
                .any(|start| name.name.starts_with(start));
            is_list
                || is_tuple
                || is_plain
                || DATA.contains(&&*name.name)
                || matches!(dotnet::find(&name.name), Some(Kind::Enum(_)))
        }
        Resolved::Defined(_, definition) if definition.is_enum() => true,
        Resolved::Defined(Origin::Own(assembly) | Origin::Dependency(assembly), definition) => {
            if seen.contains(ty) {
                return None;
            }
            seen.push(ty.clone());
            // Endless types, such as `class A<T> { A<List<T>> Next; }`.
            if seen.len() > 500 {
                return Some(format!("`{}`", short_name(&name.name)));
            }
            return unfit_part(world, ty, assembly, &definition, arguments, seen);
        }
        Resolved::Defined(..) => false,
        // Reported on its own.
        _ => true,
    };
    if !is_data {
        return Some(format!("`{}`", short_name(&name.name)));
    }
    arguments
        .iter()
        .find_map(|argument| unfit(world, argument, seen))
}

/// Looks at what .NET looks at in a class of a mod.
fn unfit_part(
    world: &World,
    ty: &Ty,
    assembly: &Assembly,
    definition: &TypeDef,
    arguments: &[Ty],
    seen: &mut Vec<Ty>,
) -> Option<String> {
    // Then the mod's own code writes it.
    if has(definition.attributes(), "JsonConverterAttribute") {
        return None;
    }
    let base = world.bases(ty).into_iter().nth(1).filter(|base| {
        let name = base.name().map(|name| &*name.name);
        *base != Type::Object && !matches!(name, Some("System.Object" | "System.ValueType"))
    });
    if let Some(part) = base.and_then(|base| unfit(world, &base, seen)) {
        return Some(part);
    }
    // A class that is a list is treated as one.
    let interfaces = definition
        .interfaces()
        .filter_map(|token| assembly.resolve_type(token).ok());
    let interfaces: Vec<Ty> = interfaces.map(|ty| substitute(&ty, arguments)).collect();
    let is_list = |ty: &&Ty| ty.name().is_some_and(|name| name.name.starts_with(LISTS));
    let lists: Vec<&Ty> = interfaces.iter().filter(is_list).collect();
    let is_generic = |ty: &&&Ty| matches!(ty, Type::Generic { .. });
    if !lists.is_empty() && !lists.iter().any(|ty| is_generic(&ty)) {
        return Some(format!(
            "the list `{}`, which does not say what is in it",
            short_name(definition.full_name())
        ));
    }
    let own = interfaces.iter().filter(|ty| {
        let resolved = ty.name().map(|name| world.resolve(name));
        matches!(
            resolved,
            Some(Resolved::Defined(Origin::Own(_) | Origin::Dependency(_), _))
        )
    });
    let parts = lists.iter().filter(is_generic).copied().chain(own);
    if let Some(part) = parts.into_iter().find_map(|ty| unfit(world, ty, seen)) {
        return Some(part);
    }

    let mut members = Vec::new();
    for property in definition.properties() {
        let Ok(signature) = property.signature() else {
            continue;
        };
        let accessors = [property.getter(), property.setter()];
        let is_public = accessors
            .iter()
            .flatten()
            .any(|method| method.flags() & ACCESS == PUBLIC);
        let is_used = is_public || has(property.attributes(), "JsonIncludeAttribute");
        if is_used
            && signature.has_this
            && signature.params.is_empty()
            && !is_left_out(|| property.attributes())
        {
            members.push((property.name(), signature.ty));
        }
    }
    for field in definition.fields().filter(|field| !field.is_static()) {
        let is_used =
            field.flags() & ACCESS == PUBLIC || has(field.attributes(), "JsonIncludeAttribute");
        if let Ok(ty) = field.signature()
            && is_used
            && !is_left_out(|| field.attributes())
        {
            members.push((field.name(), ty));
        }
    }
    members.into_iter().find_map(|(name, ty)| {
        let part = unfit(
            world,
            &substitute(&assembly.name_type(&ty), arguments),
            seen,
        )?;
        // Of a chain only the end matters.
        let is_end = !part.contains(" in `");
        Some(if is_end {
            format!("{part} in `{}.{name}`", short_name(definition.full_name()))
        } else {
            part
        })
    })
}

/// `[JsonIgnore]` without a condition, or `[JsonConverter]`, with which the mod does it itself.
fn is_left_out<'a, I: Iterator<Item = Attribute<'a>>>(attributes: impl Fn() -> I) -> bool {
    let is_ignored = attributes().any(|attribute| {
        is(&attribute, "JsonIgnoreAttribute")
            && attribute
                .values()
                .is_ok_and(|values| values.named.is_empty())
    });
    is_ignored || has(attributes(), "JsonConverterAttribute")
}

fn has<'a>(mut attributes: impl Iterator<Item = Attribute<'a>>, name: &str) -> bool {
    attributes.any(|attribute| is(&attribute, name))
}

fn is(attribute: &Attribute, name: &str) -> bool {
    attribute.type_name().is_ok_and(|found| {
        found
            .name
            .strip_prefix("System.Text.Json.Serialization.")
            .is_some_and(|found| found == name)
    })
}
