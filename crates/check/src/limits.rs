//! What mods owe to players: hands off online play, and saying when a mod changes the game for the
//! whole party or uses the internet.

use crate::patches::Patch;
use crate::policy::{GameName, Touch};
use crate::report::{Place, Report};
use crate::types::{Sig, short_name};
use crate::uses::Uses;
use crate::world::{Found, Origin, Resolved, World};
use patchbay_bindgen::GameMember;
use patchbay_clr::{Method, Type, TypeDef};
use patchbay_core::diagnostic::{Diagnostic, codes};
use patchbay_core::manifest::Side;
use patchbay_gameapi::{GameApi, SigId, TypeId, TypeKind, TypeSig};

/// `found` belongs to `uses.members`.
pub fn check(world: &World, uses: &Uses, found: &[Found], patches: &[Patch], report: &mut Report) {
    let mut play = Vec::new();
    for used in &uses.types {
        // With a member it is reported there.
        let is_explained = || {
            uses.members
                .iter()
                .any(|member| member.member.declaring_name() == Some(&used.name))
        };
        match world.resolve(&used.name) {
            Resolved::Defined(Origin::Patchbay(_), ty) if !is_open_type(&ty) && !is_explained() => {
                report.add_at(inside(&short_name(ty.full_name())), &used.places);
            }
            Resolved::Defined(Origin::Game(_), ty) if !is_explained() => {
                let Some(id) = world.game.origin(&ty) else {
                    continue;
                };
                // The name of what is patched is not a use of its own.
                let is_target = patches.iter().any(|patch| patch.target.ty == id);
                if is_of_service(world.game.api(), id) && !is_target {
                    let shown = short_name(ty.full_name());
                    report.add_at(
                        out_of_reach("uses", &shown, "the game's online service"),
                        &used.places,
                    );
                }
            }
            _ => {}
        }
    }
    for (used, found) in uses.members.iter().zip(found) {
        let member = &used.member.name;
        match found {
            Found::Method(Origin::Game(bindings), method) => {
                let Ok(signature) = method.signature() else {
                    continue;
                };
                let signature: Sig = bindings.name_method(&signature);
                let touch = Touch::Call {
                    returns_nothing: signature.ret == Type::Void,
                };
                judge(world, method, touch, &used.places, &mut play, report);
            }
            // Its assembly allows some of Patchbay's own parts to look inside, but no mod.
            Found::Method(Origin::Patchbay(_), method)
                if !is_open(method.flags(), &method.declaring_type()) =>
            {
                report.add_at(
                    inside_member(&method.declaring_type(), member),
                    &used.places,
                );
            }
            Found::Field(Origin::Patchbay(_), field)
                if !is_open(field.flags(), &field.declaring_type()) =>
            {
                report.add_at(inside_member(&field.declaring_type(), member), &used.places);
            }
            _ => {}
        }
    }
    for patch in patches {
        let Some(method) = bindings_method(world, patch) else {
            continue;
        };
        judge(
            world,
            &method,
            Touch::Patch {
                can_change: patch.can_change,
            },
            &[patch.place],
            &mut play,
            report,
        );
    }
    check_side(world, play, report);
    check_internet(world, uses, report);
}

/// The sites in the manifest are what players see, and all that Patchbay connects to.
fn check_internet(world: &World, uses: &Uses, report: &mut Report) {
    const PARTS: &[&str] = &["Patchbay.ModInternet", "Patchbay.InternetSocket"];
    let used = uses.types.iter().filter(|used| {
        let is_patchbay = || {
            matches!(
                world.resolve(&used.name),
                Resolved::Defined(Origin::Patchbay(_), _)
            )
        };
        PARTS.contains(&&*used.name.name) && is_patchbay()
    });
    let used: Vec<_> = used.collect();
    let file = &world.subject.manifest;
    if used.is_empty() {
        if !file.manifest.hosts().is_empty() {
            let diagnostic = Diagnostic::new(
                &codes::INTERNET_UNUSED,
                "the mod lists sites, but nothing in it uses the internet",
            )
            .help("remove [internet] from patchbay.toml");
            report.add(file.locate(diagnostic, "internet", "hosts", None));
        }
    } else if file.manifest.hosts().is_empty() {
        let message =
            "the mod uses the internet, but patchbay.toml does not say where it connects to";
        let diagnostic = Diagnostic::new(&codes::INTERNET_UNDECLARED, message)
            .help("list the sites: [internet] hosts = [\"api.example.org\"]");
        let places: Vec<Place> = used
            .iter()
            .flat_map(|used| used.places.iter().take(1))
            .copied()
            .collect();
        report.add_at(diagnostic, &places);
    }
}

fn bindings_method<'a>(world: &World<'a>, patch: &Patch) -> Option<Method<'a>> {
    world.game.bindings().method(patch.binding)
}

