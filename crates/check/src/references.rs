//! Does everything the mod refers to exist, with the same signature?

use crate::report::Report;
use crate::types::{self, Sig, display, short_name};
use crate::uses::{MemberUse, TypeUse, Uses};
use crate::world::{Found, Origin, Resolved, World};
use patchbay_bindgen::GameMember;
use patchbay_clr::{Assembly, Member, MemberSig, Method, TypeDef, TypeName};
use patchbay_core::diagnostic::{Code, Diagnostic, closest, codes};
use patchbay_core::sandbox::WayOut;
use std::collections::BTreeMap;

/// Signatures shown for a method that exists with others.
const MAX_SHOWN: usize = 6;

/// `found` belongs to `uses.members`.
pub fn check(world: &World, uses: &Uses, found: &[Found], report: &mut Report) {
    let mut missing: BTreeMap<String, Vec<_>> = BTreeMap::new();
    for used in &uses.types {
        match world.resolve(&used.name) {
            Resolved::NoAssembly => {
                missing
                    .entry(used.name.assembly.to_string())
                    .or_default()
                    .extend(&used.places);
            }
            Resolved::NoType(origin) => {
                // For a nested type, the one around it is listed as well.
                let outer = used
                    .name
                    .name
                    .rsplit_once('+')
                    .map(|(outer, _)| TypeName::new(&used.name.assembly, outer));
                if outer.is_none_or(|outer| world.definition(&outer).is_some()) {
                    report.add_at(missing_type(world, origin, used), &used.places);
                }
            }
            Resolved::Defined(origin, ty) if used.is_value && !ty.is_value_type() => {
                let message = format!(
                    "`{}` is a class now, it was a struct",
                    short_name(ty.full_name())
                );
                report.add_at(changed(origin, &codes::TYPE_CHANGED, message), &used.places);
            }
            _ => {}
        }
    }
    for (assembly, places) in missing {
        report.add_at(missing_assembly(world, &assembly), &places);
    }
    for (used, found) in uses.members.iter().zip(found) {
        if let Found::Missing(origin, ty) = found {
            report.add_at(missing_member(world, *origin, *ty, used), &used.places);
        }
    }
}

fn missing_assembly(world: &World, name: &str) -> Diagnostic {
    let subject = &world.subject.manifest.manifest;
    match world.origin(name) {
        Origin::Undeclared(id) => {
            let message =
                format!("{name}.dll belongs to the mod `{id}`, which this mod does not declare");
            return Diagnostic::new(&codes::REFERENCE_MISSING, message)
                .help(format!("add `{id}` to [dependencies] in patchbay.toml"));
        }
        Origin::Runtime => {
            return Diagnostic::new(
                &codes::FAIR_PLAY,
                format!("the mod uses {name}.dll, the inside of Patchbay"),
            )
            .help("use the mod API in Patchbay.dll instead");
        }
        _ => {}
    }
    if is_dotnet_name(name) {
        let message = format!("{name}.dll of .NET is not available in the game");
        let diagnostic = Diagnostic::new(&codes::FRAMEWORK_MISSING, message);
        return diagnostic.help(match WayOut::through_assembly(name) {
            Some(WayOut::Network) => "use `Internet` of the mod class for the internet",
            Some(_) => "do without it: mods run in a sandbox and reach nothing outside the game",
            None => "use another way, or ship the NuGet package that contains it as a library",
        });
    }
    let diagnostic = Diagnostic::new(
        &codes::REFERENCE_MISSING,
        format!("the mod uses {name}.dll, which will not be there"),
    );
    let renamed = world
        .subject
        .dlls
        .iter()
        .find(|dll| dll.assembly.name().eq_ignore_ascii_case(name));
    match renamed {
        Some(dll) => {
            diagnostic.help(format!("rename `{}` to `{name}.dll`: a DLL is found by its file name", dll.path))
        }
        None if subject.dependencies.is_empty() => diagnostic.help(format!(
            "add {name}.dll to `libraries` under [code], or the mod that provides it to [dependencies]"
        )),
        None => diagnostic.help(format!(
            "add {name}.dll to `libraries` under [code]; the mods found for [dependencies] do not contain it"
        )),
    }
}

pub fn is_dotnet_name(assembly: &str) -> bool {
    let name = assembly.to_ascii_lowercase();
    ["system.", "microsoft.", "presentation", "windows."]
        .iter()
        .any(|start| name.starts_with(start))
        || ["system", "mscorlib", "netstandard", "windowsbase"].contains(&name.as_str())
}

