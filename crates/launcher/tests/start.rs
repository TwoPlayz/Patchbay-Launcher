//! What happens between the click on Play and the start of the game.

use patchbay_core::Task;
use patchbay_core::diagnostic::{Diagnostic, codes};
use patchbay_core::files::write_atomic;
use patchbay_core::home::Settings;
use patchbay_core::instance::Change;
use patchbay_gameapi::{Build, GameApi};
use patchbay_launcher::backend::{Backend, RegistryAddress, VERSION};
use patchbay_launcher::demo;
use patchbay_launcher::prepare::{Analyse, Prepare, Target};
use patchbay_plan::{CodeFile, FORMAT, ModEntry, Mode, Plan, Play};
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// Finds something wrong with every mod, and that each reaches for files.
struct Strict;

impl Prepare for Strict {
    fn prepare(&self, target: &Target, _: &Path, _: Task) -> Result<(), Diagnostic> {
        write_atomic(&target.home.bindings(target.build), b"bindings")
    }

    fn renew(&self, target: &Target, task: Task) -> Result<bool, Diagnostic> {
        let is_known = target.home.game_index(target.build).exists();
        if is_known {
            self.prepare(target, Path::new(""), task)?;
        }
        Ok(is_known)
    }

    fn check(&self, _: &Target, plan: &Plan) -> Vec<Diagnostic> {
        let Mode::Play(play) = &plan.mode else {
            return Vec::new();
        };
        let refuse = |entry: &ModEntry| Diagnostic::new(&codes::MOD_INCOMPATIBLE, &*entry.name);
        play.mods.iter().map(refuse).collect()
    }

    fn look_into(
        &self,
        target: &Target,
        subject: &Path,
        others: &[PathBuf],
    ) -> Option<Vec<Diagnostic>> {
        assert!(subject.join("patchbay.toml").exists() && !others.contains(&subject.into()));
        let is_known = target.home.bindings(target.build).exists();
        is_known.then(|| {
            vec![Diagnostic::new(
                &codes::OUTSIDE_FILES,
                "it reaches for files",
            )]
        })
    }
}

/// The demo with Patchbay in its game, which was not analysed yet.
fn demo(folder: &Path) -> Backend {
    let mut backend = demo::open(folder).unwrap();
    backend.prepare = Box::new(Strict);
    let game = backend.find_game(None, Task::quiet()).unwrap();
    backend.install_into(&game.game.folder).unwrap();
    backend
}

#[test]
fn mods_are_checked_after_the_first_analysis_too() {
    let folder = TempDir::new().unwrap();
    let backend = demo(folder.path());
    let look = || backend.examine("friday-band", None, None, Task::quiet());
    assert!(look().can_start(), "before the analysis nothing is known");

    let problems = backend
        .play("friday-band", None, None, Task::quiet())
        .err()
        .unwrap();
    let errors: Vec<_> = problems
        .iter()
        .filter(|p| p.is_error())
        .map(|p| &*p.message)
        .collect();
    assert_eq!(errors, ["Double Notes", "Strict Timing"]);
    assert!(!backend.platform.is_running());
    // Now the overview knows it as well.
    let found = look();
    assert!(!found.can_start());
    assert_eq!(
        found
            .problems
            .iter()
            .filter(|problem| problem.is_error())
            .count(),
        2
    );
}

/// After an update of Patchbay. Nobody has to click for it, and the game does not start.
#[test]
fn a_known_game_is_analysed_again_by_itself() {
    let folder = TempDir::new().unwrap();
    let backend = demo(folder.path());
    let game = backend.find_game(None, Task::quiet()).unwrap();
    write_atomic(&backend.home.game_index(&game.build), b"index").unwrap();
    let found = backend.examine("friday-band", None, None, Task::quiet());
    assert!(backend.home.bindings(&game.build).exists());
    let errors: Vec<_> = found
        .problems
        .iter()
        .filter(|p| p.is_error())
        .map(|p| p.code)
        .collect();
    assert_eq!(
        errors,
        [&codes::MOD_INCOMPATIBLE; 2],
        "the mods were checked"
    );
    assert!(!backend.platform.is_running());
}

/// Finds that the newest version of one mod does not fit the game any more.
struct Broken;

impl Prepare for Broken {
    fn prepare(&self, target: &Target, _: &Path, _: Task) -> Result<(), Diagnostic> {
        write_atomic(&target.home.bindings(target.build), b"bindings")
    }

