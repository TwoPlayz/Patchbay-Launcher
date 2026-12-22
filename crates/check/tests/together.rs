//! Mods of several DLLs, several mods together, and mods as packages.

mod support {
    pub mod game;
    pub mod sdk;
}

use patchbay_check::{
    Checked, Context, Dll, Game, Mod, PatchKind, Platform, check_instance, check_mod,
    check_package, check_plan,
};
use patchbay_core::diagnostic::{Diagnostic, Severity};
use patchbay_core::package::PackageSource;
use patchbay_core::task::Task;
use patchbay_plan::{CodeFile, FORMAT, ModCode, ModEntry, Mode, Plan, Play};
use std::fs;
use std::path::{Path, PathBuf};
use support::game::{Age, api};
use support::sdk::{WORLD, framework_names, load, manifest, only_folder, repository};

const ENTRY: &str =
    "public sealed class Entry : Patchbay.Mod { protected override void OnLoad() { } }\n";

/// Compiles one text, together with these DLLs and compiler options.
fn compile(name: &str, text: &str, references: &[&Path], options: &[&str]) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("together");
    let source = folder.join(format!("{name}.cs"));
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    fs::write(&source, text).unwrap();
    let mut compiler = WORLD.compiler();
    compiler
        .references
        .extend(references.iter().map(|path| path.to_path_buf()));
    compiler
        .options
        .extend(options.iter().map(|option| (*option).to_owned()));
    compiler.compile(name, "together", &[source])
}

/// A mod of DLLs, the main one first. `keys` is what follows after `[code]`.
fn subject(id: &str, dlls: &[&Path], keys: &str) -> Mod {
    let names: Vec<&str> = dlls
        .iter()
        .map(|dll| dll.file_name().unwrap().to_str().unwrap())
        .collect();
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("together");
    Mod::new(
        manifest(id, &names, "", keys),
        dlls.iter().map(|dll| load(dll)).collect(),
    )
    .with_sources(folder)
}

fn check(subject: &Mod) -> Checked {
    check_mod(subject, &Context::new(&WORLD.game, &WORLD.platform))
}

/// Code and line of everything that is more than a note.
fn problems(diagnostics: &[Diagnostic]) -> Vec<(&str, usize)> {
    let mut found: Vec<_> = diagnostics
        .iter()
        .filter(|problem| problem.severity != Severity::Note)
        .map(|problem| {
            let line = problem
                .labels
                .iter()
                .find(|label| label.primary)
                .map_or(0, |label| label.span.start.line);
            (problem.code.id, line)
        })
        .collect();
    found.sort_unstable();
    found
}

#[test]
fn a_field_cannot_be_patched() {
    let patches = |target: &str| {
        let text = format!(
            "{ENTRY}static class Patches\n{{\n    [Patchbay.Before({target})]\n    \
             static void Mine() => System.Console.WriteLine();\n}}\n"
        );
        let checked = check(&subject(
            "tester.field",
            &[&compile("Field", &text, &[], &[])],
            "",
        ));
        assert_eq!(problems(&checked.diagnostics), [("PB3001", 4)]);
        let problem = checked
            .diagnostics
            .iter()
            .find(|problem| problem.is_error())
            .unwrap();
        (problem.message.clone(), problem.help.clone())
    };
    let menu = |name: &str| {
        patches(&format!(
            "typeof(RebirthClient.Menu.MenuManager), \"{name}\""
        ))
    };
    let field = (
        "`MenuManager.depth` is a field, and only methods can be patched".to_owned(),
        vec![
            "patch a method that uses the field; there you can read and change `self.depth`"
                .to_owned(),
        ],
    );
    assert_eq!(menu("depth"), field);
    assert_eq!(menu("get_depth"), field);
    // Its accessors look like methods, but only in the bindings.
    assert_eq!(
        menu("get_dept"),
        ("`MenuManager` has no method `get_dept`".to_owned(), vec![])
    );
    assert_eq!(
        menu("Title").1,
        ["`Title` is a property; patch \"get_Title\" or \"set_Title\""]
    );
}