/// A problem in one of the assemblies a mod builds on.
fn changed(origin: Origin, code: &'static Code, message: String) -> Diagnostic {
    match origin {
        Origin::Game(_) => Diagnostic::new(code, message)
            .help("run `patchbay bindings`, build the mod again and adapt what no longer compiles"),
        Origin::Patchbay(_) => Diagnostic::new(&codes::MOD_API_MISSING, message)
            .help("update Patchbay, or build the mod with the version that is installed"),
        _ => Diagnostic::new(&codes::REFERENCE_MISSING, message)
            .help("ship the DLL the mod was built with, or build the mod again"),
    }
}

fn missing_type(world: &World, origin: Origin, used: &TypeUse) -> Diagnostic {
    let name = &*used.name.name;
    let message = match origin {
        Origin::Game(_) => format!("the game has no type `{}`", readable(name)),
        _ => format!(
            "{}.dll has no type `{}`",
            used.name.assembly,
            readable(name)
        ),
    };
    let diagnostic = changed(origin, &codes::TYPE_MISSING, message);
    match origin
        .assembly()
        .and_then(|assembly| similar_type(assembly, name))
    {
        Some(similar) => diagnostic.help(format!("did you mean `{}`?", readable(similar))),
        None => {
            debug_assert!(world.definition(&used.name).is_none());
            diagnostic
        }
    }
}

fn readable(name: &str) -> String {
    name.replace('+', ".")
}

/// The same name somewhere else first, then a similar name in the same namespace.
pub fn similar_type<'a>(assembly: &'a Assembly, name: &str) -> Option<&'a str> {
    let short = short_name(name);
    let last = short.rsplit('.').next().unwrap_or(&short);
    let mut moved = assembly
        .types()
        .filter(|ty| ty.name() == last)
        .map(|ty| ty.full_name());
    // `Settings` or `Node` exist many times; naming one of them would only confuse.
    if let (Some(only), None) = (moved.next(), moved.next()) {
        return Some(only);
    }
    let start = &name[..name.len() - name.rsplit(['.', '+']).next().unwrap_or(name).len()];
    let neighbours = assembly.types().map(|ty| ty.full_name()).filter(|other| {
        other
            .strip_prefix(start)
            .is_some_and(|rest| !rest.contains(['.', '+']))
    });
    closest(name, neighbours).filter(|_| !start.is_empty())
}

fn missing_member(world: &World, origin: Origin, ty: TypeDef, used: &MemberUse) -> Diagnostic {
    let member = &used.member;
    let type_name = short_name(ty.full_name());
    let (kind, name) = describe(&member.name);
    let method = match &member.signature {
        MemberSig::Field(wanted) => return missing_field(world, origin, ty, member, wanted),
        MemberSig::Method(method) => method,
    };

    let methods = inherited_methods(world, member);
    let same_name: Vec<&(Sig, Method)> = methods
        .iter()
        .filter(|(_, found)| found.name() == member.name)
        .collect();
    let wanted = world.canonical_signature(method);
    let differs_in = |change: &dyn Fn(&Sig) -> Sig| {
        same_name
            .iter()
            .any(|(signature, _)| change(&world.canonical_signature(signature)) == change(&wanted))
    };
    if same_name.is_empty() {
        let message = match kind {
            "constructor" => format!("`{type_name}` has no constructor"),
            _ => format!("`{type_name}` has no {kind} `{name}`"),
        };
        let candidates = methods
            .iter()
            .map(|(_, method)| describe(method.name()))
            .filter(|(other, _)| *other == kind)
            .map(|(_, name)| name);
        return changed(origin, &codes::MEMBER_MISSING, message).suggest(name, candidates);
    }
    if differs_in(&|signature| Sig {
        has_this: false,
        ..signature.clone()
    }) {
        let now = if method.has_this {
            "static now"
        } else {
            "no longer static"
        };
        return changed(
            origin,
            &codes::STATIC_CHANGED,
            format!("the {kind} `{type_name}.{name}` is {now}"),
        );
    }
    let without_kinds = |signature: &Sig| Sig {
        ret: types::without_kind(&signature.ret),
        params: signature.params.iter().map(types::without_kind).collect(),
        ..signature.clone()
    };
    if differs_in(&without_kinds) {
        let message = format!(
            "a type in the signature of `{type_name}.{name}` changed between class and struct"
        );
        return changed(origin, &codes::TYPE_CHANGED, message).note(format!(
            "the mod uses {}",
            types::display_method(&member.name, method)
        ));
    }
    let is_field = matches!(origin, Origin::Game(_))
        && same_name
            .iter()
            .any(|(_, method)| matches!(world.game.member(method), Some(GameMember::Field(_))));
    if is_field || kind == "property" {
        let value = |signature: &Sig| {
            display(if member.name.starts_with("set_") {
                signature.params.last().unwrap_or(&signature.ret)
            } else {
                &signature.ret
            })
        };
        let (code, kind) = if is_field {
            (&codes::FIELD_CHANGED, "field")
        } else {
            (&codes::SIGNATURE_CHANGED, "property")
        };
        let message = format!(
            "the {kind} `{type_name}.{name}` is `{}` now, not `{}`",
            value(&same_name[0].0),
            value(method)
        );
        return changed(origin, code, message);
    }
    let what = if kind == "constructor" {
        format!("`{type_name}`")
    } else {
        format!("`{type_name}.{name}`")
    };
    let mut diagnostic = changed(
        origin,
        &codes::SIGNATURE_CHANGED,
        format!("{what} has another signature now"),
    )
    .note(format!(
        "the mod uses {}",
        types::display_method(&member.name, method)
    ));
    for (signature, _) in same_name.iter().take(MAX_SHOWN) {
        diagnostic = diagnostic.note(format!(
            "there is {}",
            types::display_method(&member.name, signature)
        ));
    }
    diagnostic
}

