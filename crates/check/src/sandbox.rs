//! Is there a way out of the game in the code of a mod? Every one of them is an error.
//!
//! This is what the sandbox consists of. A mod runs in the process of the game, and neither Windows nor
//! .NET could hold it back there, so nothing may start that has not passed this. It works because the
//! code is IL: what it refers to is written down in tables, and `flow.rs` follows every instruction
//! that could get around them.

use crate::closed::{self, Part};
use crate::flow::Flow;
use crate::framework::{known_type_way_out, member_way_out, type_way_out};
use crate::json;
use crate::patches::Patch;
use crate::report::{Place, Report};
use crate::types::{Ty, has_pointer, short_name};
use crate::uses::{MemberUse, Unreadable, Uses};
use crate::world::{Found, Origin, Resolved, World};
use patchbay_bindgen::GameMember;
use patchbay_clr::{Assembly, MemberSig, Method, Operand, Table, Token, Type, TypeDef, TypeName};
use patchbay_core::diagnostic::{Code, Diagnostic, codes};
use patchbay_core::sandbox::WayOut;
use std::collections::{BTreeMap, HashSet};

/// Reasons shown for one way out.
const MAX_REASONS: usize = 5;
const ABSTRACT: u16 = 0x400;
/// ECMA-335 `MethodImplAttributes.Runtime`, as on the methods of delegates.
const BY_RUNTIME: u16 = 0x3;
/// ECMA-335 `TypeAttributes.Import` and `WindowsRuntime`: classes of other programs and of Windows.
const IMPORTED: u32 = 0x1000 | 0x4000;

/// Types in `Patchbay.Interop` that ordinary code gets to see. The others are for generated code, and
/// believe what they are told.
const SAFE_INTEROP: &[&str] = &[
    "Il2CppObject",
    "Il2CppStruct",
    "Il2CppDelegate",
    "Il2CppArray`1",
    "Il2CppException",
    "ObjectPointer",
];

/// What leads out, and where the code is.
struct Reason {
    way: WayOut,
    /// Completes "the mod ...", such as "uses `File.ReadAllText`".
    what: String,
    places: Vec<Place>,
}

/// `found` belongs to `uses.members`.
pub fn check(
    world: &World,
    uses: &Uses,
    found: &[Found],
    patches: &[Patch],
    report: &mut Report,
) -> Result<(), Vec<Unreadable>> {
    let mut reasons = used_types(world, uses);
    for (used, found) in uses.members.iter().zip(found) {
        reasons.extend(used_member(world, used, found));
    }
    reasons.extend(
        patches
            .iter()
            .filter_map(|patch| way_through_patch(world, patch)),
    );
    let mut unreadable = Vec::new();
    for (index, dll) in world.subject.dlls.iter().enumerate() {
        own_code(world, index, &dll.assembly, &mut reasons, &mut unreadable);
    }
    if !unreadable.is_empty() {
        return Err(unreadable);
    }

    let mut ways: BTreeMap<WayOut, Vec<Reason>> = BTreeMap::new();
    for reason in reasons {
        ways.entry(reason.way).or_default().push(reason);
    }
    for (way, reasons) in ways {
        refuse(way, reasons, report);
    }
    Ok(())
}

/// The error for each way out.
pub fn code(way: WayOut) -> &'static Code {
    match way {
        WayOut::Files => &codes::OUTSIDE_FILES,
        WayOut::Network => &codes::OUTSIDE_NETWORK,
        WayOut::Native => &codes::OUTSIDE_NATIVE,
        WayOut::Dynamic => &codes::OUTSIDE_DYNAMIC,
        WayOut::Process => &codes::OUTSIDE_PROCESS,
    }
}

