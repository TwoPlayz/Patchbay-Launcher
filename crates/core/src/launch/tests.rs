use super::*;
use crate::instance::{Change, Context, Instance, Instances};
use crate::manifest::ModId;
use crate::registry::{
    Advisory, Catalog, Client, Compatibility, Danger, FolderSource, Publisher, Release, SecretKey,
    Timestamp, Trust,
};
use crate::steam::{Game, Steam};
use crate::testing::{self, managed_dll};
use crate::version::Requirement;
use std::collections::BTreeMap;
use std::fs;
use std::sync::atomic::AtomicBool;
use tempfile::TempDir;

const BUILD: &str = "0efd7202b22a-e9e01f31ca0a";

/// A registry, a game folder with Patchbay in it, and an instance with two mods from the registry.
struct World {
    folder: TempDir,
    home: Home,
    components: Components,
    key: SecretKey,
    publisher: Publisher,
    patchbay: Version,
    instance: Instance,
}

fn now() -> Timestamp {
    "2026-12-21T12:00:00Z".parse().unwrap()
}

fn id(text: &str) -> ModId {
    text.parse().unwrap()
}

fn codes(problems: &[Diagnostic]) -> Vec<&str> {
    problems.iter().map(|problem| problem.code.id).collect()
}

impl World {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let home = Home::new(folder.path().join("home")).unwrap();
        let components = Components::new(home.components("0.1.0"));
        let dotnet = components.dotnet();
        fs::create_dir_all(&dotnet).unwrap();
        for path in [
            components.runtime(),
            components.api(),
            components.game_api(),
        ] {
            fs::write(
                &path,
                managed_dll(path.file_name().unwrap().to_str().unwrap()),
            )
            .unwrap();
        }
        fs::write(components.loader(), "MZ loader").unwrap();
        fs::write(components.proxy(), "MZ patchbay_loader_start").unwrap();
        fs::write(dotnet.join("coreclr.dll"), "MZ native").unwrap();
        for name in [
            "System.Private.CoreLib",
            "System.Text.Json",
            "System.IO.Pipelines",
            "System.Net.Http",
            "System.Net.Mail",
            "System.Diagnostics.Process",
        ] {
            fs::write(dotnet.join(format!("{name}.dll")), managed_dll(name)).unwrap();
        }
        fs::create_dir_all(home.bindings(BUILD).parent().unwrap()).unwrap();
        fs::write(home.bindings(BUILD), managed_dll("bindings")).unwrap();
        let game = folder.path().join("game");
        fs::create_dir(&game).unwrap();
        install::install(&game, &components.proxy(), &home).unwrap();

        let publisher = Publisher::create(&folder.path().join("v1"), "Test", None, now()).unwrap();
        let patchbay = Version::new(0, 1, 0);
        let key = SecretKey::generate().unwrap();
        let instance = Instances::new(&home).create("main").unwrap();
        let mut world = Self {
            folder,
            home,
            components,
            key,
            publisher,
            patchbay,
            instance,
        };
        world.publish("zoe.base", "1.0.0", "");
        world.publish(
            "ann.skins",
            "1.0.0",
            "[dependencies]\n\"zoe.base\" = \"^1\"",
        );
        world.instance = world.change(&[Change::Add {
            id: id("ann.skins"),
            version: Requirement::any(),
        }]);
        world
    }

    fn publish(&self, id: &str, version: &str, extra: &str) {
        let package = testing::package(self.folder.path(), id, version, extra);
        let release = Release {
            trust: Trust::Checked,
            games: BTreeMap::new(),
            published: now(),
        };
        self.publisher
            .publish(&package, release, Task::quiet())
            .unwrap();
    }

    fn catalog(&self) -> Catalog {
        self.publisher
            .sign(&self.key, now(), Duration::from_secs(1000))
            .unwrap();
        self.client().refresh(now(), Task::quiet()).unwrap()
    }

    fn client(&self) -> Client {
        let source = FolderSource::new(&self.folder.path().join("v1")).unwrap();
        Client::new(
            Box::new(source),
            vec![self.key.public()],
            self.home.registry("test"),
        )
    }

    fn change(&self, changes: &[Change]) -> Instance {
        let catalog = self.catalog();
        let context = Context {
            home: &self.home,
            catalog: Some(&catalog),
            patchbay: &self.patchbay,
            build: Some(BUILD),
        };
        let planned = self.instance.plan(changes, context, Task::quiet()).unwrap();
        planned.apply(context, Task::quiet()).unwrap()
    }

    fn game(&self) -> PathBuf {
        self.folder.path().join("game")
    }

    fn prepare(&self, catalog: Option<&Catalog>) -> Result<Prepared, Vec<Diagnostic>> {
        let environment = Environment {
            home: &self.home,
            components: &self.components,
            game: &self.game(),
            build: BUILD,
            patchbay: &self.patchbay,
            catalog,
            helper: Some(Path::new("C:\\Patchbay\\Patchbay.exe")),
            without_sandbox: false,
        };
        // Read again, as the launcher does: files may have been edited.
        let instance = Instances::new(&self.home)
            .open("main")
            .map_err(|problem| vec![problem])?;
        prepare(&instance, environment, Task::quiet())
    }

    fn cached(&self, mod_id: &str) -> PathBuf {
        self.home
            .cache()
            .join(&self.instance.find(&id(mod_id)).unwrap().sha256)
    }

    fn edit(&self, file: &str, from: &str, to: &str) {
        let path = self.instance.folder().join(file);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(from), "{text}");
        fs::write(&path, text.replacen(from, to, 1)).unwrap();
    }
}

