//! Whoever builds Patchbay from its sources has no `Patchbay.Game.dll` yet, because it is compiled
//! against the bindings. So `patchbay bindings` has to work with the two DLLs cargo puts next to it.
//!
//! The command starts the game. Here that is an invented one: this program under another name, which
//! is why it has a `main` of its own.

use patchbay_core::{Home, files, steam};
use patchbay_gameapi::{Assembly, Build, GameApi, TypeDef, TypeKind};
use std::path::Path;
use std::process::Command;
use std::{env, fs};

const GAME: &str = "StageTour.exe";
/// What the invented game finds out about itself, next to it.
const RESULT: &str = "result";

fn main() {
    if let Some(instance) =
        env::args().find_map(|text| text.strip_prefix("--patchbay=").map(str::to_owned))
    {
        return play(&instance);
    }
    if steam::is_running() {
        println!("skipped: the real game is running, so Patchbay does not start another one");
        return;
    }
    a_build_without_the_other_files_makes_the_bindings();
    println!("test a_build_without_the_other_files_makes_the_bindings ... ok");
}

/// What `version.dll` and the loader do in the real game.
fn play(instance: &str) {
    let value = |file: &Path, key: &str| {
        let text = fs::read_to_string(file).unwrap();
        text.lines()
            .find_map(|line| line.strip_prefix(key))
            .unwrap()
            .to_owned()
    };
    let program = env::current_exe().unwrap();
    let home = Home::new(value(&program.with_file_name("patchbay.ini"), "home=")).unwrap();
    let start = home.launch_file(instance);
    assert!(Path::new(&value(&start, "loader=")).is_file());
    let plan = fs::read(value(&start, "plan=")).unwrap();
    let plan: serde_json::Value = serde_json::from_slice(&plan).unwrap();
    assert_eq!(plan["mode"]["kind"], "index");
    let output = plan["mode"]["output"].as_str().unwrap();
    fs::copy(program.with_file_name(RESULT), output).unwrap();
}

fn a_build_without_the_other_files_makes_the_bindings() {
    let folder = tempfile::tempdir().unwrap();
    let write = |path: &str, content: &[u8]| {
        files::write_atomic(&folder.path().join(path), content).unwrap()
    };
    write(
        "target/release/patchbay.exe",
        &fs::read(env!("CARGO_BIN_EXE_patchbay")).unwrap(),
    );
    write(
        &format!("game/{GAME}"),
        &fs::read(env::current_exe().unwrap()).unwrap(),
    );
    write("game/GameAssembly.dll", b"no code");
    write(
        "game/StageTour_Data/il2cpp_data/Metadata/global-metadata.dat",
        b"no metadata",
    );
    let api = invented_api(b"no code", b"no metadata");
    write(&format!("game/{RESULT}"), &api.to_bytes());

    let home = Home::new(folder.path().join("home")).unwrap();
    let bindings = home.bindings(&api.build.id());
    let run = |expected: i32| {
        let output = Command::new(folder.path().join("target/release/patchbay.exe"))
            .arg("--home")
            .arg(home.folder())
            .arg("--game")
            .arg(folder.path().join("game"))
            .arg("bindings")
            .output()
            .unwrap();
        let text = [&output.stdout[..], &output.stderr[..]].concat();
        let text = String::from_utf8_lossy(&text).into_owned();
        assert_eq!(output.status.code(), Some(expected), "{text}");
        text
    };

    assert!(run(1).contains("PB6010"), "it needs at least these two");
    assert!(!folder.path().join("game/version.dll").exists());
    write("target/release/patchbay_loader.dll", b"loader");
    write("target/release/version.dll", b"patchbay_loader_start");
    let output = run(0);
    assert!(
        output.contains("Installed: version.dll") && output.contains(&*bindings.to_string_lossy()),
        "{output}"
    );
    assert!(bindings.is_file() && folder.path().join("game/version.dll").is_file());

    // The game was looked at, so this neither starts it nor changes its folder again.
    for file in [RESULT, "version.dll"] {
        fs::remove_file(folder.path().join("game").join(file)).unwrap();
    }
    fs::remove_file(&bindings).unwrap();
    run(0);
    assert!(bindings.is_file() && !folder.path().join("game/version.dll").exists());
}

/// A game with one class.
fn invented_api(code: &[u8], metadata: &[u8]) -> GameApi {
    let object = TypeDef {
        assembly: 0,
        index: 0,
        namespace: 1,
        name: 2,
        declaring: None,
        parent: None,
        interfaces: vec![],
        flags: 1,
        kind: TypeKind::Class,
        generics: vec![],
        size: 0,
        fields: vec![],
        methods: vec![],
        properties: vec![],
        events: vec![],
    };
    GameApi {
        build: Build {
            game_assembly: files::sha256(code),
            metadata: files::sha256(metadata),
            unity: "6000.3.19f1".to_owned(),
        },
        strings: ["mscorlib", "System", "Object"].map(str::to_owned).to_vec(),
        signatures: vec![],
        assemblies: vec![Assembly {
            name: 0,
            first_type: 0,
            type_count: 1,
        }],
        types: vec![object],
    }
}
