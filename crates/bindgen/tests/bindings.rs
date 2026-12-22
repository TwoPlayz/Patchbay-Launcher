//! What the bindings of a made-up game look like to C#.

#[path = "support/game.rs"]
mod game;

use patchbay_bindgen::{GameMember, Reason, game_member, game_type, generate};
use patchbay_clr::{Assembly, Constant, Method, Type, TypeDef, TypeName, Value};
use patchbay_gameapi::GameApi;
use std::collections::HashSet;

fn bindings() -> Assembly {
    Assembly::parse(generate(&game::api()).unwrap().dll).unwrap()
}

fn show_type(ty: &Type<TypeName>) -> String {
    match ty {
        Type::Class(name) | Type::Value(name) => name.name.to_string(),
        Type::Generic {
            name, arguments, ..
        } => {
            format!(
                "{}<{}>",
                name.name,
                arguments
                    .iter()
                    .map(show_type)
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }
        Type::ByRef(target) => format!("ref {}", show_type(target)),
        Type::Array(element) => format!("{}[]", show_type(element)),
        Type::Modified { modifier, ty, .. } => format!("{} {}", modifier.name, show_type(ty)),
        Type::TypeParam(index) => format!("!{index}"),
        Type::MethodParam(index) => format!("!!{index}"),
        plain => format!("{plain:?}"),
    }
}

fn show_method(bindings: &Assembly, method: &Method) -> String {
    let signature = bindings.name_method(&method.signature().unwrap());
    let mut names: Vec<_> = method
        .params()
        .filter(|param| param.sequence() > 0)
        .collect();
    names.sort_by_key(|param| param.sequence());
    let params: Vec<_> = signature
        .params
        .iter()
        .zip(&names)
        .map(|(ty, param)| {
            let direction = ["", "in ", "out "][usize::from(param.flags() & 3)];
            format!("{direction}{} {}", show_type(ty), param.name())
        })
        .collect();
    let access = if method.flags() & 7 == 6 {
        ""
    } else {
        "protected "
    };
    let place = if method.is_static() { "static " } else { "" };
    format!(
        "{access}{place}{} {}({})",
        show_type(&signature.ret),
        method.name(),
        params.join(", ")
    )
}

/// The value of the `OriginalName` attribute, behind the member it belongs to.
fn original<'a>(attributes: impl Iterator<Item = patchbay_clr::Attribute<'a>>) -> String {
    attributes
        .filter(|attribute| {
            &*attribute.type_name().unwrap().name == "Patchbay.Interop.OriginalNameAttribute"
        })
        .map(|attribute| {
            format!(
                " [{}]",
                attribute.values().unwrap().positional[0].as_str().unwrap()
            )
        })
        .collect()
}

/// Everything in a type, one line each, in the order of the file.
fn describe(bindings: &Assembly, ty: &str) -> Vec<String> {
    let ty: TypeDef = bindings
        .find_type(ty)
        .unwrap_or_else(|| panic!("no type {ty}"));
    let base = ty
        .base()
        .map(|base| show_type(&bindings.resolve_type(base).unwrap()))
        .unwrap_or_default();
    let mut lines = vec![format!("base {base}{}", original(ty.attributes()))];
    if let Some((_, size)) = ty.layout() {
        lines.push(format!("size {size}"));
    }
    lines.extend(ty.fields().map(|field| {
        let field_type = show_type(&bindings.name_type(&field.signature().unwrap()));
        let value = match (field.constant().unwrap(), field.offset()) {
            (Some(value), _) => format!(" = {value:?}"),
            (None, Some(offset)) => format!(" at {offset}"),
            _ => String::new(),
        };
        format!(
            "field {field_type} {}{value}{}",
            field.name(),
            original(field.attributes())
        )
    }));
    let fields: HashSet<_> = ty
        .properties()
        .flat_map(|property| [property.getter(), property.setter()])
        .flatten()
        .filter(|method| matches!(game_member(bindings, method), Some(GameMember::Field(_))))
        .map(|method| method.token())
        .collect();
    for method in ty
        .methods()
        .filter(|method| !fields.contains(&method.token()))
    {
        lines.push(format!(
            "{}{}",
            show_method(bindings, &method),
            original(method.attributes())
        ));
    }
    for property in ty.properties() {
        let kind = if property
            .getter()
            .is_some_and(|getter| fields.contains(&getter.token()))
        {
            "game field"
        } else {
            "property"
        };
        let property_type = show_type(&bindings.name_type(&property.signature().unwrap().ty));
        lines.push(format!(
            "{kind} {property_type} {}{}",
            property.name(),
            original(property.attributes())
        ));
    }
    for event in ty.events() {
        let delegate = show_type(&bindings.resolve_type(event.ty().unwrap()).unwrap());
        lines.push(format!(
            "event {delegate} {}{}",
            event.name(),
            original(event.attributes())
        ));
    }
    lines
}