fn play(prepared: &Prepared) -> &patchbay_plan::Play {
    let Mode::Play(play) = &prepared.plan.mode else {
        panic!("not a game")
    };
    play
}

#[test]
fn a_good_instance_becomes_a_plan_the_loader_understands() {
    let world = World::new();
    let prepared = world.prepare(Some(&world.catalog())).unwrap();
    assert_eq!(codes(&prepared.remarks), Vec::<&str>::new());
    prepared.write(&world.home).unwrap();

    // Read it like version.dll and the loader do.
    let ini = fs::read_to_string(world.home.folder().join("launch").join("main.ini")).unwrap();
    let lines: Vec<_> = ini
        .lines()
        .map(|line| line.split_once('=').unwrap())
        .collect();
    assert_eq!(
        (lines[0].0, Path::new(lines[0].1)),
        ("loader", &*world.components.loader())
    );
    assert_eq!(lines[1].0, "plan");
    let plan = Plan::read(Path::new(lines[1].1)).unwrap();
    assert_eq!(plan, prepared.plan);
    assert_eq!(plan.instance, "main");

    let play = play(&prepared);
    let mods: Vec<_> = play.mods.iter().map(|entry| entry.id.as_str()).collect();
    assert_eq!(
        mods,
        ["zoe.base", "ann.skins"],
        "what is needed comes first"
    );
    assert_eq!(play.mods[1].uses, ["zoe.base"]);
    assert_eq!(play.mods[0].needed_by.len(), 1);
    assert!(play.mods[1].needed_by.is_empty() && play.off.is_empty());
    let code = play
        .mods
        .iter()
        .flat_map(|entry| &entry.code)
        .map(|code| &code.main);
    let files: Vec<_> = code.chain(&play.shared).chain([&play.runtime]).collect();
    assert_eq!(files.len(), 6);
    for file in files {
        assert_eq!(files::sha256(&fs::read(&file.path).unwrap()), file.sha256);
    }
    let shared: Vec<_> = play
        .shared
        .iter()
        .map(|file| file.path.file_stem().unwrap())
        .collect();
    assert_eq!(shared, ["Patchbay", "StageTour", "Patchbay.Game"]);
}

#[test]
fn what_only_leads_out_of_the_game_is_not_there() {
    let world = World::new();
    let base = [
        "System.IO.Pipelines.dll",
        // Not for mods, but Patchbay needs it.
        "System.Net.Http.dll",
        "System.Private.CoreLib.dll",
        "System.Text.Json.dll",
    ];
    let prepared = world.prepare(None).unwrap();
    assert_eq!(play(&prepared).framework, base);
    assert!(
        play(&prepared)
            .mods
            .iter()
            .all(|entry| entry.capabilities.is_empty())
    );
    let all = world.components.framework(true).unwrap();
    assert!(all.contains(&"System.Net.Mail.dll".to_owned()));
}