#[test]
fn two_mods_replace_the_same_method() {
    let replacing = |method: &str| {
        format!(
            "{ENTRY}static class Patches\n{{\n    [Patchbay.Replace(typeof(RebirthClient.Menu.MenuManager), \"{method}\")]\n    \
             static void Mine() => System.Console.WriteLine();\n}}\n"
        )
    };
    let first = subject(
        "tester.first",
        &[&compile("First", &replacing("Update"), &[], &[])],
        "",
    );
    let second = subject(
        "tester.second",
        &[&compile("Second", &replacing("Update"), &[], &[])],
        "",
    );
    let harmless = "[Patchbay.After(typeof(RebirthClient.Menu.MenuManager), \"Update\")] static void Mine() { System.Console.WriteLine(); }";
    let third = subject(
        "tester.third",
        &[&compile(
            "Third",
            &format!("{ENTRY}static class Patches {{ {harmless} }}"),
            &[],
            &[],
        )],
        "",
    );

    let checked = check_instance(&[&first, &third], &WORLD.game, &WORLD.platform);
    assert!(checked.conflicts.is_empty());
    let checked = check_instance(&[&first, &third, &second], &WORLD.game, &WORLD.platform);
    assert_eq!(checked.mods.len(), 3);
    assert_eq!(checked.mods[0].patches[0].kind, PatchKind::Replace);
    assert_eq!(checked.mods[0].patches[0].name, "MenuManager.Update");
    assert!(
        checked
            .mods
            .iter()
            .all(|checked| problems(&checked.diagnostics).is_empty())
    );
    assert_eq!(problems(&checked.conflicts), [("PB3009", 4)]);
    // One place in each of the two mods.
    let files: Vec<_> = checked.conflicts[0]
        .labels
        .iter()
        .map(|label| label.file.name.clone())
        .collect();
    assert_eq!(files, ["Second.cs", "First.cs"]);
}

#[test]
fn a_mod_needs_what_it_uses() {
    let library = compile(
        "Shared.Tools",
        "public static class Tools { public static int Two() => 2; }\npublic class Thing { public Thing Next = null!; }",
        &[],
        &[],
    );
    let text = format!(
        "{ENTRY}static class User\n{{\n    static int Four() => Tools.Two() * 2;\n    static Thing Next(Thing thing) => thing.Next;\n}}\n"
    );
    let user = compile("User", &text, &[&library], &[]);

    assert_eq!(
        problems(&check(&subject("tester.user", &[&user], "")).diagnostics),
        [("PB4016", 4)]
    );
    assert!(
        problems(&check(&subject("tester.user", &[&user, &library], "")).diagnostics).is_empty()
    );

    // The library comes with another mod.
    let owner = subject("tester.tools", &[&library], "");
    let with_owner = |user: &Mod| {
        let context = Context {
            others: &[&owner],
            ..Context::new(&WORLD.game, &WORLD.platform)
        };
        check_mod(user, &context).diagnostics
    };
    let found = with_owner(&subject("tester.user", &[&user], ""));
    assert_eq!(problems(&found), [("PB4016", 4)]);
    assert!(
        found[0]
            .help
            .iter()
            .any(|help| help.contains("[dependencies]")),
        "{:?}",
        found[0].help
    );
    let declared = subject(
        "tester.user",
        &[&user],
        "\n[dependencies]\n\"tester.tools\" = \"^1.0\"",
    );
    assert!(problems(&with_owner(&declared)).is_empty());

    // An older version of it, which has no such method.
    let older = compile(
        "older/Shared.Tools",
        "public static class Tools { public static int One() => 1; }",
        &[],
        &[],
    );
    let found = check(&subject("tester.user", &[&user, &older], "")).diagnostics;
    assert_eq!(problems(&found), [("PB4016", 4), ("PB4016", 5)]);
}

/// The code of others, made by the compiler: a check that sees danger everywhere is of no use.
#[test]
fn an_ordinary_library_is_not_called_native() {
    let sdk = only_folder(repository().join(".dotnet/sdk"));
    let tools = only_folder(sdk.join("DotnetTools/dotnet-watch"));
    let library = load(&tools.join("tools/net10.0/any/Humanizer.dll"));
    assert!(library.assembly.methods().count() > 2000);
    let main = load(&compile("Main3", ENTRY, &[], &[]));
    let manifest = manifest("tester.words", &["Main3.dll", "Humanizer.dll"], "", "");
    let checked = check(&Mod::new(manifest, vec![main, library]));
    // It looks for enum members by name.
    assert_eq!(problems(&checked.diagnostics), [("PB4004", 27)]);
}

