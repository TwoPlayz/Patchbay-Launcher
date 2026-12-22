//! Types of the mod where the game needs its own. It only knows what it was built with: a class of the
//! mod that derives from one of the game is an ordinary object of the base class to it, and the runtime
//! refuses to look for the others (`GameClass.Find` in `managed/Patchbay`).

use crate::report::{Place, Report};
use crate::types::{self, Ty, display, short_name};
use crate::world::{Origin, Resolved, World};
use patchbay_clr::{Assembly, Member, Operand, Table, Token, Type, TypeName};
use patchbay_core::diagnostic::{Diagnostic, Severity, codes};
use std::collections::{BTreeMap, HashMap};

const OBJECT: &str = "Patchbay.Interop.Il2CppObject";
const FOR_BEHAVIOURS: &str =
    "the game cannot create classes of a mod; use Events.Update or StartCoroutine of the mod class";

pub fn check(world: &World, report: &mut Report) {
    // By message, with all places.
    let mut arguments: BTreeMap<String, (Diagnostic, Vec<Place>)> = BTreeMap::new();
    for (index, dll) in world.subject.dlls.iter().enumerate() {
        check_bases(world, index, &dll.assembly, report);
        let mut known: HashMap<Token, Vec<Diagnostic>> = HashMap::new();
        for method in dll.assembly.methods() {
            let Ok(Some(body)) = method.body() else {
                continue;
            };
            for instruction in &body.instructions {
                let Operand::Token(token) = instruction.operand else {
                    continue;
                };
                if !matches!(token.table(), Some(Table::MemberRef | Table::MethodSpec)) {
                    continue;
                }
                let problems = known.entry(token).or_insert_with(|| {
                    dll.assembly
                        .resolve_member(token)
                        .map(|member| own_arguments(world, &member))
                        .unwrap_or_default()
                });
                let place = Place {
                    dll: index,
                    owner: method.token(),
                    offset: instruction.offset,
                };
                for problem in problems {
                    let same = arguments.entry(problem.message.clone());
                    same.or_insert_with(|| (problem.clone(), Vec::new()))
                        .1
                        .push(place);
                }
            }
        }
    }
    for (problem, places) in arguments.into_values() {
        report.add_at(problem, &places);
    }
}

fn check_bases(world: &World, dll: usize, assembly: &Assembly, report: &mut Report) {
    for ty in assembly.types() {
        let base = ty.base().and_then(|base| assembly.resolve_type(base).ok());
        let Some(base) = base
            .as_ref()
            .and_then(Type::name)
            .filter(|base| is_of_game(world, base))
        else {
            continue;
        };
        let (name, base) = (short_name(ty.full_name()), short_name(&base.name));
        let help = if is_behaviour(world, &TypeName::new(assembly.name(), ty.full_name())) {
            FOR_BEHAVIOURS
        } else {
            "patch the methods of the game's class to change what it does, or keep its object in a field"
        };
        let message =
            format!("`{name}` derives from `{base}`, but the game will never call its methods");
        let place = Place {
            dll,
            owner: ty.token(),
            offset: 0,
        };
        report.add_at(
            Diagnostic::new(&codes::OWN_CLASS_OF_GAME, message).help(help),
            &[place],
        );
    }
}

/// A problem for every type of a mod among the arguments of a generic type or method of the game.
fn own_arguments(world: &World, member: &Member) -> Vec<Diagnostic> {
    let Some(declaring) = member.declaring_name() else {
        return Vec::new();
    };
    let is_object = world.is_patchbay(declaring, OBJECT);
    if !is_object
        && !is_of_game(world, declaring)
        && !world.is_patchbay(declaring, "Patchbay.Interop.Il2CppArray`1")
    {
        return Vec::new();
    }
    let of_type: &[Ty] = match member.declaring.unmodified() {
        Type::Generic { arguments, .. } => arguments,
        _ => &[],
    };
    let owner = short_name(&declaring.name);
    let method = format!("{owner}.{}", member.name);
    let mut found = Vec::new();
    for (user, arguments) in [(&owner, of_type), (&method, &member.generic_arguments)] {
        for ty in arguments {
            // `Il2CppObject` leaves an object the mod made as it is, and asks the game about all others.
            if is_object
                && ty.name().is_some_and(|name| is_of_mod(world, name))
                && is_below(world, ty, OBJECT)
            {
                found.extend(own_object(&member.name, ty));
                continue;
            }
            types::names(ty, &mut |name, _| {
                if !is_of_mod(world, name) {
                    return;
                }
                let help = if is_behaviour(world, name) {
                    FOR_BEHAVIOURS
                } else {
                    "use what .NET has for types of a mod, such as List<T>, and a type of the game here"
                };
                let name = short_name(&name.name);
                found.push(wrong(
                    format!("`{name}` is not a type of the game, so `{user}` cannot use it"),
                    help,
                ));
            });
        }
    }
    found
}

/// `Il2CppObject.Is<Glow>()` and its relatives, where Glow derives from a class of the game.
fn own_object(member: &str, ty: &Ty) -> Option<Diagnostic> {
    let name = display(ty);
    let start = format!("`{name}` is not a type of the game, so `Il2CppObject.{member}`");
    let sometimes = |help: String| {
        wrong(
            format!("{start} fails for every object the mod did not make itself"),
            &help,
        )
        .severity(Severity::Warning)
    };
    let never = |help: String| wrong(format!("{start} cannot use it"), &help);
    match member {
        "Box" => None,
        "As" => Some(sometimes(format!(
            "write `as {name}`, which gives null for the others"
        ))),
        "Cast" => Some(sometimes(format!(
            "write `({name})` in front of the object, C# knows its own classes"
        ))),
        "Is" => Some(never(format!(
            "write `is {name}`, C# knows its own classes"
        ))),
        _ => Some(never(format!(
            "write `as {name}`, C# knows its own classes"
        ))),
    }
}

fn wrong(message: String, help: &str) -> Diagnostic {
    Diagnostic::new(&codes::OWN_TYPE_IN_GAME, message).help(help)
}

fn is_of_mod(world: &World, name: &TypeName) -> bool {
    matches!(
        world.resolve(name),
        Resolved::Defined(Origin::Own(_) | Origin::Dependency(_), _)
    )
}

/// Whether a type derives from one of Patchbay's.
fn is_below(world: &World, ty: &Ty, base: &str) -> bool {
    world
        .bases(ty)
        .iter()
        .filter_map(Type::name)
        .any(|name| world.is_patchbay(name, base))
}

fn is_of_game(world: &World, name: &TypeName) -> bool {
    matches!(world.resolve(name), Resolved::Defined(Origin::Game(_), _))
}

/// Whether Unity would call `Update` and the like in a class of the game with this base.
fn is_behaviour(world: &World, name: &TypeName) -> bool {
    let bases = world.bases(&Type::Class(name.clone()));
    let mut bases = bases.iter().filter_map(Type::name);
    bases.any(|base| &*base.name == "UnityEngine.MonoBehaviour" && is_of_game(world, base))
}