#[test]
fn the_plan_has_the_sites_of_each_mod() {
    let world = World::new();
    let source = world.folder.path().join("chat");
    let sites = "[internet]\nhosts = [\"api.twitch.tv\", \"irc-ws.chat.twitch.tv\"]\n";
    testing::mod_folder(&source, "me.chat", "1.0.0", sites);
    let catalog = world.catalog();
    let context = Context {
        home: &world.home,
        catalog: Some(&catalog),
        patchbay: &world.patchbay,
        build: None,
    };
    let planned = world
        .instance
        .plan(&[Change::AddLocal(source)], context, Task::quiet())
        .unwrap();
    let instance = planned.apply(context, Task::quiet()).unwrap();
    let world = World { instance, ..world };
    let prepared = world.prepare(None).unwrap();
    for entry in &play(&prepared).mods {
        let expected: &[&str] = match entry.id.as_str() {
            "me.chat" => &["api.twitch.tv", "irc-ws.chat.twitch.tv"],
            _ => &[],
        };
        assert_eq!(entry.hosts, expected, "{}", entry.id);
    }
    assert_eq!(play(&prepared).mods.len(), 3);
}

#[test]
fn a_mod_that_asks_for_more_does_not_get_in() {
    let world = World::new();
    let source = world.folder.path().join("online");
    testing::mod_folder(&source, "me.online", "1.0.0", "");
    let manifest = source.join("patchbay.toml");
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(
        &manifest,
        text.replace("abilities = []", "abilities = [\"network\"]"),
    )
    .unwrap();
    let catalog = world.catalog();
    let context = Context {
        home: &world.home,
        catalog: Some(&catalog),
        patchbay: &world.patchbay,
        build: None,
    };
    let planned = world
        .instance
        .plan(&[Change::AddLocal(source)], context, Task::quiet());
    let problems = planned.unwrap_err();
    assert_eq!(problems[0].code.id, "PB1011", "{}", problems[0]);
}

#[test]
fn changed_and_missing_files_stop_the_start() {
    let world = World::new();
    let dll = world.cached("ann.skins").join("skins.dll");
    let good = fs::read(&dll).unwrap();
    fs::write(&dll, managed_dll("evil")).unwrap();
    assert_eq!(
        codes(&world.prepare(None).unwrap_err()),
        ["PB5009", "PB5101"]
    );
    fs::write(&dll, good).unwrap();
    fs::remove_dir_all(world.cached("zoe.base")).unwrap();
    let problems = world.prepare(None).unwrap_err();
    assert!(
        problems[0].message.contains("zoe.base 1.0.0 are missing"),
        "{}",
        problems[0]
    );
}

#[test]
fn withdrawn_and_broken_mods_stop_the_start() {
    let world = World::new();
    world
        .publisher
        .add_game(BUILD, "1", "1.0", b"index")
        .unwrap();
    let version = Version::new(1, 0, 0);
    let broken = Compatibility::Broken {
        reason: "GameplayManager changed".into(),
    };
    world
        .publisher
        .set_compatibility(BUILD, &id("ann.skins"), &version, broken)
        .unwrap();
    world
        .publisher
        .revoke(Advisory {
            id: id("zoe.base"),
            versions: "<1.0.1".parse().unwrap(),
            reason: "it deletes saves".into(),
            severity: Danger::High,
            published: now(),
        })
        .unwrap();
    let problems = world.prepare(Some(&world.catalog())).unwrap_err();
    assert_eq!(codes(&problems), ["PB5005", "PB5004"]);
    assert_eq!(
        problems[1].message,
        "base 1.0.0 was withdrawn: it deletes saves"
    );

    // The same without a connection, from what the last refresh remembered.
    fs::remove_dir_all(world.folder.path().join("v1")).unwrap();
    fs::create_dir(world.folder.path().join("v1")).unwrap();
    let later = now().plus(Duration::from_secs(2000));
    let problems = world
        .prepare(world.client().cached(later).as_ref())
        .unwrap_err();
    assert_eq!(codes(&problems), ["PB5103", "PB5005", "PB5004"]);
    assert!(!problems[0].is_error());
}