#[test]
fn a_file_is_called_like_its_assembly() {
    let dll = compile("Honest", ENTRY, &[], &[]);
    let renamed = dll.with_file_name("Renamed.dll");
    fs::copy(&dll, &renamed).unwrap();
    assert_eq!(
        problems(&check(&subject("tester.renamed", &[&renamed], "")).diagnostics),
        [("PB4016", 0)]
    );
}

#[test]
fn names_of_dotnet_and_patchbay_are_taken() {
    for name in [
        "System.Text.Json",
        "system.runtime",
        "StageTour",
        "Patchbay",
        "patchbay.runtime",
    ] {
        // The manifest already refuses files with some of these names, but not what is in them.
        let library = compile(&format!("taken/{name}"), "public class Fake { }", &[], &[]);
        let library = Dll::parse("Library.dll", fs::read(library).unwrap(), None).unwrap();
        let main = load(&compile("Main", ENTRY, &[], &[]));
        let manifest = manifest("tester.taken", &["Main.dll", "Library.dll"], "", "");
        let found = check(&Mod::new(manifest, vec![main, library])).diagnostics;
        assert!(
            problems(&found).contains(&("PB4019", 0)),
            "{name}: {:?}",
            problems(&found)
        );
    }
}

#[test]
fn native_code_in_a_dll() {
    // .NET's own libraries contain machine code next to their IL.
    let runtime = only_folder(repository().join(".dotnet/shared/Microsoft.NETCore.App"));
    let content = fs::read(runtime.join("System.Collections.dll")).unwrap();
    let mixed = Dll::parse("Mixed.dll", content, None).unwrap();
    let subject = Mod::new(
        manifest("tester.mixed", &["Mixed.dll"], "", ""),
        vec![mixed],
    );
    assert!(problems(&check(&subject).diagnostics).contains(&("PB4010", 0)));
}

#[test]
fn dotnet_is_not_complete_in_the_game() {
    let text = format!(
        "{ENTRY}static class User\n{{\n    static object Get() => new System.Net.Http.HttpClient();\n}}\n"
    );
    let dll = compile("Reader", &text, &[], &[]);
    let names: Vec<String> = framework_names()
        .into_iter()
        .filter(|name| name != "System.Net.Http.dll")
        .collect();
    let patchbay = fs::read(&WORLD.compiler().references[1]).unwrap();
    let platform = Platform::new(vec![patchbay], names.iter().map(String::as_str)).unwrap();
    let checked = check_mod(
        &subject("tester.reader", &[&dll], ""),
        &Context::new(&WORLD.game, &platform),
    );
    let missing = checked
        .diagnostics
        .iter()
        .find(|problem| problem.code.id == "PB4012")
        .unwrap();
    assert_eq!(missing.labels[0].span.start.line, 4);
    assert!(
        missing.help.iter().any(|help| help.contains("Internet")),
        "{:?}",
        missing.help
    );
}

#[test]
fn an_older_patchbay_lacks_part_of_the_api() {
    let text = "public abstract class Mod { public string Id => \"\"; protected abstract void OnLoad(); public void New() { } }";
    let newer = compile(
        "newer/Patchbay",
        &format!("namespace Patchbay {{ {text} }}"),
        &[],
        &["/warnaserror-"],
    );
    let mut compiler = WORLD.compiler();
    compiler.references = vec![newer];
    let source = Path::new(env!("CARGO_TARGET_TMPDIR")).join("together/UsesNewer.cs");
    fs::write(&source, "public sealed class Entry : Patchbay.Mod\n{\n    protected override void OnLoad()\n    {\n        New();\n    }\n}\n")
        .unwrap();
    let dll = compiler.compile("Newer", "together", &[source]);
    assert_eq!(
        problems(&check(&subject("tester.newer", &[&dll], "")).diagnostics),
        [("PB2010", 5)]
    );
}

#[test]
fn the_name_of_a_friend_does_not_open_patchbay() {
    let text = format!(
        "{ENTRY}static class User\n{{\n    static bool Look() => Patchbay.Internal.GameThread.IsMain;\n}}\n"
    );
    let dll = compile("Patchbay.Tests", &text, &[], &[]);
    assert_eq!(
        problems(&check(&subject("tester.friend", &[&dll], "")).diagnostics),
        [("PB4017", 4)]
    );
}

