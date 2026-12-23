//! The stand-in for the bindings that `examples/reference` makes.

#[path = "../examples/reference/build.rs"]
mod build;
#[path = "../examples/reference/describe.rs"]
mod describe;
#[path = "support/game.rs"]
mod game;
#[path = "../examples/reference/uses.rs"]
mod uses;

use patchbay_bindgen::generate;
use patchbay_clr::{Assembly, AssemblyBuilder, Attribute, Method, MethodSig, Token, Type, TypeDef};
use std::collections::HashSet;
use uses::Uses;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const PUBLIC: u16 = 6;
const SPECIAL_NAME: u16 = 0x800;

fn bindings() -> Assembly {
    Assembly::parse(generate(&game::api()).unwrap().dll).unwrap()
}

/// Without the nameless one that every assembly starts with.
fn types(assembly: &Assembly) -> impl Iterator<Item = TypeDef<'_>> {
    assembly.types().skip(1)
}

/// Everything the compiler looks at, in an order that does not depend on the file.
fn shape(assembly: &Assembly, ty: TypeDef) -> Vec<String> {
    let resolve = |token| assembly.resolve_type(token).unwrap();
    let marks = |attributes: &mut dyn Iterator<Item = Attribute>| -> Vec<_> {
        attributes
            .map(|attribute| (attribute.type_name().unwrap(), attribute.values().unwrap()))
            .filter(|(name, _)| &*name.assembly == "System.Runtime")
            .collect()
    };
    let name = |method: Option<Method>| method.map(|method| method.name().to_owned());
    let mut lines = vec![format!(
        "type {:#x} {:?} {:?} {} {:?}",
        ty.flags(),
        ty.base().map(resolve),
        ty.layout(),
        ty.generic_params().count(),
        marks(&mut ty.attributes())
    )];
    lines.extend(ty.fields().map(|field| {
        format!(
            "field {} {:#x} {:?} {:?} {:?}",
            field.name(),
            field.flags(),
            assembly.name_type(&field.signature().unwrap()),
            field.constant().unwrap(),
            field.offset()
        )
    }));
    let methods = ty
        .methods()
        .filter(|method| method.flags() & 7 == PUBLIC)
        .map(|method| {
            let params: Vec<_> = method
                .params()
                .filter(|param| param.flags() != 0)
                .map(|param| {
                    let marks = marks(&mut param.attributes());
                    (param.sequence(), param.flags(), marks)
                })
                .collect();
            format!(
                "method {} {:#x} {} {:?} {params:?}",
                method.name(),
                // The made-up game does not mark all of its accessors as such.
                method.flags() & !SPECIAL_NAME,
                method.impl_flags(),
                assembly.name_method(&method.signature().unwrap())
            )
        });
    lines.extend(methods);
    lines.extend(ty.properties().map(|property| {
        let accessors = [property.getter(), property.setter()].map(name);
        format!("property {} {accessors:?}", property.name())
    }));
    lines.extend(ty.events().map(|event| {
        let accessors = [event.add(), event.remove()].map(name);
        let delegate = event.ty().map(resolve);
        format!("event {} {delegate:?} {accessors:?}", event.name())
    }));
    lines.sort();
    lines
}

#[test]
fn the_text_says_everything_the_compiler_looks_at() {
    let bindings = bindings();
    let methods = bindings
        .methods()
        .filter(|method| method.flags() & 7 == PUBLIC)
        .map(|method| method.token());
    let fields = bindings
        .types()
        .flat_map(|ty| ty.fields().collect::<Vec<_>>())
        .filter(|field| field.name() != "value__")
        .map(|field| field.token());
    let uses = Uses {
        types: types(&bindings).map(|ty| ty.token()).collect(),
        members: methods.chain(fields).collect(),
        ..Uses::default()
    };
    let text = describe::describe(&bindings, &uses, &HashSet::new()).unwrap();
    let built = Assembly::parse(build::build(&text).unwrap()).unwrap();
    assert_eq!(built.types().count(), bindings.types().count());
    let build = |assembly: &Assembly| {
        let values = assembly
            .attributes(Token::ASSEMBLY)
            .map(|attribute| attribute.values().unwrap());
        values.last()
    };
    assert_eq!(build(&built), build(&bindings));
    for ty in types(&bindings) {
        let name = ty.full_name();
        let same = built.find_type(name).unwrap_or_else(|| panic!("no {name}"));
        assert_eq!(shape(&built, same), shape(&bindings, ty), "{name}\n{text}");
    }
}

#[test]
fn only_what_a_program_uses_is_described() {
    let mut program = AssemblyBuilder::new("Program", [1, 0, 0, 0]);
    let stage_tour = program.assembly_ref("StageTour", [1, 0, 0, 0], &[]);
    let player = program.type_ref(stage_tour, "Game", "Player");
    program.type_ref(stage_tour, "Game", "Boss");
    let score = MethodSig::new(true, Type::I32, vec![Type::I32]);
    program.method_ref(player, "Score", score);
    let program = Assembly::parse(program.finish().unwrap()).unwrap();

    let sources = "
using Game;
[After(typeof(Player), nameof(Player.Move))]
[After(typeof(Boss), nameof(Boss.Describe))]
static void Add(Player player) => player.Score(value: (int) Mode.Hard);
";
    let bindings = bindings();
    let uses = Uses::find(&bindings, &[program], sources).unwrap();
    let words = HashSet::from(["value"]);
    let text = describe::describe(&bindings, &uses, &words).unwrap();
    // `Move` needs `Vector3`, which nothing else uses. `Score` has a second form, which the compiler
    // has to know to choose the same one.
    let expected = "
build 0000000000000000000000000000000000000000000000000000000000000000 1111111111111111111111111111111111111111111111111111111111111111

class Game.Boss : Game.Player
    string Describe()

enum Game.Mode : byte
    Hard = 7

class Game.Player : Patchbay.Interop.Il2CppObject
    int Score(int value)
    int Score(string value)
    nameof Move
";
    assert_eq!(text, expected);
    build::build(&text).unwrap();
}

#[test]
fn a_mistake_in_the_text_names_the_line() {
    for (text, expected) in [
        ("class A : B", "`class A : B`: there is no type `B`"),
        ("thing A", "`thing A`: this is no type"),
        (
            "class A : System.Object\n    void Go(int a b)",
            "`void Go(int a b)`: expected `, ` before ` b)`",
        ),
    ] {
        assert_eq!(build::build(text).unwrap_err().to_string(), expected);
    }
}
