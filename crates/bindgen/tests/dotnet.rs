//! Lets .NET judge the bindings. Needs the SDK in `.dotnet` and takes a while, so it only runs when
//! asked: `cargo test --release -p patchbay-bindgen --test dotnet -- --ignored --nocapture`.

#[path = "support/game.rs"]
mod game;

use patchbay_gameapi::GameApi;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

fn repository() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
}

/// An empty folder for one test. Tests run at the same time.
fn fresh_folder(test: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
    if folder.exists() {
        fs::remove_dir_all(&folder).unwrap();
    }
    fs::create_dir_all(&folder).unwrap();
    folder
}

fn dotnet(arguments: &[&str]) -> String {
    let output = Command::new(repository().join(".dotnet/dotnet.exe"))
        .args(arguments)
        .envs([
            ("DOTNET_NOLOGO", "1"),
            ("DOTNET_CLI_TELEMETRY_OPTOUT", "1"),
            ("DOTNET_GENERATE_ASPNET_CERTIFICATE", "false"),
        ])
        .output()
        .expect("the SDK in .dotnet");
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "dotnet {arguments:?} failed:\n{text}{error}"
    );
    text
}

/// Builds a project into `artifacts` and returns the path of its DLL.
fn build(project: &Path, artifacts: &Path, options: &[&str]) -> String {
    let mut arguments = vec![
        "build",
        project.to_str().unwrap(),
        "-c",
        "Release",
        "--artifacts-path",
    ];
    arguments.push(artifacts.to_str().unwrap());
    arguments.extend(options);
    dotnet(&arguments);
    let name = project.file_stem().unwrap().to_str().unwrap();
    artifacts
        .join(format!("bin/{name}/release/{name}.dll"))
        .to_str()
        .unwrap()
        .to_owned()
}

fn check(test: &str, api: &GameApi) -> (PathBuf, String, String) {
    let folder = fresh_folder(test);
    let bindings = folder.join("StageTour.dll");
    let started = Instant::now();
    let result = patchbay_bindgen::generate(api).unwrap();
    println!(
        "{test}: {} bytes in {:.2?}",
        result.dll.len(),
        started.elapsed()
    );
    fs::write(&bindings, result.dll).unwrap();
    let bindings = bindings.to_str().unwrap().to_owned();
    let patchbay = build(
        &repository().join("managed/Patchbay/Patchbay.csproj"),
        &folder,
        &[],
    );
    let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/dotnet");
    let harness = build(&own.join("Harness/Harness.csproj"), &folder, &[]);
    print!("{test}: {}", dotnet(&[&harness, &bindings, &patchbay]));
    (folder, bindings, patchbay)
}

#[test]
#[ignore = "needs the .NET SDK"]
fn dotnet_accepts_the_made_up_game() {
    check("made-up", &game::api());
}

#[test]
#[ignore = "needs the .NET SDK and the index of the game in .dev/index.pbapi"]
fn dotnet_accepts_the_real_game_and_mods_compile() {
    let api = GameApi::read(&repository().join(".dev/index.pbapi")).unwrap();
    let (folder, bindings, patchbay) = check("real", &api);
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/dotnet/Mod/Mod.csproj");
    let options = [
        format!("-p:Bindings={bindings}"),
        format!("-p:Patchbay={patchbay}"),
    ];
    build(&example, &folder, &options.each_ref().map(String::as_str));
}

/// Plays the fake game of `managed/Patchbay.Tests` with generated bindings in place of those
/// written by hand: calls, fields, delegates and patches must work the same.
#[test]
#[ignore = "needs the .NET SDK"]
fn the_runtime_works_with_generated_bindings() {
    let folder = fresh_folder("fake-game");
    copy(&repository().join("managed"), &folder);
    let tests = folder.join("Patchbay.Tests");
    // The generated bindings have overloads where those written by hand have numbered names.
    for file in ["FakeGame/Bindings.cs", "InteropTests.cs", "PatchTests.cs"] {
        let file = tests.join(file);
        fs::write(
            &file,
            fs::read_to_string(&file)
                .unwrap()
                .replace("Score_2", "Score"),
        )
        .unwrap();
    }
    dotnet(&["build", tests.to_str().unwrap(), "-c", "Release"]);
    let output = "bin/Release/net10.0";
    let bindings = tests.join(format!("FakeGame/{output}/StageTour.dll"));
    assert!(bindings.exists());
    fs::write(
        bindings,
        patchbay_bindgen::generate(&game::api()).unwrap().dll,
    )
    .unwrap();

    let program = tests.join(format!("{output}/Patchbay.Tests.exe"));
    let result = Command::new(program)
        .env("DOTNET_ROOT", repository().join(".dotnet"))
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&result.stdout);
    println!("{report}");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

/// Copies sources without what earlier builds left there.
fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().map(Result::unwrap) {
        let target = to.join(entry.file_name());
        if !entry.file_type().unwrap().is_dir() {
            fs::copy(entry.path(), target).unwrap();
        } else if entry.file_name() != "bin" && entry.file_name() != "obj" {
            copy(&entry.path(), &target);
        }
    }
}