fn refuse(way: WayOut, mut reasons: Vec<Reason>, report: &mut Report) {
    // A place in the author's code says more than none.
    reasons.sort_by_key(|reason| {
        !reason
            .places
            .first()
            .is_some_and(|place| report.is_located(*place))
    });
    let mut diagnostic = Diagnostic::new(code(way), format!("the mod {}", way.description()));
    for reason in reasons.iter().take(MAX_REASONS) {
        diagnostic = diagnostic.note(format!("it {}", reason.what));
    }
    if reasons.len() > MAX_REASONS {
        diagnostic = diagnostic.note(format!("and {} more", reasons.len() - MAX_REASONS));
    }
    diagnostic = diagnostic.help(match way {
        WayOut::Files => {
            "for the mod's own files use ReadContentText, ReadDataText or WriteDataText of the mod class"
        }
        WayOut::Network => "use `Internet` of the mod class, and list the sites under [internet] in patchbay.toml",
        _ => "do without it: mods run in a sandbox and reach nothing outside the game",
    });
    let places: Vec<Place> = reasons
        .iter()
        .flat_map(|reason| reason.places.iter().take(1))
        .copied()
        .collect();
    report.add_at(diagnostic, &places);
}

/// Types that are closed by themselves. Those with members that say more are left to them.
fn used_types(world: &World, uses: &Uses) -> Vec<Reason> {
    let explained: HashSet<_> = uses
        .members
        .iter()
        .filter_map(|used| {
            used.member
                .declaring_name()
                .map(|name| (name, dll_of(used)))
        })
        .collect();
    let mut reasons = Vec::new();
    for used in &uses.types {
        let Some(way) = way_to_type(world, &used.name) else {
            continue;
        };
        let dll = used.places.first().map(|place| place.dll);
        if !explained.contains(&(&used.name, dll)) {
            let what = format!("refers to `{}`", used.name.name.replace('+', "."));
            reasons.push(Reason {
                way,
                what,
                places: used.places.clone(),
            });
        }
    }
    reasons
}

fn way_to_type(world: &World, name: &TypeName) -> Option<WayOut> {
    match world.resolve(name) {
        Resolved::Framework => {
            known_type_way_out(&name.name).or_else(|| WayOut::through_assembly(&name.assembly))
        }
        Resolved::Defined(Origin::Game(_), ty) => closed::type_way_out(
            &world
                .game
                .api()
                .full_name(world.game.origin(&ty)?)
                .to_string(),
        ),
        Resolved::Defined(Origin::Patchbay(_), ty) => is_raw_interop(&ty).then_some(WayOut::Native),
        _ => None,
    }
}

fn is_raw_interop(ty: &TypeDef) -> bool {
    let name = ty.full_name().strip_prefix("Patchbay.Interop.");
    name.is_some_and(|name| !SAFE_INTEROP.contains(&name.split('+').next().unwrap_or(name)))
}

fn dll_of(used: &MemberUse) -> Option<usize> {
    used.places.first().map(|place| place.dll)
}

fn used_member(world: &World, used: &MemberUse, found: &Found) -> Option<Reason> {
    let member = &used.member;
    let mut places = used.places.clone();
    let way = match found {
        Found::Framework(declaring) => {
            // The type it is inherited from counts as well: `MyReader : StreamReader`.
            let named = member
                .declaring_name()
                .filter(|name| matches!(world.resolve(name), Resolved::Framework));
            let way = [named, Some(declaring)]
                .into_iter()
                .flatten()
                .find_map(|ty| {
                    member_way_out(&ty.name, &member.name, &member.signature)
                        .or_else(|| known_type_way_out(&ty.name))
                        .or_else(|| WayOut::through_assembly(&ty.assembly))
                })?;
            let is_helper = |place: &Place| {
                let flow = Flow::new(world, &world.subject.dlls[place.dll].assembly);
                flow.is_helper(place.owner)
            };
            if way == WayOut::Native && !places.is_empty() {
                places.retain(|place| !is_helper(place));
                if places.is_empty() {
                    return None;
                }
            }
            way
        }
        Found::Method(Origin::Game(_), method) => way_through_game(world, method)?,
        Found::Method(Origin::Patchbay(_), method) => {
            let ty = method.declaring_type();
            let is_raw = match (ty.full_name(), method.name()) {
                ("Patchbay.Interop.ObjectPointer", ".ctor") => true,
                // The memory can be gone before the span is.
                ("Patchbay.Interop.Il2CppArray`1", "AsSpan") => true,
                _ => is_raw_interop(&ty),
            };
            is_raw.then_some(WayOut::Native)?
        }
        // An address in a struct of the game. Whoever can write it decides where the game looks.
        Found::Field(Origin::Game(_), field) => {
            let has_address = matches!(&member.signature, MemberSig::Field(ty) if has_address(ty));
            let ty = member
                .declaring_name()
                .and_then(|name| way_to_type(world, name));
            ty.or((has_address && !field.is_static()).then_some(WayOut::Native))?
        }
        _ => return None,
    };
    let ty = member
        .declaring_name()
        .map(|name| short_name(&name.name))
        .unwrap_or_default();
    let what = match member.name.as_str() {
        ".ctor" => format!("creates `{ty}`"),
        name => format!("uses `{ty}.{}`", crate::references::describe(name).1),
    };
    Some(Reason { way, what, places })
}