fn check(bindings: &Assembly, ty: &str, expected: &[&str]) {
    let lines = describe(bindings, ty);
    assert!(lines == expected, "{ty} is\n{}", lines.join("\n"));
}

const WRAPPER: &str = "Void .ctor(Patchbay.Interop.ObjectPointer pointer)";

#[test]
fn structs_without_references_have_the_layout_of_the_game() {
    let bindings = bindings();
    check(
        &bindings,
        "Shapes.Mixed",
        &[
            "base System.ValueType",
            "size 24",
            "field Bool _Ready_k__BackingField at 0 [<Ready>k__BackingField]",
            "field Char letter at 2",
            "field Game.Vector3 at at 4",
            "field IntPtr raw at 16",
            "field I16 Limit = I16(-3)",
            "field F32 Ratio = F32(0.5)",
            "field String Name = String(\"mixed\")",
            "Bool get_Ready()",
            "String ToString()",
            "property Bool Ready",
        ],
    );
}

#[test]
fn enums_keep_their_type_and_values() {
    check(
        &bindings(),
        "Game.Mode",
        &[
            "base System.Enum",
            "field U8 value__",
            "field Game.Mode Easy = U8(0)",
            "field Game.Mode Hard = U8(7)",
        ],
    );
}

#[test]
fn structs_with_references_become_classes() {
    check(
        &bindings(),
        "Game.HitInfo",
        &[
            "base Patchbay.Interop.Il2CppStruct",
            WRAPPER,
            "I32 Double()",
            "Void .ctor()",
            "game field String name",
            "game field I32 points",
            "game field Game.Vector3 at",
        ],
    );
}

#[test]
fn members_are_named_and_typed_by_the_contract() {
    let bindings = bindings();
    check(
        &bindings,
        "Shapes.Service",
        &[
            "base Patchbay.Interop.Il2CppObject",
            WRAPPER,
            "protected Void .ctor(Patchbay.Interop.Il2CppObject any)",
            "I32 get_Level()",
            "Void set_Level(I32 value)",
            "String get_Item(I32 index)",
            "Void System_IDisposable_Dispose() [System.IDisposable.Dispose]",
            "ref I32 Slot(I32 index)",
            "Void Look(in ref Game.Vector3 at, Patchbay.Interop.Il2CppObject param_1)",
            "Void add_Changed(Il2CppSystem.Action_1`1<I32> value)",
            "Void remove_Changed(Il2CppSystem.Action_1`1<I32> value)",
            "Void add_Moved(Shapes.Moved value)",
            "Void remove_Moved(Shapes.Moved value)",
            "Void subscribe_Changed(System.Action`1<I32> handler)",
            "Void unsubscribe_Changed(System.Action`1<I32> handler)",
            "Void subscribe_Moved(Shapes.Moved+Handler handler)",
            "Void unsubscribe_Moved(Shapes.Moved+Handler handler)",
            "property I32 Level",
            "property String Item",
            "game field I32 _Lost_k__BackingField [<Lost>k__BackingField]",
            "game field Patchbay.Interop.Il2CppObject Changed_2 [Changed]",
            "game field Patchbay.Interop.Il2CppObject hub",
            "event System.Action`1<I32> Changed",
            "event Shapes.Moved+Handler Moved",
        ],
    );
    check(
        &bindings,
        "Game.Boss",
        &["base Game.Player", WRAPPER, "String Describe()"],
    );
}

#[test]
fn delegates_convert_from_csharp_ones() {
    let bindings = bindings();
    check(
        &bindings,
        "Il2CppSystem.Func_2`2",
        &[
            "base Patchbay.Interop.Il2CppDelegate [Func`2]",
            WRAPPER,
            "!1 Invoke(!0 arg)",
            "static Il2CppSystem.Func_2`2<!0, !1> op_Implicit(System.Func`2<!0, !1> handler)",
        ],
    );
    check(
        &bindings,
        "Shapes.Moved+Handler",
        &[
            "base System.MulticastDelegate",
            "Void .ctor(Object object, IntPtr method)",
            "Void Invoke(in System.Runtime.InteropServices.InAttribute ref Game.Vector3 to, Bool fast)",
        ],
    );
}

#[test]
fn types_with_the_same_name_can_be_told_apart() {
    let bindings = bindings();
    check(
        &bindings,
        "Shapes.Twin",
        &["base Patchbay.Interop.Il2CppObject", WRAPPER],
    );
    check(
        &bindings,
        "Shapes.Twin_2",
        &["base Patchbay.Interop.Il2CppObject [Twin]", WRAPPER],
    );
    check(
        &bindings,
        "Shapes.Twin+_Start_d__1",
        &[
            "base System.ValueType [<Start>d__1]",
            "size 4",
            "field I32 __1__state at 0 [<>1__state]",
            "Void MoveNext()",
        ],
    );
}