/// Only structs have real fields.
fn missing_field(
    world: &World,
    origin: Origin,
    ty: TypeDef,
    member: &Member,
    wanted: &types::Ty,
) -> Diagnostic {
    let type_name = short_name(ty.full_name());
    let assembly = origin
        .assembly()
        .expect("a type that was found is in an assembly");
    let now = ty
        .fields()
        .find(|field| field.name() == member.name)
        .and_then(|field| field.signature().ok());
    match now.map(|ty| assembly.name_type(&ty)) {
        Some(now) if world.canonical(&now) != world.canonical(wanted) => {
            let message = format!(
                "the field `{type_name}.{}` is `{}` now, not `{}`",
                member.name,
                display(&now),
                display(wanted)
            );
            changed(origin, &codes::FIELD_CHANGED, message)
        }
        _ => {
            let message = format!("`{type_name}` has no field `{}`", member.name);
            changed(origin, &codes::MEMBER_MISSING, message)
                .suggest(&member.name, ty.fields().map(|field| field.name()))
        }
    }
}

/// Methods of the type and those above it, with the type's own arguments put in.
fn inherited_methods<'a>(world: &World<'a>, member: &Member) -> Vec<(Sig, Method<'a>)> {
    let mut methods = Vec::new();
    for (level, ty) in world.bases(&member.declaring).iter().enumerate() {
        let Some(Resolved::Defined(origin, definition)) = ty.name().map(|name| world.resolve(name))
        else {
            break;
        };
        let Some(assembly) = origin.assembly() else {
            break;
        };
        let arguments = match ty {
            patchbay_clr::Type::Generic { arguments, .. } if level > 0 => arguments.as_slice(),
            _ => &[],
        };
        for method in definition
            .methods()
            .filter(|method| level == 0 || method.name() != ".ctor")
        {
            let Ok(signature) = method.signature() else {
                continue;
            };
            let mut signature = assembly.name_method(&signature);
            for ty in signature.params.iter_mut().chain([&mut signature.ret]) {
                *ty = types::substitute(ty, arguments);
            }
            // Not one of the game, so nobody means it.
            if !is_wrapper(method.name(), &signature) {
                methods.push((signature, method));
            }
        }
    }
    methods
}

/// The constructor every class of the bindings has for objects that exist already.
pub fn is_wrapper(name: &str, signature: &Sig) -> bool {
    name == ".ctor"
        && signature.params.len() == 1
        && signature.params[0]
            .name()
            .is_some_and(|name| &*name.name == "Patchbay.Interop.ObjectPointer")
}

/// What the author wrote to use a method: `get_Score` is the property `Score`.
pub fn describe(method: &str) -> (&'static str, &str) {
    let accessors = [
        ("get_", "property"),
        ("set_", "property"),
        ("add_", "event"),
        ("remove_", "event"),
        ("subscribe_", "event"),
        ("unsubscribe_", "event"),
    ];
    if method == ".ctor" {
        return ("constructor", "constructor");
    }
    accessors
        .into_iter()
        .find_map(|(start, kind)| Some((kind, method.strip_prefix(start)?)))
        .unwrap_or(("method", method))
}