    fn renew(&self, _: &Target, _: Task) -> Result<bool, Diagnostic> {
        Ok(false)
    }

    fn check(&self, _: &Target, plan: &Plan) -> Vec<Diagnostic> {
        let Mode::Play(play) = &plan.mode else {
            return Vec::new();
        };
        let is_broken =
            |entry: &&ModEntry| entry.name == "Practice Loop" && entry.version == "2.1.0";
        let refuse = |entry: &ModEntry| Diagnostic::new(&codes::MOD_INCOMPATIBLE, &*entry.name);
        play.mods.iter().filter(is_broken).map(refuse).collect()
    }

    fn look_into(&self, _: &Target, _: &Path, _: &[PathBuf]) -> Option<Vec<Diagnostic>> {
        None
    }
}

/// An update that nobody asked for must not keep anybody from playing.
#[test]
fn a_newer_version_the_game_would_not_start_with_is_taken_back() {
    let folder = TempDir::new().unwrap();
    let mut backend = demo(folder.path());
    backend.prepare = Box::new(Broken);
    let game = backend.find_game(None, Task::quiet()).unwrap();
    backend.analyse(&game, Task::quiet()).unwrap();
    let settings = Settings::load(&backend.home).unwrap();
    let address = RegistryAddress::of(&settings).unwrap();
    let catalog = backend.shop(&address, Task::quiet()).unwrap().catalog;
    let versions = |name: &str| -> Vec<String> {
        let instance = backend.instance(name, false).unwrap();
        let installed = instance.installed().iter();
        installed
            .map(|m| format!("{} {}", m.id, m.version))
            .collect()
    };
    let make_old = |name: &str, id: &str, version: &str| {
        let instance = backend.instance(name, false).unwrap();
        let exact = format!("={version}");
        let change = Change::Add {
            id: id.parse().unwrap(),
            version: exact.parse().unwrap(),
        };
        let planned = backend
            .plan(&instance, &[change], Some(&catalog), None, Task::quiet())
            .unwrap();
        backend
            .apply(&planned, Some(&catalog), None, Task::quiet())
            .unwrap();
        let file = instance.folder().join("instance.toml");
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, text.replace(&exact, "*")).unwrap();
    };
    make_old("practice", "mika.practice_loop", "2.0.0");
    make_old("friday-band", "ravi.double_notes", "1.0.0");
    let before = versions("practice");
    assert!(before.contains(&"mika.practice_loop 2.0.0".to_owned()));

    let updated = backend.update_mods(&catalog, Some(&game), Task::quiet());
    assert_eq!(updated.mods, ["Double Notes".to_owned()].into());
    assert!(updated.asks.is_empty());
    assert_eq!(versions("practice"), before);
    let band = versions("friday-band");
    assert!(band.contains(&"ravi.double_notes 1.1.0".to_owned()));
    let found = backend.examine("practice", None, Some(&catalog), Task::quiet());
    assert!(found.can_start(), "{:?}", found.problems);
}

/// Only with Patchbay a player can get the mods of a party in the game.
#[test]
fn without_a_mod_the_game_starts_with_patchbay_too() {
    let folder = TempDir::new().unwrap();
    let backend = demo(folder.path());
    let changes =
        ["ravi.double_notes", "ravi.strict_timing"].map(|id| Change::Disable(id.parse().unwrap()));
    let instance = backend.instance("friday-band", false).unwrap();
    let planned = backend
        .plan(&instance, &changes, None, None, Task::quiet())
        .unwrap();
    backend.apply(&planned, None, None, Task::quiet()).unwrap();
    backend
        .play("friday-band", None, None, Task::quiet())
        .unwrap();
    assert!(backend.home.launch_file("friday-band").exists());
    let plan = Plan::read(&backend.home.plan("friday-band")).unwrap();
    let Mode::Play(play) = plan.mode else {
        panic!("not a game")
    };
    assert!(play.mods.is_empty());
    let off: Vec<_> = play
        .off
        .iter()
        .map(|entry| (&*entry.id, entry.is_lobby))
        .collect();
    assert_eq!(
        off,
        [("ravi.double_notes", true), ("ravi.strict_timing", true)]
    );
    assert_eq!(play.shared.len(), 3, "the menu needs the game");
}

