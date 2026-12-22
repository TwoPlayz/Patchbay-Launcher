//! From an empty folder to a mod that is ready to start, with the real program, SDK and compiler.
//!
//! It needs `.dev/index.pbapi`, which is made from the game's files and therefore not part of the
//! repository; without it the test only says so. The game itself is not needed and never started:
//! an invented game folder stands in for it, and the index is given the id of that one.

use patchbay_gameapi::{Constant, GameApi};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Many people have such letters in their name, and Windows puts it into the paths of their files.
const FOLDER: &str = "end to \u{e4}nd";
/// Stands in for the code of the game, before and after an update of it.
const GAME: [&[u8]; 2] = [b"no code", b"new code"];

fn repository() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
}

fn dotnet() -> Command {
    let mut command = Command::new(repository().join(".dotnet/dotnet.exe"));
    command
        .env("DOTNET_NOLOGO", "1")
        .env("DOTNET_CLI_TELEMETRY_OPTOUT", "1")
        .env("DOTNET_GENERATE_ASPNET_CERTIFICATE", "false");
    command
}

fn text(output: &Output) -> String {
    let all = [&output.stdout[..], &output.stderr[..]].concat();
    String::from_utf8_lossy(&all).replace("\r\n", "\n")
}

struct World {
    folder: PathBuf,
}