#[test]
fn patches_only_work_in_the_main_dll() {
    let patch = "public static class Patches\n{\n    [Patchbay.Before(typeof(RebirthClient.Menu.MenuManager), \"Update\")]\n    \
                 static void Watch() => System.Console.WriteLine();\n}\n";
    let library = compile("Helpers", patch, &[], &[]);
    let main = compile("Main2", ENTRY, &[], &[]);
    let checked = check(&subject("tester.library", &[&main, &library], ""));
    assert_eq!(problems(&checked.diagnostics), [("PB3017", 3)]);
    assert!(checked.patches.is_empty());
}

#[test]
fn a_library_cannot_hide_what_it_passes_on() {
    // The library is replaced after compiling, by one that forwards to the real type.
    let assembly = "[assembly: System.Runtime.CompilerServices.TypeForwardedTo(typeof({}))]";
    let pretend = |name: &str, namespace: &str, ty: &str| {
        compile(
            &format!("pretend/{name}"),
            &format!("namespace {namespace} {{ {ty} }}"),
            &[],
            &[],
        )
    };
    let forward = |name: &str, ty: &str| {
        compile(
            &format!("real/{name}"),
            &assembly.replace("{}", ty),
            &[],
            &[],
        )
    };

    let file =
        "public static class File { public static string ReadAllText(string path) => path; }";
    let stub = pretend("Passes", "System.IO", file);
    let text = format!(
        "extern alias other;\n{ENTRY}static class User\n{{\n    static string Read() => other::System.IO.File.ReadAllText(\"x\");\n}}\n"
    );
    let main = compile(
        "Reads",
        &text,
        &[],
        &[&format!("/reference:other=\"{}\"", stub.display())],
    );
    let own = check(&subject("tester.passes", &[&main, &stub], ""));
    assert!(
        problems(&own.diagnostics).is_empty(),
        "its own type is harmless"
    );
    let found = check(&subject(
        "tester.passes",
        &[&main, &forward("Passes", "System.IO.File")],
        "",
    ))
    .diagnostics;
    // One for the library, which has no lines, and one for what the main DLL does with it.
    assert_eq!(problems(&found), [("PB4001", 5), ("PB4004", 0)]);

    let api = "public class RebirthApiManager { public void StartStream() { } }";
    let stub = pretend("Online", "RebirthApiClient.Unity", api);
    let text = format!(
        "extern alias other;\n{ENTRY}static class User\n{{\n    static void Start(other::RebirthApiClient.Unity.RebirthApiManager manager) => manager.StartStream();\n}}\n"
    );
    let main = compile(
        "Starts",
        &text,
        &[],
        &[&format!("/reference:other=\"{}\"", stub.display())],
    );
    let real = forward("Online", "RebirthApiClient.Unity.RebirthApiManager");
    let found = check(&subject("tester.online", &[&main, &real], "")).diagnostics;
    assert_eq!(problems(&found), [("PB4004", 0), ("PB4017", 5)]);
}

/// The game tests look at things no mod may, see `Backend::without_sandbox` in the launcher.
#[test]
fn a_test_of_patchbay_itself_is_not_held_back() {
    let text = format!(
        "{ENTRY}static class User {{ static void Start() => System.Diagnostics.Process.Start(\"x\"); }}"
    );
    let subject = subject(
        "tester.starter",
        &[&compile("Starter", &text, &[], &[])],
        "",
    );
    assert_eq!(problems(&check(&subject).diagnostics), [("PB4005", 2)]);
    let context = Context {
        without_sandbox: true,
        ..Context::new(&WORLD.game, &WORLD.platform)
    };
    assert!(problems(&check_mod(&subject, &context).diagnostics).is_empty());
}