#[test]
fn a_file_is_looked_into_before_the_player_says_yes() {
    let folder = TempDir::new().unwrap();
    let backend = demo(folder.path());
    let game = backend.find_game(None, Task::quiet()).unwrap();
    let instance = backend.instance("practice", false).unwrap();
    let mods = folder.path().join("mods");
    let add = |id: &str| Change::AddLocal(mods.join(id));
    let changes = [
        add("lou.quiet_menu/1.0.2"),
        Change::Disable("mika.practice_loop".parse().unwrap()),
    ];
    let plan = |build| backend.plan(&instance, &changes, None, build, Task::quiet());

    let planned = plan(Some(&*game.build)).unwrap();
    assert!(
        planned.notes[0]
            .message
            .contains("could not look into Quiet Menu yet")
    );
    assert_eq!(
        plan(None).unwrap().notes,
        planned.notes,
        "without a game it is the same"
    );

    backend.analyse(&game, Task::quiet()).unwrap();
    let problems = plan(Some(&*game.build)).err().unwrap();
    assert_eq!(problems[0].code.id, "PB4001");
}

/// Steam starts the game from the folder it knows, whatever was chosen here.
#[test]
fn a_folder_steam_does_not_use_cannot_be_started() {
    let folder = TempDir::new().unwrap();
    let backend = demo(folder.path());
    let known = backend.find_game(None, Task::quiet()).unwrap().game.folder;
    let copy = folder.path().join("copy of the game");
    copy_folder(&known, &copy);
    let look = |chosen: &Path| backend.examine("main", Some(chosen), None, Task::quiet());
    let errors = |problems: &[Diagnostic]| -> Vec<String> {
        problems
            .iter()
            .filter(|p| p.is_error())
            .map(|p| p.message.clone())
            .collect()
    };

    let expected = format!("Steam starts the game from {}, not from", known.display());
    let found = look(&copy);
    assert!(!found.can_start());
    assert!(
        errors(&found.problems)[0].starts_with(&expected),
        "{:?}",
        found.problems
    );
    assert!(
        found.game.unwrap().has_files,
        "it can still be removed there"
    );
    let problems = backend
        .play("main", Some(&copy), None, Task::quiet())
        .err()
        .unwrap();
    assert!(errors(&problems)[0].starts_with(&expected), "{problems:?}");

    // The same folder in another spelling.
    let found = look(Path::new(&known.to_str().unwrap().to_uppercase()));
    assert!(found.can_start(), "{:?}", found.problems);
    assert_eq!(found.game.unwrap().game.steam_build, "27382270");

    let record = folder
        .path()
        .join("steam/steamapps/appmanifest_4452700.acf");
    std::fs::write(&record, "in a form from the future").unwrap();
    assert!(
        look(&copy).can_start(),
        "that is what choosing a folder is for"
    );
    std::fs::remove_file(&record).unwrap();
    assert_eq!(
        errors(&look(&copy).problems),
        ["STAGE TOUR is not installed in Steam"]
    );
}

fn copy_folder(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_folder(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// The program was started inside of the zip file, or a virus scanner was faster. There are no
/// components next to the test either.
#[test]
fn missing_files_of_patchbay_are_one_problem_with_a_way_out() {
    let folder = TempDir::new().unwrap();
    let backend = demo(folder.path());
    let game = backend.find_game(None, Task::quiet()).unwrap().game.folder;
    std::fs::remove_dir_all(backend.home.components(VERSION)).unwrap();
    let mut found = backend.examine("main", None, None, Task::quiet()).problems;
    found.retain(|problem| problem.code == &codes::COMPONENTS_MISSING);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].help[0].contains("unpack the whole zip file"),
        "{:?}",
        found[0].help
    );
    assert_eq!(backend.install_into(&game).unwrap_err(), found[0]);

    // Without a game it matters just as much.
    std::fs::remove_file(game.join("StageTour.exe")).unwrap();
    let found = backend.examine("main", None, None, Task::quiet()).problems;
    let codes: Vec<_> = found.iter().map(|problem| problem.code.id).collect();
    assert_eq!(codes, ["PB6010", "PB6004"]);
}