#[test]
fn without_a_registry_there_is_only_a_warning() {
    let world = World::new();
    let prepared = world.prepare(None).unwrap();
    assert_eq!(codes(&prepared.remarks), ["PB5101"]);
    assert!(!prepared.remarks[0].is_error());
}

#[test]
fn edited_instances_have_to_be_repaired() {
    for (file, from, to) in [
        ("instance.toml", "version = \"*\"", "version = \">=2\""),
        ("instance.toml", "enabled = true", "enabled = false"),
        ("instance.toml", "ann.skins", "ann.other"),
        ("patchbay.lock", "enabled = true", "enabled = false"),
        (
            "patchbay.lock",
            "version = \"1.0.0\"",
            "version = \"1.0.1\"",
        ),
    ] {
        let world = World::new();
        world.edit(file, from, to);
        let problems = world.prepare(Some(&world.catalog())).unwrap_err();
        assert!(
            codes(&problems).iter().all(|code| *code == "PB5019"),
            "{to}: {problems:?}"
        );
    }
    // Repairing works.
    let mut world = World::new();
    world.edit("patchbay.lock", "enabled = true", "enabled = false");
    world.instance = Instances::new(&world.home).open("main").unwrap();
    world.change(&[Change::Repair]);
    world.prepare(Some(&world.catalog())).unwrap();
}

#[test]
fn an_update_of_patchbay_can_leave_mods_behind() {
    let mut world = World::new();
    world.patchbay = Version::new(0, 2, 0);
    let problems = world.prepare(Some(&world.catalog())).unwrap_err();
    assert_eq!(codes(&problems), ["PB5017", "PB5017"]);
    assert_eq!(
        problems[0].message,
        "skins 1.0.0 needs Patchbay >=0.1, <0.2, but this is 0.2.0"
    );
}

#[test]
fn the_installation_is_checked_too() {
    let world = World::new();
    let catalog = world.catalog();
    fs::remove_file(world.home.bindings(BUILD)).unwrap();
    assert_eq!(
        codes(&world.prepare(Some(&catalog)).unwrap_err()),
        ["PB6011"]
    );
    install::uninstall(&world.game()).unwrap();
    fs::create_dir(world.game().join("MelonLoader")).unwrap();
    let problems = world.prepare(Some(&catalog)).unwrap_err();
    assert_eq!(codes(&problems), ["PB6008", "PB6009", "PB6011"]);
    fs::remove_file(world.components.api()).unwrap();
    fs::remove_file(world.components.dotnet().join("coreclr.dll")).unwrap();
    let problems = world.prepare(Some(&catalog)).unwrap_err();
    assert_eq!(codes(&problems), ["PB6010", "PB6010", "PB6011"]);
}

#[test]
fn mods_that_are_off_can_be_switched_on_in_the_game() {
    let world = World::new();
    world.change(&[Change::Disable(id("ann.skins"))]);
    let prepared = world.prepare(None).unwrap();
    let play = play(&prepared);
    // Nobody needs the library any more, so it is gone.
    assert!(play.mods.is_empty());
    let off: Vec<_> = play
        .off
        .iter()
        .map(|entry| (&*entry.id, &*entry.version))
        .collect();
    assert_eq!(off, [("ann.skins", "1.0.0")]);
    assert_eq!(play.off[0].folder, world.cached("ann.skins"));
    let helper = play.helper.as_ref().unwrap();
    assert_eq!(helper.program, Path::new("C:\\Patchbay\\Patchbay.exe"));
    assert_eq!(helper.home, world.home.folder());
    // The menu for that needs the game.
    assert_eq!(play.shared.len(), 3);
    fs::remove_file(world.home.bindings(BUILD)).unwrap();
    assert_eq!(codes(&world.prepare(None).unwrap_err()), ["PB6011"]);
}