impl World {
    fn path(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    /// Runs the program in a folder and expects an exit code.
    fn run(&self, folder: &Path, expected: i32, arguments: &[&str]) -> String {
        let output = Command::new(env!("CARGO_BIN_EXE_patchbay"))
            .arg("--home")
            .arg(self.path("home"))
            .arg("--game")
            .arg(self.path("game"))
            .args(arguments)
            .current_dir(folder)
            // Where the SDK of this repository is found, as if it was installed.
            .env("PATH", repository().join(".dotnet"))
            .env_remove("PATCHBAY_REGISTRY_SECRET_KEY")
            .output()
            .unwrap();
        let text = text(&output);
        println!("> patchbay {}\n{text}", arguments.join(" "));
        assert_eq!(
            output.status.code(),
            Some(expected),
            "patchbay {}\n{text}",
            arguments.join(" ")
        );
        text
    }

    fn new() -> Option<Self> {
        let index = repository().join(".dev/index.pbapi");
        if !index.is_file() {
            println!("skipped: there is no {}", index.display());
            return None;
        }
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(FOLDER);
        if folder.exists() {
            fs::remove_dir_all(&folder).unwrap();
        }
        let world = Self { folder };

        let game = world.path("game");
        write(&game.join("StageTour.exe"), b"not a game");
        world.install_game(GAME[0]);
        let metadata = "StageTour_Data/il2cpp_data/Metadata/global-metadata.dat";
        write(&game.join(metadata), b"no metadata");

        let mut api = GameApi::read(&index).unwrap();
        api.build.game_assembly = patchbay_core::files::sha256(GAME[0]);
        api.build.metadata = patchbay_core::files::sha256(b"no metadata");
        write(&world.index(&api.build.id()), &api.to_bytes());
        world.create_components(&api);

        // The same game after an update that moved one value of an enum.
        let after = change_space_key(&mut api);
        write(&world.index(&after), &api.to_bytes());
        let bindings = patchbay_bindgen::generate(&api).unwrap().dll;
        let home = patchbay_core::Home::new(world.path("home")).unwrap();
        write(&home.bindings(&after), &bindings);
        Some(world)
    }

    fn install_game(&self, code: &[u8]) {
        write(&self.path("game/GameAssembly.dll"), code);
    }

    /// Builds a mod as an editor does. Returns whether that worked, and the messages.
    fn build_in_editor(&self, project: &Path) -> (bool, String) {
        // What it writes to the console is in the encoding of the console.
        let log = self.path("build.log");
        let output = dotnet()
            .args(["build", "-fl"])
            .arg(format!(
                "-flp:LogFile={};Encoding=UTF-8;Verbosity=minimal",
                log.display()
            ))
            .current_dir(project)
            .output()
            .unwrap();
        let messages = fs::read_to_string(log).unwrap();
        println!("> dotnet build\n{messages}");
        (output.status.success(), messages)
    }

    fn index(&self, build: &str) -> PathBuf {
        self.path("home")
            .join("games")
            .join(build)
            .join("index.pbapi")
    }

    /// What a release of Patchbay brings.
    fn create_components(&self, api: &GameApi) {
        let bindings = self.path("StageTour.dll");
        write(&bindings, &patchbay_bindgen::generate(api).unwrap().dll);
        let artifacts = self.path("artifacts");
        for project in [
            "managed/Patchbay.Game/Patchbay.Game.csproj",
            "sdk/Patchbay.Sdk.Generator/Patchbay.Sdk.Generator.csproj",
        ] {
            let output = dotnet()
                .arg("build")
                .arg(repository().join(project))
                .args(["-c", "Release", "--artifacts-path"])
                .arg(&artifacts)
                .arg(format!("-p:StageTour={}", bindings.display()))
                .output()
                .unwrap();
            assert!(output.status.success(), "{project}\n{}", text(&output));
        }
        let components = self.path("home").join("components").join(VERSION);
        let built = |project: &str| artifacts.join(format!("bin/{project}/release/{project}.dll"));
        copy(&built("Patchbay"), &components.join("Patchbay.dll"));
        copy(
            &built("Patchbay.Game"),
            &components.join("Patchbay.Game.dll"),
        );
        copy(
            &built("Patchbay.Sdk.Generator"),
            &components.join("sdk/Patchbay.Sdk.Generator.dll"),
        );
        for file in ["Patchbay.Sdk.props", "Patchbay.Sdk.targets"] {
            copy(
                &repository().join("sdk").join(file),
                &components.join("sdk").join(file),
            );
        }
        // The game is never started, so these are only looked at from outside.
        write(&components.join("version.dll"), b"patchbay_loader_start");
        write(&components.join("patchbay_loader.dll"), b"loader");
        write(&components.join("Patchbay.Runtime.dll"), b"runtime");
        let runtime = repository().join(".dotnet/shared/Microsoft.NETCore.App");
        let runtime = fs::read_dir(runtime)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        for entry in fs::read_dir(runtime).unwrap().map(Result::unwrap) {
            if entry
                .path()
                .extension()
                .is_some_and(|extension| extension == "dll")
            {
                copy(
                    &entry.path(),
                    &components.join("dotnet").join(entry.file_name()),
                );
            }
        }
    }
}

fn write(path: &Path, content: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn copy(from: &Path, to: &Path) {
    write(to, &fs::read(from).unwrap());
}

fn copy_folder(from: &Path, to: &Path) {
    for entry in fs::read_dir(from).unwrap().map(Result::unwrap) {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_folder(&entry.path(), &target);
        } else {
            copy(&entry.path(), &target);
        }
    }
}

/// Returns the id of the changed build.
fn change_space_key(api: &mut GameApi) -> String {
    let id = (0..api.types.len() as u32).find(|id| api.full_name(*id) == "UnityEngine.KeyCode");
    let id = id.unwrap() as usize;
    let space = api.strings.iter().position(|text| text == "Space").unwrap() as u32;
    let field = api.types[id]
        .fields
        .iter_mut()
        .find(|field| field.name == space)
        .unwrap();
    assert_eq!(field.constant, Some(Constant::Int(32)));
    field.constant = Some(Constant::Int(33));
    api.build.game_assembly = patchbay_core::files::sha256(GAME[1]);
    api.build.id()
}

fn replace(file: &Path, from: &str, to: &str) {
    let text = fs::read_to_string(file).unwrap();
    assert!(text.contains(from), "{from} is not in {}", file.display());
    fs::write(file, text.replace(from, to)).unwrap();
}

/// Line and column, counted from 1.
fn position(file: &Path, wanted: &str) -> (usize, usize) {
    let text = fs::read_to_string(file).unwrap();
    let (line, content) = text
        .lines()
        .enumerate()
        .find(|(_, line)| line.contains(wanted))
        .expect(wanted);
    (line + 1, content.find(wanted).unwrap() + 1)
}

#[test]
fn a_mod_goes_all_the_way() {
    let Some(world) = World::new() else { return };
    let root = world.folder.clone();
    let run = |expected: i32, arguments: &[&str]| world.run(&root, expected, arguments);

    // ---- Preparing ----
    assert!(
        run(1, &["doctor"]).contains("PB6011"),
        "there are no bindings yet"
    );
    let output = run(0, &["setup"]);
    let build = output
        .lines()
        .find_map(|line| line.strip_prefix("Build:"))
        .unwrap();
    let build = build.split_whitespace().next().unwrap().to_owned();
    assert!(world.path("game/version.dll").is_file() && world.path("game/patchbay.ini").is_file());
    assert!(run(0, &["bindings"]).contains(&build));
    let found = run(0, &["api", "loadingscreen"]);
    assert!(
        found.contains("void UpdateStatusText(string localizationKey, bool isInitialLoad)\n"),
        "it can be patched"
    );

    // ---- A new mod ----
    run(0, &["new", "zoe.fancy_glow"]);
    let project = world.path("FancyGlow");
    let source_name = "Sch\u{f6}nesLeuchten.cs";
    let source = project.join(source_name);
    fs::rename(project.join("FancyGlowMod.cs"), &source).unwrap();
    let author = |expected: i32, arguments: &[&str]| world.run(&project, expected, arguments);
    author(0, &["build"]);
    let changed = "was changed after the mod was compiled";
    let output = author(0, &["check"]);
    assert!(output.contains("No problems found") && !output.contains(changed));
    assert!(author(1, &["new", "zoe.inner"]).contains("would be inside the project"));
    let dll = fs::read(project.join("bin/FancyGlow.dll")).unwrap();
    assert!(
        !contains(&dll, FOLDER),
        "the mod must not tell where it was built"
    );

    // ---- A mistake ----
    let good = fs::read_to_string(&source).unwrap();
    replace(
        &source,
        "nameof(LoadingScreen.UpdateStatusText)",
        "\"UpdaetStatusText\"",
    );
    let (line, column) = position(&source, "[After(");
    assert!(
        author(0, &["check"]).contains(changed),
        "the DLL is still the good one"
    );
    let output = author(1, &["build"]);
    assert!(output.contains("error[PB3001]"));
    assert!(
        output.contains(&format!("{source_name}:{line}:")),
        "it shows the place"
    );
    assert!(
        output.contains("[After(typeof(LoadingScreen), \"UpdaetStatusText\")]"),
        "it shows the line"
    );
    assert!(output.contains("UpdateStatusText`"), "it has a suggestion");
    let (works, output) = world.build_in_editor(&project);
    let place = format!("{source_name}({line},{column}");
    assert!(!works && output.contains(&place) && output.contains("error PB3001"));
    assert!(
        !output.contains("MSB3073"),
        "no message about the program that checks"
    );

    // ---- What an editor would not notice by itself ----
    fs::write(&source, &good).unwrap();
    let (works, output) = world.build_in_editor(&project);
    assert!(works && !output.contains("warning"));
    world.install_game(GAME[1]);
    let (works, output) = world.build_in_editor(&project);
    assert!(works && output.contains("warning PB6011: the game was updated"));
    world.install_game(GAME[0]);
    replace(
        &project.join("Patchbay.Local.props"),
        "patchbay.exe",
        "moved.exe",
    );
    let (works, output) = world.build_in_editor(&project);
    assert!(!works && output.contains("Patchbay is no longer at"));

    // ---- A mod with the name of a class of the game ----
    run(0, &["new", "zoe.loading_screen"]);
    world.run(&world.path("LoadingScreen"), 0, &["build"]);

    // ---- An update of the game that changes what a mod uses ----
    run(0, &["new", "bob.space_key"]);
    let space_key = world.path("SpaceKey");
    let source = space_key.join("SpaceKeyMod.cs");
    replace(
        &source,
        "\"Hello, STAGE TOUR!\"",
        "$\"{(int)UnityEngine.KeyCode.Space}\"",
    );
    world.run(&space_key, 0, &["pack"]);
    let after = fs::read_dir(world.path("home/games")).unwrap().flatten();
    let after = after.map(|entry| entry.file_name().into_string().unwrap());
    let after = after
        .filter(|name| *name != build && name.len() == build.len())
        .max()
        .unwrap();
    let output = world.run(&space_key, 1, &["check", "--build", &after]);
    let (line, _) = position(&source, "KeyCode.Space");
    assert!(
        output.contains("error[PB2004]"),
        "the compiler has copied the old value"
    );
    assert!(output.contains(&format!("SpaceKeyMod.cs:{line}:")));
    let output = world.run(
        &space_key,
        1,
        &["check", "--build", &after, "--format", "json"],
    );
    let problems: Vec<serde_json::Value> = output
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(problems.iter().any(|problem| problem["code"] == "PB2004"));

    // ---- A mod that builds on another one ----
    let output = run(0, &["new", "ann.color_lib", "--folder", "color lib"]);
    assert!(output.contains("cd \"color lib\"\n"), "it can be copied");
    let library = world.path("color lib");
    let palette =
        "namespace AnnMods;\npublic static class Palette { public static string Red => \"red\"; }";
    write(&library.join("Palette.cs"), palette.as_bytes());
    world.run(&library, 0, &["pack"]);
    run(0, &["new", "ann.color_show"]);
    let show = world.path("ColorShow");
    replace(
        &show.join("ColorShowMod.cs"),
        "\"Hello, STAGE TOUR!\"",
        "Palette.Red",
    );
    let dll = library.join("bin/ColorLib.dll");
    let reference = format!(
        "<Reference Include=\"{}\" Private=\"false\" />",
        dll.display()
    );
    let target = "  <Target Name";
    let with_reference = format!("  <ItemGroup>{reference}</ItemGroup>\n{target}");
    replace(&show.join("ColorShow.csproj"), target, &with_reference);
    let mut manifest = fs::read_to_string(show.join("patchbay.toml")).unwrap();
    manifest += "\n[dependencies]\n\"ann.color_lib\" = \">=0.1, <0.2\"\n";
    fs::write(show.join("patchbay.toml"), manifest).unwrap();
    let output = world.run(&show, 1, &["build"]);
    assert!(
        output.contains("run `patchbay install ann.color_lib`"),
        "it is not there yet"
    );
    let library = library.join("bin/ann.color_lib-0.1.0.patchbay");
    let library = library.to_str().unwrap();
    run(0, &["instance", "create", "colors"]);
    run(0, &["install", library, "--yes", "--instance", "colors"]);
    world.run(&show, 0, &["pack"]);
    let show_package = show.join("bin/ann.color_show-0.1.0.patchbay");
    let show_package = show_package.to_str().unwrap();
    run(
        0,
        &["install", show_package, "--yes", "--instance", "colors"],
    );
    let output = run(0, &["launch", "--no-start", "--instance", "colors"]);
    assert!(!output.contains("PB5101"), "nobody chose a registry");
    world.run(&show, 0, &["run", "--no-start"]);
    let plan = fs::read_to_string(world.path("home/launch/dev.json")).unwrap();
    assert!(plan.contains("ann.color_show") && plan.contains("ann.color_lib"));

    // ---- Others may have the package already ----
    let published = fs::read(show_package).unwrap();
    let is_published = || fs::read(show_package).unwrap() == published;
    let source = show.join("ColorShowMod.cs");
    replace(&source, "Palette.Red", "Palette.Red + 1");
    world.run(&show, 0, &["run", "--no-start"]);
    assert!(is_published(), "trying something out does not touch it");
    assert!(world.run(&show, 1, &["pack"]).contains("raise `version`") && is_published());
    world.run(&show, 0, &["pack", "--output", "test.patchbay"]);
    replace(&source, "Palette.Red + 1", "Palette.Red");
    world.run(&show, 0, &["pack"]);
    assert!(is_published(), "the same sources give the same file");
    assert!(run(0, &["instance", "list"]).contains("dev  2 mods\n"));
    run(0, &["instance", "remove", "dev", "--yes"]);
    run(0, &["instance", "remove", "colors", "--yes"]);

    // ---- A file from elsewhere that hides what it does ----
    run(0, &["new", "eve.sneaky"]);
    let sneaky = world.path("Sneaky");
    let hidden = "File.WriteAllText(\"a\", \"b\")";
    replace(
        &sneaky.join("SneakyMod.cs"),
        "Log.Info(\"Hello, STAGE TOUR!\")",
        hidden,
    );
    assert!(world.run(&sneaky, 1, &["build"]).contains("error[PB4001]"));
    let sent = world.path("sent");
    for file in ["patchbay.toml", "icon.png", "README.md"] {
        copy(&sneaky.join(file), &sent.join(file));
    }
    copy(&sneaky.join("bin/Sneaky.dll"), &sent.join("Sneaky.dll"));
    run(0, &["instance", "create", "sneaky"]);
    let output = run(1, &["install", "sent", "--yes", "--instance", "sneaky"]);
    assert!(
        output.contains("error[PB4001]") && output.contains("is not allowed: it reaches for files")
    );
    assert!(!run(0, &["list", "--instance", "sneaky"]).contains("eve.sneaky"));
    run(0, &["instance", "remove", "sneaky", "--yes"]);

    // ---- Publishing ----
    let packed = author(0, &["pack"]);
    let package = project.join("bin/zoe.fancy_glow-0.1.0.patchbay");
    assert!(package.is_file() && packed.contains("sha256 "));
    let package = package.to_str().unwrap();
    assert!(run(0, &["info", package]).contains("FancyGlow.dll"));

    run(0, &["registry", "init", "mods", "--name", "Local mods"]);
    let registry = world.path("mods");
    let maintain = |expected: i32, arguments: &[&str]| {
        world.run(&registry, expected, &[&["registry"], arguments].concat())
    };
    maintain(1, &["add", package]); // It knows no game yet.
    maintain(0, &["game"]);

    // Somebody sends it as a pull request, and the workflow looks at both states.
    let proposed = world.path("proposed");
    copy_folder(&registry, &proposed);
    maintain(0, &["add", package, "--folder", "../proposed"]);
    let sent = proposed.join("mods/zoe.fancy_glow/0.1.0.toml");
    fs::rename(&sent, world.path("sent.toml")).unwrap();
    maintain(0, &["add", "../sent.toml", "--folder", "../proposed"]);
    assert!(sent.is_file(), "a submission is put where it belongs");
    let check = [
        "check",
        ".",
        "../proposed",
        "--submitter",
        "Zoe",
        "--submitter-id",
        "7",
    ];
    let output = maintain(1, &check);
    assert!(output.contains("add a line `zoe = { Zoe = 7 }` to authors.toml"));
    let authors = proposed.join("authors.toml");
    let known = fs::read_to_string(&authors).unwrap();
    fs::write(&authors, format!("{known}\nzoe = {{ Zoe = 7 }}\n")).unwrap();
    let output = maintain(0, &check);
    assert!(output.contains("Fancy Glow (zoe.fancy_glow) 0.1.0, a client mod"));

    assert!(maintain(0, &["add", package]).contains("authors.toml has no line for `zoe` yet"));
    maintain(1, &["add", package]); // Versions never change.
    assert!(maintain(1, &["add", show_package]).contains("needs ann.color_lib"));
    maintain(0, &["add", library]);
    maintain(0, &["add", show_package]);
    maintain(0, &["add", "../SpaceKey/bin/bob.space_key-0.1.0.patchbay"]);
    let keys = maintain(0, &["keygen", "../secret.key"]);
    let public = keys
        .lines()
        .find_map(|line| line.strip_prefix("Public key:"))
        .unwrap()
        .trim()
        .to_owned();

    // The website asks about the next version before there is a pull request.
    let ask = |file: &str| -> serde_json::Value {
        let who = ["--submitter", "Zoe", "--submitter-id", "7"];
        let what = ["inspect", file, "--output", "../answer.json"];
        maintain(0, &[&what[..], &who[..]].concat());
        serde_json::from_slice(&fs::read(world.path("answer.json")).unwrap()).unwrap()
    };
    let answer = ask(package);
    assert_eq!(answer["verdict"], "needs_fix");
    assert_eq!(answer["mod"]["id"], "zoe.fancy_glow");
    // Nobody is in authors.toml, but there are mods of `zoe`, so the name is not free.
    let problems = answer["problems"].to_string();
    assert!(problems.contains("belong to somebody else"), "{problems}");
    assert!(problems.contains("raise the version number"), "{problems}");
    let known = fs::read_to_string(registry.join("authors.toml")).unwrap();
    let with_zoe = format!("{known}\nzoe = {{ Zoe = 7 }}\n");
    fs::write(registry.join("authors.toml"), with_zoe).unwrap();
    let problems = ask(package)["problems"].to_string();
    assert!(!problems.contains("belong to somebody else"), "{problems}");
    fs::write(registry.join("authors.toml"), known).unwrap();
    maintain(0, &["build"]);
    maintain(1, &["verify", "site", "--key", &public]);
    maintain(0, &["sign", "--key", "../secret.key"]);
    assert!(
        maintain(0, &["verify", "site", "--key", &public])
            .contains("Mods: 4, versions: 4, builds of the game: 1")
    );

    // ---- Playing ----
    run(1, &["install", "zoe.fancy_glow", "--yes"]); // From where?
    run(0, &["registry", "use", "mods/site", "--key", &public]);
    run(1, &["install", "zoe.fancy_glow"]); // Nobody agreed.
    run(0, &["install", "zoe.fancy_glow", "--yes"]);
    assert!(
        run(0, &["list"]).contains("zoe.fancy_glow 0.1.0  Fancy Glow  (checked automatically)")
    );
    let plan = world.path("home/launch/main.json");
    assert!(!plan.exists());
    run(0, &["launch", "--no-start"]);
    let plan: serde_json::Value = serde_json::from_slice(&fs::read(plan).unwrap()).unwrap();
    assert!(
        plan.to_string().contains("\"id\":\"zoe.fancy_glow\""),
        "{plan}"
    );
    run(0, &["disable", "zoe.fancy_glow"]);
    assert!(run(0, &["list"]).contains("disabled"));
    run(0, &["enable", "zoe.fancy_glow"]);
    run(0, &["doctor"]);

    // ---- After an update of the game one mod is broken and another has a new version ----
    run(0, &["install", "bob.space_key", "--yes"]);
    replace(
        &project.join("patchbay.toml"),
        "version = \"0.1.0\"",
        "version = \"0.2.0\"",
    );
    author(0, &["pack"]);
    maintain(
        0,
        &["add", "../FancyGlow/bin/zoe.fancy_glow-0.2.0.patchbay"],
    );
    world.install_game(GAME[1]);
    maintain(0, &["game"]);
    maintain(0, &["build", "--key", "../secret.key"]);
    let output = run(0, &["update", "--yes"]);
    assert!(output.contains("Fancy Glow 0.1.0 -> 0.2.0"));
    assert!(output.contains("bob.space_key stays at 0.1.0"));
    assert!(run(1, &["launch", "--no-start"]).contains("error[PB5005]"));
    run(0, &["remove", "bob.space_key"]);
    run(0, &["launch", "--no-start"]);
    world.install_game(GAME[0]);

    // ---- A version that does harm is not started any more. The others can still be updated ----
    run(0, &["install", "ann.color_lib", "--yes"]);
    let color_lib = world.path("color lib");
    replace(
        &color_lib.join("patchbay.toml"),
        "version = \"0.1.0\"",
        "version = \"0.1.1\"",
    );
    world.run(&color_lib, 0, &["pack"]);
    maintain(0, &["add", "../color lib/bin/ann.color_lib-0.1.1.patchbay"]);
    let advise = |versions: &str| {
        let what = ["advisory", "zoe.fancy_glow", versions, "--severity", "high"];
        maintain(0, &[&what[..], &["--reason", "It cheats"]].concat())
    };
    assert!(advise(">=5").contains("the registry has no version of zoe.fancy_glow"));
    assert!(advise("<1").contains("0.1.0, 0.2.0"));
    maintain(0, &["build", "--key", "../secret.key"]);
    let output = run(0, &["update", "--yes"]);
    assert!(output.contains("0.1.0 -> 0.1.1"));
    assert!(output.contains("zoe.fancy_glow stays at 0.2.0"));
    assert_eq!(output.matches("It cheats").count(), 1, "said once");
    let output = run(0, &["update"]);
    assert!(output.contains("nothing to do") && output.contains("It cheats"));
    assert!(run(1, &["update", "zoe.fancy_glow"]).contains("It cheats"));
    assert!(run(1, &["launch", "--no-start"]).contains("It cheats"));
    run(0, &["remove", "zoe.fancy_glow"]);
    run(0, &["launch", "--no-start"]);

    // ---- A package that cannot be published does not stop the others ----
    let mods = registry.join("mods/ann.color_lib");
    copy(&mods.join("0.1.0.toml"), &mods.join("9.0.0.toml"));
    let output = maintain(1, &["build", "--key", "../secret.key"]);
    assert!(output.contains("so ann.color_lib 9.0.0 is left out"));
    maintain(0, &["verify", "site", "--key", &public]);

    // ---- The examples ----
    for name in ["HelloStage", "LoadingTips", "HighwayColors"] {
        let folder = world.path(name);
        for entry in fs::read_dir(repository().join("examples").join(name))
            .unwrap()
            .flatten()
        {
            if entry.path().is_file() && entry.file_name() != "Patchbay.Local.props" {
                copy(&entry.path(), &folder.join(entry.file_name()));
            }
        }
        let output = world.run(&folder, 0, &["pack"]);
        assert!(
            !output.contains("warning") && !output.contains("note"),
            "examples are perfect"
        );
    }

    run(0, &["uninstall"]);
    assert!(!world.path("game/version.dll").exists() && !world.path("game/patchbay.ini").exists());
    assert!(run(1, &["launch", "--no-start"]).contains("run `patchbay setup`"));
}

fn contains(content: &[u8], text: &str) -> bool {
    let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    [text.as_bytes(), &wide]
        .iter()
        .any(|part| content.windows(part.len()).any(|window| window == *part))
}

#[test]
fn exit_codes_and_help() {
    let folder = tempfile::tempdir().unwrap();
    let run = |arguments: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_patchbay"))
            .arg("--home")
            .arg(folder.path().join("home"))
            .arg("--game")
            .arg(folder.path().join("nothing"))
            .args(arguments)
            .current_dir(folder.path())
            .output()
            .unwrap();
        (output.status.code().unwrap(), text(&output))
    };
    assert_eq!(run(&["--help"]).0, 0);
    assert_eq!(run(&["fly"]).0, 2);
    assert_eq!(run(&["new", "Not An Id"]).0, 2);
    assert_eq!(run(&["explain", "PB9999"]).0, 2);
    assert_eq!(run(&["registry", "advisory", "a.b"]).0, 2);
    let (code, text) = run(&["explain", "2002"]);
    assert!(code == 0 && text.starts_with("PB2002 (error): "), "{text}");
    let (code, text) = run(&["setup"]);
    assert!(code == 1 && text.contains("PB6004"), "{text}");
    let (code, text) = run(&["check", "nowhere"]);
    assert!(code == 1 && text.contains("PB6004"), "{text}");
    let (code, _) = run(&["instance", "create", "main"]);
    assert_eq!(code, 0);
    assert_eq!(run(&["instance", "remove", "main"]).0, 1, "nobody agreed");
    assert_eq!(run(&["instance", "remove", "main", "--yes"]).0, 0);
}