/// The real thing with a game that contains nothing, and mods that cannot be read.
#[test]
fn what_was_found_is_remembered_and_a_lost_index_is_made_again() {
    let folder = TempDir::new().unwrap();
    let backend = demo::open(&folder.path().join("demo")).unwrap();
    let (home, components) = (&backend.home, &backend.components);
    let build = Build {
        game_assembly: "a".repeat(64),
        metadata: "b".repeat(64),
        unity: "6000.3.19f1".into(),
    };
    let api = GameApi {
        build,
        strings: Vec::new(),
        signatures: Vec::new(),
        assemblies: Vec::new(),
        types: Vec::new(),
    };
    let build = api.build.id();
    // Any assemblies are good enough for mods that use nothing of them.
    let assembly = patchbay_bindgen::generate(&api).unwrap().dll;
    write_atomic(&components.api(), &assembly).unwrap();
    write_atomic(&components.game_api(), &assembly).unwrap();
    api.write(&home.game_index(&build)).unwrap();

    let target = Target {
        home,
        components,
        build: &build,
        without_sandbox: false,
    };
    let analyse = Analyse::default();
    let work = folder.path().join("demo/mods/ann_k.neon_frets");
    let broken = work.join("1.0.0");
    let readable = folder.path().join("readable");
    copy_folder(&broken, &readable);
    write_atomic(&readable.join("neon_frets.dll"), &assembly).unwrap();
    let look = |subject: &PathBuf| analyse.look_into(&target, subject, &[work.join("1.1.0")]);
    assert_eq!(look(&readable), None, "nothing is known about the game");
    analyse
        .prepare(&target, folder.path(), Task::quiet())
        .unwrap();
    assert_eq!(look(&readable), Some(Vec::new()));
    assert_eq!(look(&broken), None);
    let check = |mods: &[&Path], bindings: &str| analyse.check(&target, &plan(mods, bindings));
    let codes = |problems: Vec<Diagnostic>| -> Vec<&str> {
        problems.iter().map(|problem| problem.code.id).collect()
    };

    let found = check(&[&broken], "one");
    assert_eq!(
        found[0].message,
        "Neon Frets 1.0.0 does not fit this version of the game"
    );
    assert!(
        found[0].notes[0].starts_with("PB4011: "),
        "{:?}",
        found[0].notes
    );
    assert!(check(&[], "one").is_empty());

    // The index is enough for new bindings.
    let made = std::fs::read(home.bindings(&build)).unwrap();
    std::fs::remove_file(home.bindings(&build)).unwrap();
    assert!(analyse.renew(&target, Task::quiet()).unwrap());
    assert_eq!(std::fs::read(home.bindings(&build)).unwrap(), made);

    // The same mods are not read again, even if everything is gone.
    std::fs::remove_file(home.game_index(&build)).unwrap();
    std::fs::remove_file(home.bindings(&build)).unwrap();
    assert!(
        !analyse.renew(&target, Task::quiet()).unwrap(),
        "this would start the game"
    );
    assert_eq!(codes(check(&[&broken], "one")), ["PB5005"]);
    // Other bindings mean another game or another Patchbay.
    assert_eq!(codes(check(&[&broken], "two")), ["PB6011"]);
    api.write(&home.game_index(&build)).unwrap();
    analyse
        .prepare(&target, folder.path(), Task::quiet())
        .unwrap();
    assert_eq!(
        codes(check(&[&broken, &work.join("1.1.0")], "two")),
        ["PB5005", "PB5005"]
    );
}

fn plan(mods: &[&Path], bindings: &str) -> Plan {
    let entry = |folder: &&Path| ModEntry {
        id: "ann_k.neon_frets".into(),
        name: "Neon Frets".into(),
        version: folder.file_name().unwrap().to_string_lossy().into_owned(),
        folder: folder.to_path_buf(),
        code: None,
        uses: Vec::new(),
        capabilities: Vec::new(),
        hosts: Vec::new(),
        party: Vec::new(),
        needed_by: Vec::new(),
    };
    let file = |sha256: &str| CodeFile {
        path: PathBuf::new(),
        sha256: sha256.into(),
    };
    let play = Play {
        dotnet: PathBuf::new(),
        framework: Vec::new(),
        runtime: file(""),
        shared: vec![file(bindings)],
        session: PathBuf::new(),
        data: PathBuf::new(),
        mods: mods.iter().map(entry).collect(),
        off: Vec::new(),
        helper: None,
    };
    let mode = Mode::Play(Box::new(play));
    Plan {
        format: FORMAT,
        instance: "main".into(),
        mode,
        log: PathBuf::new(),
    }
}