#[test]
fn a_dll_without_its_source() {
    let text = format!(
        "{ENTRY}static class User {{ static string Read() => System.IO.File.ReadAllText(\"x\"); }}"
    );
    let dll = compile("Bare", &text, &[], &[]);
    let bare = |pdb| {
        let dll = Dll::parse("Bare.dll", fs::read(&dll).unwrap(), pdb).unwrap();
        check(&Mod::new(
            manifest("tester.bare", &["Bare.dll"], "", ""),
            vec![dll],
        ))
        .diagnostics
    };
    let found = bare(None);
    assert_eq!(problems(&found), [("PB4001", 0)]);
    assert!(found.iter().any(|problem| {
        problem
            .notes
            .iter()
            .any(|note| note.contains("`User.Read` of Bare.dll"))
    }));

    // Symbols of another build would show wrong lines, so they are not used.
    let other = compile("Bare2", ENTRY, &[], &[]).with_extension("pdb");
    assert_eq!(
        problems(&bare(Some(fs::read(other).unwrap()))),
        [("PB4001", 0)]
    );
    // With the right ones, there is a line even without the text.
    assert_eq!(
        problems(&bare(Some(fs::read(dll.with_extension("pdb")).unwrap()))),
        [("PB4001", 2)]
    );
}

#[test]
fn symbols_inside_the_dll() {
    let text = format!(
        "{ENTRY}static class User {{ static string Read() => System.IO.File.ReadAllText(\"x\"); }}"
    );
    let dll = compile("Embedded", &text, &[], &["/debug:embedded"]);
    let content = fs::read(&dll).unwrap();
    let dll = Dll::parse("Embedded.dll", content, None).unwrap();
    let subject = Mod::new(
        manifest("tester.embedded", &["Embedded.dll"], "", ""),
        vec![dll],
    );
    assert_eq!(problems(&check(&subject).diagnostics), [("PB4001", 2)]);
}

#[test]
fn a_package_is_checked_as_players_get_it() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("package");
    fs::create_dir_all(&folder).unwrap();
    let text = format!(
        "{ENTRY}static class User\n{{\n    static string Read() => System.IO.File.ReadAllText(\"x\");\n}}\n"
    );
    let dll = compile("Packed", &text, &[], &[]);
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\x01\0\0\0\x01\0".to_vec();
    png.extend([8, 6, 0, 0, 0]);
    fs::write(folder.join("icon.png"), png).unwrap();
    fs::write(folder.join("README.md"), "# Packed").unwrap();
    let mut source = PackageSource::new(manifest("tester.packed", &["Packed.dll"], "", ""));
    source.add_file("icon.png", folder.join("icon.png"));
    source.add_file("README.md", folder.join("README.md"));
    source.add_file("Packed.dll", &dll);
    source.add_file("Packed.pdb", dll.with_extension("pdb"));
    let output = folder.join("packed.patchbay");
    source.write(&output, Task::quiet()).unwrap();

    let context = Context::new(&WORLD.game, &WORLD.platform);
    let (package, checked) = check_package(&output, &context, Task::quiet()).unwrap();
    assert_eq!(package.manifest.manifest.id.as_str(), "tester.packed");
    assert!(checked.has_errors());
    assert_eq!(problems(&checked.diagnostics), [("PB4001", 4)]);

    drop(package);
    fs::write(&output, "no package").unwrap();
    assert!(check_package(&output, &context, Task::quiet()).is_err());
}

/// The plan for mods in unpacked packages, each with one DLL and keys for `[code]`.
fn plan(mods: &[(&str, &Path, &str)]) -> Plan {
    let file = |path: PathBuf| CodeFile {
        path,
        sha256: String::new(),
    };
    let entry = |(id, dll, keys): &(&str, &Path, &str)| {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("plan").join(id);
        fs::create_dir_all(&folder).unwrap();
        let name = dll.file_name().unwrap().to_str().unwrap();
        let manifest = manifest(id, &[name], "", keys);
        fs::write(
            folder.join("patchbay.toml"),
            manifest.source.text.as_deref().unwrap(),
        )
        .unwrap();
        fs::copy(dll, folder.join(name)).unwrap();
        ModEntry {
            id: (*id).to_owned(),
            name: manifest.manifest.name.clone(),
            version: "1.0.0".to_owned(),
            code: Some(ModCode {
                main: file(folder.join(name)),
                libraries: Vec::new(),
            }),
            folder,
            uses: Vec::new(),
            capabilities: Vec::new(),
            hosts: Vec::new(),
            party: Vec::new(),
            needed_by: Vec::new(),
        }
    };
    let play = Play {
        dotnet: PathBuf::new(),
        framework: Vec::new(),
        runtime: file(PathBuf::new()),
        shared: Vec::new(),
        session: PathBuf::new(),
        data: PathBuf::new(),
        mods: mods.iter().map(entry).collect(),
        off: Vec::new(),
        helper: None,
    };
    Plan {
        format: FORMAT,
        instance: "main".into(),
        mode: Mode::Play(Box::new(play)),
        log: PathBuf::new(),
    }
}