fn has_address(ty: &Ty) -> bool {
    has_pointer(ty) || matches!(ty.unmodified(), Type::IntPtr | Type::UIntPtr)
}

/// Where a method of the bindings leads.
fn way_through_game(world: &World, method: &Method) -> Option<WayOut> {
    let game = world.game;
    let api = game.api();
    let ty = game.origin(&method.declaring_type())?;
    let signature = game.bindings().name_method(&method.signature().ok()?);
    let part = match game.member(method)? {
        GameMember::Method(index) => Part::Method(&api.ty(ty).methods[index as usize]),
        GameMember::Field(index) => {
            let field = &api.ty(ty).fields[index as usize];
            if method.name().starts_with("set_") {
                Part::Set(field)
            } else {
                Part::Get(field)
            }
        }
    };
    closed::member_way_out(api, ty, part, &signature)
}

/// A patch that watches does not lead anywhere, but in some parts it would see secrets.
/// One that does more could tell the game which file to write.
fn way_through_patch(world: &World, patch: &Patch) -> Option<Reason> {
    let game = world.game;
    let (way, verb) = if patch.can_change {
        let method = game.bindings().method(patch.binding)?;
        let signature = game.bindings().name_method(&method.signature().ok()?);
        let target = game.method_def(patch.target);
        (
            closed::patch_way_out(game.api(), patch.target.ty, target, &signature)?,
            "changes",
        )
    } else {
        let target = game.method_def(patch.target);
        (
            closed::watch_way_out(game.api(), patch.target.ty, target, &patch.sees)?,
            "watches",
        )
    };
    let what = format!("{verb} `{}` with a patch", patch.method);
    Some(Reason {
        way,
        what,
        places: vec![patch.place],
    })
}