#[test]
fn what_is_missing_is_reported() {
    let result = generate(&game::api()).unwrap();
    let skipped: Vec<_> = result
        .statistics
        .skipped
        .iter()
        .map(|skipped| (skipped.reason, skipped.member.as_str()))
        .collect();
    use Reason::*;
    assert_eq!(
        skipped,
        [
            (
                DelegateConstructor,
                "System.Action`1: void .ctor(object object, nint method)"
            ),
            (
                DelegateConstructor,
                "System.Func`2: void .ctor(object object, nint method)"
            ),
            (LeftOutValue, "Shapes.Service: void Use(Token secret)"),
            (ReturnsReference, "Shapes.Service: ref string TextSlot()"),
            (
                TypedReference,
                "Shapes.Service: void Vary(TypedReference list)"
            ),
            (SameConstructor, "Shapes.Service: void .ctor(Hub hub)"),
            (LeftOutValue, "Shapes.Service: Token secret"),
            (
                DelegateConstructor,
                "Shapes.Moved: void .ctor(object object, nint method)"
            ),
        ]
    );
    assert_eq!(result.statistics.types_left_out, 2);
    let bindings = Assembly::parse(result.dll).unwrap();
    assert!(
        bindings
            .types()
            .all(|ty| !ty.full_name().contains("Sentry"))
    );
}

#[test]
fn the_assembly_names_its_build() {
    let bindings = bindings();
    assert_eq!(
        (bindings.name(), bindings.version()),
        ("StageTour", [1, 0, 0, 0])
    );
    let build = bindings
        .attributes(patchbay_clr::Token::ASSEMBLY)
        .next()
        .unwrap();
    assert_eq!(
        &*build.type_name().unwrap().name,
        "Patchbay.Interop.GameBuildAttribute"
    );
    let hashes = ["0", "1"].map(|digit| Value::Constant(Constant::String(digit.repeat(64))));
    assert_eq!(build.values().unwrap().positional, hashes);
}

/// Follows every member back to the game and compares what is there. Returns how many there were.
fn check_way_back(api: &GameApi, dll: &[u8]) -> usize {
    let bindings = Assembly::parse(dll.to_vec()).unwrap();
    let mut found = 0;
    for ty in bindings.types() {
        let Some(id) = game_type(api, &ty) else {
            assert!(
                ty.full_name() == "<Module>" || ty.name() == "Handler",
                "{} has no origin",
                ty.full_name()
            );
            continue;
        };
        let def = api.ty(id);
        let mut seen = HashSet::new();
        for method in ty.methods() {
            let Some(member) = game_member(&bindings, &method) else {
                continue;
            };
            // A field has a getter and a setter. Nothing else may appear twice.
            assert!(
                seen.insert((member, method.name().starts_with("set_"))),
                "{}",
                method.full_name()
            );
            let (expected, params) = match member {
                GameMember::Method(index) => {
                    let game = &def.methods[index as usize];
                    (api.text(game.name), game.params.len())
                }
                GameMember::Field(index) => {
                    let field = &def.fields[index as usize];
                    (
                        api.text(field.name),
                        usize::from(method.name().starts_with("set_")),
                    )
                }
            };
            let name = method.name();
            let name = if let GameMember::Field(_) = member {
                &name[4..]
            } else {
                name
            };
            let clean: String = expected
                .chars()
                .map(|c| if c.is_alphanumeric() { c } else { '_' })
                .collect();
            assert!(
                name == expected
                    || name.starts_with(&clean)
                    || name.starts_with(&format!("_{clean}")),
                "{} stands for {expected}",
                method.full_name()
            );
            assert_eq!(
                method.signature().unwrap().params.len(),
                params,
                "{}",
                method.full_name()
            );
            found += 1;
        }
    }
    found
}

#[test]
fn every_member_leads_back_to_the_game() {
    let api = game::api();
    let result = generate(&api).unwrap();
    let found = check_way_back(&api, &result.dll);
    // Each field of a class has two accessors: seven of Player, three of HitInfo, three of Service.
    assert_eq!(found, result.statistics.methods + 2 * (7 + 3 + 3));
}

#[test]
fn the_same_index_gives_the_same_bytes() {
    assert_eq!(
        generate(&game::api()).unwrap(),
        generate(&game::api()).unwrap()
    );
}

/// Uses the index the loader has written for the real game, if there is one.
#[test]
#[ignore = "needs the index of the game in .dev/index.pbapi"]
fn the_real_game_works_too() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.dev/index.pbapi");
    let api = GameApi::read(&path).unwrap();
    let result = generate(&api).unwrap();
    assert!(result == generate(&api).unwrap(), "two runs differ");
    let found = check_way_back(&api, &result.dll);
    println!(
        "{} bytes, {found} members lead back to the game",
        result.dll.len()
    );
    assert!(found > 250_000);
}