#[test]
fn a_player_reads_one_message_for_each_mod() {
    let menu = "typeof(RebirthClient.Menu.MenuManager)";
    let nothing = "static void Mine() => System.Console.WriteLine();";
    let replaces =
        format!("{ENTRY}static class P {{ [Patchbay.Replace({menu}, \"Update\")] {nothing} }}");
    let gone: String = (0..5)
        .map(|index| {
            format!(
                "static class P{index} {{ [Patchbay.After({menu}, \"Gone{index}\")] {nothing} }}\n"
            )
        })
        .collect();
    let hides = "static class U { static void Go() { System.IO.File.Delete(\"x\"); System.Diagnostics.Process.Start(\"x\"); } }";
    let good = compile("Good", ENTRY, &[], &[]);
    let first = compile("ReplacesFirst", &replaces, &[], &[]);
    let second = compile("ReplacesSecond", &replaces, &[], &[]);
    let old = compile("Outdated", &format!("{ENTRY}{gone}"), &[], &[]);
    let sly = compile("Sly", &format!("{ENTRY}{hides}"), &[], &[]);
    let check_all = |plan: &Plan| check_plan(plan, &WORLD.game, &WORLD.platform, false);
    let check = |mods: &[(&str, &Path, &str)]| check_all(&plan(mods));
    assert!(
        check(&[
            ("tester.good", &good, "abilities = []"),
            ("tester.first", &first, "")
        ])
        .is_empty()
    );

    // Nobody can give a mod more, not even the plan.
    let mut generous = plan(&[("tester.good", &good, "")]);
    let Mode::Play(play) = &mut generous.mode else {
        unreachable!()
    };
    play.mods[0].capabilities = vec!["files".to_owned()];
    assert_eq!(problems(&check_all(&generous)), [("PB1011", 0)]);

    let found = check(&[
        ("tester.good", &good, ""),
        ("tester.old", &old, ""),
        ("tester.first", &first, ""),
        ("tester.sly", &sly, ""),
        ("tester.second", &second, ""),
    ]);
    let messages: Vec<_> = found
        .iter()
        .map(|problem| (problem.code.id, problem.message.as_str()))
        .collect();
    assert_eq!(
        messages,
        [
            (
                "PB5005",
                "tester.old 1.0.0 does not fit this version of the game"
            ),
            (
                "PB4001",
                "tester.sly 1.0.0 is not allowed: it reaches for files of this computer, and it reaches for \
                 other programs or devices"
            ),
            (
                "PB3009",
                "tester.first and tester.second both replace `MenuManager.Update`"
            ),
        ]
    );
    assert!(
        found
            .iter()
            .all(|problem| problem.is_error() && problem.help.len() == 1)
    );
    assert_eq!(found[0].notes.len(), 4, "{:?}", found[0].notes);
    assert!(
        found[0].notes[0].starts_with("PB3001: "),
        "{:?}",
        found[0].notes
    );
    assert_eq!(found[0].notes[3], "and 2 more problems");

    // A mod that cannot even be read does not hide the others.
    let broken = plan(&[("tester.unreadable", &good, ""), ("tester.old", &old, "")]);
    let Mode::Play(play) = &broken.mode else {
        unreachable!()
    };
    fs::write(&play.mods[0].code.as_ref().unwrap().main.path, "no DLL").unwrap();
    let found = check_all(&broken);
    let messages: Vec<_> = found
        .iter()
        .map(|problem| problem.message.split(' ').next().unwrap())
        .collect();
    assert_eq!(messages, ["tester.unreadable", "tester.old"]);
}

#[test]
fn bindings_belong_to_one_build() {
    let bindings = fs::read(&WORLD.compiler().references[0]).unwrap();
    assert!(Game::with_bindings(api(Age::Old), bindings.clone()).is_ok());
    let problem = Game::with_bindings(api(Age::New), bindings).err().unwrap();
    assert!(problem.message.contains("another build"));
}