fn judge(
    world: &World,
    method: &Method,
    touch: Touch,
    places: &[Place],
    play: &mut Vec<(String, Vec<Place>)>,
    report: &mut Report,
) {
    let game = world.game;
    let Some(ty) = game.origin(&method.declaring_type()) else {
        return;
    };
    let Some(member) = game.original_name(method) else {
        return;
    };
    let api = game.api();
    let full_name = api.full_name(ty);
    let name = GameName::new(&full_name, &member);
    let secret = || {
        let (params, given) = match game.member(method)? {
            GameMember::Method(index) => {
                let called = &api.ty(ty).methods[index as usize];
                (&called.params[..], called.ret)
            }
            GameMember::Field(index) => (&[][..], api.ty(ty).fields[index as usize].ty),
        };
        // A patch sees everything the method gets, and a listener what its events have.
        let is_patch = matches!(touch, Touch::Patch { .. });
        let shows = |wanted: &dyn Fn(TypeId) -> bool| {
            params
                .iter()
                .any(|param| holds(api, param.ty, !is_patch, wanted))
                || holds(api, given, false, wanted)
        };
        // Ids of friends are the same in all of the game, so they say more about somebody than the name.
        let is_id = |ty| *api.full_name(ty) == *"System.Guid";
        let is_named = is_patch
            && params
                .iter()
                .any(|param| name.is_secret(api.text(param.name)));
        if is_named || name.is_online() && shows(&is_id) {
            return Some("the player's account");
        }
        // Every object can be turned into text, and theirs would have it all.
        shows(&|ty| is_of_service(api, ty)).then_some("the game's online service")
    };
    let shown = format!(
        "{}.{}",
        short_name(method.declaring_type().full_name()),
        method.name()
    );
    if let Some(what) = name.out_of_reach(touch).or_else(secret) {
        let verb = if matches!(touch, Touch::Patch { .. }) {
            "patches"
        } else {
            "uses"
        };
        report.add_at(out_of_reach(verb, &shown, what), places);
    }
    if name.changes_play(touch) {
        play.push((shown, places.to_vec()));
    }
}

/// Whether a type is an object of the online service. Its enums only say how something is.
fn is_of_service(api: &GameApi, ty: TypeId) -> bool {
    api.ty(ty).kind != TypeKind::Enum && GameName::new(&api.full_name(ty), "").is_service()
}

/// Whether a type is a wanted one or contains one. `is_inside`: only the second.
fn holds(api: &GameApi, ty: SigId, is_inside: bool, wanted: &dyn Fn(TypeId) -> bool) -> bool {
    match api.sig(ty) {
        TypeSig::Named(ty) => !is_inside && wanted(*ty),
        TypeSig::Generic(ty, arguments) => {
            !is_inside && wanted(*ty)
                || arguments
                    .iter()
                    .any(|argument| holds(api, *argument, false, wanted))
        }
        TypeSig::ByRef(inner) | TypeSig::Array(inner) => holds(api, *inner, is_inside, wanted),
        _ => false,
    }
}

fn check_side(world: &World, play: Vec<(String, Vec<Place>)>, report: &mut Report) {
    let file = &world.subject.manifest;
    match file.manifest.side {
        Side::Client => {
            let Some((first, _)) = play.first() else {
                return;
            };
            let mut diagnostic = Diagnostic::new(
                &codes::SIDE_TOO_SMALL,
                format!("the mod changes what is played with `{first}`, but says that only its player needs it"),
            )
            .help("set `side = \"lobby\"` under [mod] in patchbay.toml");
            if play.len() > 1 {
                diagnostic = diagnostic.note(format!("it does so in {} ways", play.len()));
            }
            let places: Vec<Place> = play
                .iter()
                .flat_map(|(_, places)| places.iter().take(1))
                .copied()
                .collect();
            report.add_at(diagnostic, &places);
        }
        Side::Lobby => {
            // Content can be charts.
            if play.is_empty() && !world.subject.dlls.is_empty() {
                let diagnostic = Diagnostic::new(
                    &codes::SIDE_TOO_LARGE,
                    "nothing in the code changes what is played, but the mod says that the whole party needs it",
                )
                .help("set `side = \"client\"` under [mod], unless its content changes the songs");
                report.add(file.locate(diagnostic, "mod", "side", None));
            }
        }
    }
}

/// Public, or protected for derived classes.
fn is_open(flags: u16, ty: &TypeDef) -> bool {
    matches!(flags & 7, 4..=6) && is_open_type(ty)
}

fn is_open_type(ty: &TypeDef) -> bool {
    match ty.declaring_type() {
        Some(outer) => matches!(ty.flags() & 7, 2 | 4 | 7) && is_open_type(&outer),
        None => ty.flags() & 7 == 1,
    }
}

fn out_of_reach(verb: &str, shown: &str, what: &str) -> Diagnostic {
    let message = format!("the mod {verb} `{shown}`, which belongs to {what}");
    Diagnostic::new(&codes::FAIR_PLAY, message)
        .help("remove this: Patchbay keeps modded games away from it, so that mods stay welcome")
}

fn inside_member(ty: &TypeDef, member: &str) -> Diagnostic {
    inside(&format!("{}.{member}", short_name(ty.full_name())))
}

fn inside(name: &str) -> Diagnostic {
    Diagnostic::new(
        &codes::FAIR_PLAY,
        format!("the mod uses `{name}`, the inside of Patchbay"),
    )
    .help("use the public mod API; the inside is closed to mods and can change with every version")
}