#[test]
fn a_mod_without_code_gets_the_menu_in_the_game() {
    let world = World::new();
    world.change(&[Change::Remove(id("ann.skins"))]);
    let source = world.folder.path().join("songs");
    testing::mod_folder(&source, "me.songs", "1.0.0", "");
    let text = testing::manifest("me.songs", "1.0.0", "");
    let text = text.replace("[code]\nmain = \"songs.dll\"\nabilities = []\n", "");
    fs::write(source.join("patchbay.toml"), text).unwrap();
    fs::remove_file(source.join("songs.dll")).unwrap();
    world.change(&[Change::AddLocal(source)]);

    let prepared = world.prepare(None).unwrap();
    assert!(play(&prepared).mods[0].code.is_none());
    assert_eq!(play(&prepared).shared.len(), 3);
    fs::remove_file(world.home.bindings(BUILD)).unwrap();
    assert_eq!(
        codes(&world.prepare(None).unwrap_err()),
        ["PB5101", "PB6011"]
    );
}

#[test]
fn steam_gets_the_name_of_the_instance() {
    let steam = Steam::at("C:\\Steam");
    let command = steam_command(&steam, "co-op");
    let arguments: Vec<_> = command.get_args().collect();
    assert_eq!(command.get_program(), steam.exe());
    assert_eq!(arguments, ["-applaunch", "4452700", "--patchbay=co-op"]);
}

#[test]
fn a_start_that_fails_is_reported() {
    let world = World::new();
    let prepared = world.prepare(None).unwrap();
    let steam = Steam::at(world.folder.path().join("no steam"));
    let game = |ready| Game {
        folder: world.game(),
        steam_build: "1".into(),
        branch: "public".into(),
        ready,
    };
    if steam::is_running() {
        let problem = prepared
            .start(&steam, &game(true), &world.home)
            .unwrap_err();
        assert_eq!(problem.code.id, "PB6006");
        return;
    }
    let problem = prepared
        .start(&steam, &game(false), &world.home)
        .unwrap_err();
    assert_eq!(problem.code.id, "PB6005");
    prepared.write(&world.home).unwrap();
    let old = [
        world.home.session("main"),
        world.home.log("main"),
        world.home.bootstrap_log(),
    ];
    for file in &old {
        files::write_atomic(file, b"the last session").unwrap();
    }
    let problem = prepared
        .start(&steam, &game(true), &world.home)
        .unwrap_err();
    assert_eq!(problem.code.id, "PB6012");
    assert!(
        !old.iter().any(|file| file.exists()),
        "an old session is not shown as this one"
    );
}

/// Index mode with a command that behaves like the game.
#[test]
fn index_mode_waits_for_the_result() {
    let folder = tempfile::tempdir().unwrap();
    let (output, log) = (folder.path().join("out"), folder.path().join("log"));
    let run = |line: &str, limit: Duration, task: Task| {
        let mut command = Command::new("cmd.exe");
        command.args(["/d", "/c", line]).current_dir(folder.path());
        run_index(command, &output, &log, limit, task).map_err(|problem| problem.code.id)
    };
    let long = Duration::from_secs(20);
    assert_eq!(run("exit 3", long, Task::quiet()), Err("PB6013"));
    assert_eq!(
        run("exit 0", long, Task::quiet()),
        Err("PB6013"),
        "there is no index"
    );
    assert_eq!(run("echo index> out", long, Task::quiet()), Ok(()));

    let wait = "for /l %i in () do @rem";
    let started = Instant::now();
    assert_eq!(
        run(wait, Duration::from_millis(200), Task::quiet()),
        Err("PB6013")
    );
    let stop = AtomicBool::new(true);
    assert_eq!(run(wait, long, Task::new(&|_| {}, &stop)), Err("PB6002"));
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "it was ended early"
    );
}

#[test]
fn index_mode_does_not_start_a_game_without_our_dll() {
    let world = World::new();
    install::uninstall(&world.game()).unwrap();
    let result = create_index(
        &world.home,
        &world.components,
        &world.game(),
        BUILD,
        Task::quiet(),
    );
    assert_eq!(result.unwrap_err().code.id, "PB6009");

    // With it, the plan is written before the game is started, which does not exist here.
    install::install(&world.game(), &world.components.proxy(), &world.home).unwrap();
    let result = create_index(
        &world.home,
        &world.components,
        &world.game(),
        BUILD,
        Task::quiet(),
    );
    assert_eq!(result.unwrap_err().code.id, "PB6013");
    let plan = Plan::read(&world.home.plan(INDEX_NAME)).unwrap();
    assert!(matches!(plan.mode, Mode::Index { .. }));
}