/// What a DLL itself contains.
fn own_code(
    world: &World,
    dll: usize,
    assembly: &Assembly,
    reasons: &mut Vec<Reason>,
    unreadable: &mut Vec<Unreadable>,
) {
    let mut add = |way, what: String, owner, offset| {
        reasons.push(Reason {
            way,
            what,
            places: vec![Place { dll, owner, offset }],
        });
    };
    if assembly.row_count(Table::ExportedType) > 0 {
        add(
            WayOut::Dynamic,
            "passes on types of other assemblies as its own".to_owned(),
            Token::ASSEMBLY,
            0,
        );
    }
    // The others are named with the method that calls them.
    let imported: HashSet<_> = assembly
        .methods()
        .filter_map(|method| method.pinvoke())
        .map(|import| import.library)
        .collect();
    for library in assembly
        .native_libraries()
        .filter(|library| !imported.contains(library))
    {
        add(
            WayOut::Native,
            format!("names the native library `{library}`"),
            Token::ASSEMBLY,
            0,
        );
    }
    match json::unfit_uses(world, assembly) {
        Ok(found) => {
            for (call, part) in found {
                let (owner, offset) = first_call(assembly, call).unwrap_or((Token::ASSEMBLY, 0));
                let what = format!(
                    "uses JSON with {part}, but that is only for data in classes of your own"
                );
                add(WayOut::Dynamic, what, owner, offset);
            }
        }
        Err(error) => {
            unreadable.push(Unreadable {
                place: Place {
                    dll,
                    owner: Token::ASSEMBLY,
                    offset: 0,
                },
                error,
            });
        }
    }
    let flow = Flow::new(world, assembly);
    // With types nobody knows, the code cannot be followed, and the mod does not start anyway.
    let is_complete = assembly.tokens(Table::TypeRef).all(|token| {
        assembly
            .type_name(token)
            .is_none_or(|name| !matches!(world.resolve(name), Resolved::NoAssembly))
    });
    for ty in assembly.types() {
        let name = ty.full_name();
        // .NET recognises some attributes by their name alone, no matter who defines them.
        if let Some(way) = type_way_out(name)
            .filter(|_| name.starts_with("System.") && name.ends_with("Attribute"))
        {
            add(
                way,
                format!("defines `{name}`, which changes what .NET allows"),
                ty.token(),
                0,
            );
        }
        if ty.flags() & IMPORTED != 0 {
            let what = format!(
                "defines `{}`, which stands for a part of Windows",
                short_name(name)
            );
            add(WayOut::Native, what, ty.token(), 0);
        }
        if flow.has_overlapping_fields(&ty) {
            let what = format!("puts objects in the same place of `{}`", short_name(name));
            add(WayOut::Native, what, ty.token(), 0);
        }
    }
    for method in assembly.methods() {
        if let Some(what) = native_method(&method) {
            // It has no lines itself, but whoever calls it does.
            let (owner, offset) =
                first_call(assembly, method.token()).unwrap_or((method.token(), 0));
            add(WayOut::Native, what, owner, offset);
            continue;
        }
        if !is_complete {
            continue;
        }
        match flow.check(&method) {
            Ok(None) => {}
            Ok(Some(problem)) => add(
                WayOut::Native,
                format!(
                    "{} in `{}`",
                    problem.reason,
                    crate::report::method_label(&method)
                ),
                method.token(),
                problem.offset,
            ),
            Err(error) => {
                unreadable.push(Unreadable {
                    place: Place {
                        dll,
                        owner: method.token(),
                        offset: 0,
                    },
                    error,
                });
            }
        }
    }
}

fn first_call(assembly: &Assembly, called: Token) -> Option<(Token, u32)> {
    assembly.methods().find_map(|method| {
        let body = method.body().ok()??;
        let call = body
            .instructions
            .iter()
            .find(|instruction| instruction.operand == Operand::Token(called))?;
        Some((method.token(), call.offset))
    })
}

/// Methods whose code is somewhere else.
fn native_method(method: &Method) -> Option<String> {
    if let Some(import) = method.pinvoke() {
        return Some(format!(
            "calls `{}` in the native library `{}`",
            import.entry_point, import.library
        ));
    }
    if method.flags() & ABSTRACT != 0 || matches!(method.body(), Ok(Some(_)) | Err(_)) {
        return None;
    }
    // .NET writes their code, which is not native but closed as well, for another reason.
    let is_accessor = method.attributes().any(|attribute| {
        attribute.type_name().is_ok_and(|name| {
            &*name.name == "System.Runtime.CompilerServices.UnsafeAccessorAttribute"
        })
    });
    let is_delegate =
        method.impl_flags() & BY_RUNTIME == BY_RUNTIME && is_delegate(&method.declaring_type());
    (!is_delegate && !is_accessor).then(|| {
        format!(
            "has the method `{}`, whose code is not in the DLL",
            method.name()
        )
    })
}

fn is_delegate(ty: &TypeDef) -> bool {
    // A sealed class with nothing but the four methods .NET provides.
    ty.fields().next().is_none()
        && ty.methods().all(|method| {
            matches!(
                method.name(),
                ".ctor" | "Invoke" | "BeginInvoke" | "EndInvoke"
            )
        })
}
