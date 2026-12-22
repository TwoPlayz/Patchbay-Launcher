//! What the running game asks this program for, with the demo in place of the registry.

use patchbay_core::diagnostic::Diagnostic;
use patchbay_core::files::write_atomic;
use patchbay_core::home::Settings;
use patchbay_core::instance::Change;
use patchbay_core::launch::Prepared;
use patchbay_core::registry::{Source, Trust};
use patchbay_core::steam::{Game, Steam};
use patchbay_core::{Home, ModId, Task};
use patchbay_launcher::backend::Backend;
use patchbay_launcher::platform::{Follow, Platform};
use patchbay_launcher::{demo, from_game};
use patchbay_plan::request::{Answer, OfferState};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

const INSTANCE: &str = "friday-band";

/// Asks like the runtime does.
fn ask(backend: &Backend, ask: Value) -> Answer {
    let request = json!({ "format": 1, "id": "ab12", "ask": ask }).to_string();
    write_atomic(&backend.home.request(INSTANCE), request.as_bytes()).unwrap();
    from_game::answer(backend, INSTANCE).unwrap();
    let text = std::fs::read_to_string(backend.home.answer(INSTANCE)).unwrap();
    let answer: Answer = serde_json::from_str(&text).unwrap();
    assert_eq!((answer.format, &*answer.id), (1, "ab12"));
    answer
}

fn mods(kind: &str, mods: &[(&str, &str)]) -> Value {
    let mods: serde_json::Map<_, _> = mods
        .iter()
        .map(|(id, version)| (id.to_string(), json!(version)))
        .collect();
    json!({ "kind": kind, "mods": mods })
}

fn suggest(id: &str, reason: &str) -> Value {
    json!({ "kind": "suggest", "mod": id, "by": "Hits", "reason": reason })
}

/// What the player does in the launcher.
fn change(backend: &Backend, change: Change) {
    let instance = backend.instance(INSTANCE, false).unwrap();
    let planned = backend
        .plan(&instance, &[change], None, None, Task::quiet())
        .unwrap();
    backend.apply(&planned, None, None, Task::quiet()).unwrap();
}

fn switch_off(backend: &Backend, id: &str) {
    change(backend, Change::Disable(id.parse().unwrap()));
}

/// The demo with Patchbay in its game.
fn demo(folder: &Path) -> Backend {
    let backend = demo::open(folder).unwrap();
    let game = backend.find_game(None, Task::quiet()).unwrap();
    backend.install_into(&game.game.folder).unwrap();
    backend.analyse(&game, Task::quiet()).unwrap();
    backend
}

fn installed(backend: &Backend) -> Vec<String> {
    let instance = backend.instance(INSTANCE, false).unwrap();
    let state = |on| if on { "" } else { " off" };
    let mut mods: Vec<_> = instance
        .installed()
        .iter()
        .map(|locked| format!("{} {}{}", locked.id, locked.version, state(locked.enabled)))
        .collect();
    mods.sort();
    mods
}

fn states(answer: &Answer) -> Vec<(&str, OfferState)> {
    answer
        .offers
        .iter()
        .map(|offer| (&*offer.name, offer.state))
        .collect()
}

#[test]
fn the_mods_of_a_party_come_from_the_store() {
    let folder = TempDir::new().unwrap();
    let backend = demo(folder.path());
    switch_off(&backend, "ravi.strict_timing");
    let before = installed(&backend);
    let party = [
        ("ravi.double_notes", "1.1.0"),
        ("ravi.strict_timing", "1.0.0"),
        ("rumi.golden_notes", "1.1.0"),
        ("patchlab.noteskins", "1.3.1"),
        ("zoe.homemade", "0.1.0"),
        ("bo_w.hud_tweaks", "1.0.0"),
        // No party needs these, whatever another player says.
        ("juno.photo_mode", "1.1.0"),
        ("../evil", "1.0.0"),
        ("mika.practice_loop", "newest"),
    ];
    let answer = ask(&backend, mods("look", &party));
    assert_eq!(answer.problem, None);
    let expected = [
        ("HUD Tweaks", OfferState::Refused),
        ("Note Skins", OfferState::Store),
        ("Double Notes", OfferState::Here),
        ("Strict Timing", OfferState::Off),
        ("Golden Notes", OfferState::Store),
        ("zoe.homemade", OfferState::Unknown),
    ];
    let sorted = |mut list: Vec<(&'static str, OfferState)>| {
        list.sort_by_key(|(name, _)| *name);
        list
    };
    let mut found = states(&answer);
    found.sort_by_key(|(name, _)| *name);
    assert_eq!(found, sorted(expected.to_vec()));
    assert!(answer.offers.iter().any(|offer| {
        offer.reason.as_deref()
            == Some("Withdrawn for safety: It could delete the settings of other mods.")
    }));
    assert!(answer.download_size > 0 && answer.now.is_none());
    assert_eq!(installed(&backend), before, "a look changes nothing");

    let answer = ask(&backend, mods("get", &party));
    assert_eq!((answer.problem, answer.also), (None, vec![]));
    let expected = [
        "patchlab.noteskins 1.3.1",
        "ravi.double_notes 1.1.0",
        "ravi.strict_timing 1.0.0",
        "rumi.golden_notes 1.1.0",
    ];
    assert_eq!(installed(&backend), expected);
    let now = answer.now.unwrap();
    let library = now
        .mods
        .iter()
        .find(|entry| entry.id == "patchlab.noteskins")
        .unwrap();
    assert_eq!(
        library.needed_by,
        ["Golden Notes"],
        "it only came with that mod"
    );
    assert!(now.off.is_empty());

    let nothing = ask(&backend, mods("get", &[("zoe.homemade", "0.1.0")]));
    assert_eq!(
        nothing.problem.unwrap(),
        "None of these mods can be installed."
    );
}

/// The player in front of the window with the question.
struct Asked {
    platform: Box<dyn Platform>,
    says_yes: bool,
    seen: Arc<Mutex<Vec<String>>>,
}

impl Platform for Asked {
    fn steam(&self) -> Result<Steam, Diagnostic> {
        self.platform.steam()
    }

    fn start(
        &self,
        prepared: &Prepared,
        steam: &Steam,
        game: &Game,
        home: &Home,
    ) -> Result<Box<dyn Follow>, Diagnostic> {
        self.platform.start(prepared, steam, game, home)
    }

    fn start_without_mods(&self, steam: &Steam) -> Result<(), Diagnostic> {
        self.platform.start_without_mods(steam)
    }

    fn is_running(&self) -> bool {
        self.platform.is_running()
    }

    fn stop(&self) -> Result<(), Diagnostic> {
        self.platform.stop()
    }

    fn open_registry(&self, location: &str) -> Result<Box<dyn Source>, Diagnostic> {
        self.platform.open_registry(location)
    }

    fn ask(&self, question: &str) -> bool {
        self.seen.lock().unwrap().push(question.to_owned());
        self.says_yes
    }

    fn open_page(&self, address: &str) -> Result<(), Diagnostic> {
        self.seen.lock().unwrap().push(format!("opened {address}"));
        Ok(())
    }
}

/// What the player sees from now on.
fn watch(backend: &mut Backend, says_yes: bool) -> Arc<Mutex<Vec<String>>> {
    let seen = Arc::default();
    let nobody = Box::new(patchbay_launcher::platform::Desktop);
    let platform = std::mem::replace(&mut backend.platform, nobody);
    backend.platform = Box::new(Asked {
        platform,
        says_yes,
        seen: Arc::clone(&seen),
    });
    seen
}

/// The other mod only names it. The player sees what the store has, and gets that after a yes.
#[test]
fn a_mod_can_suggest_another_one() {
    let folder = TempDir::new().unwrap();
    let mut backend = demo(folder.path());
    switch_off(&backend, "ravi.strict_timing");
    let before = installed(&backend);

    let seen = watch(&mut backend, false);
    let answer = ask(
        &backend,
        suggest("rumi.golden_notes", "Gold\n\n\"looks\" \u{202e}good"),
    );
    assert_eq!(
        (answer.problem, answer.agreed, answer.now),
        (None, false, None)
    );
    let question = seen.lock().unwrap().pop().unwrap();
    let start = "Hits would like to install Golden Notes 1.1.0 (";
    assert!(question.starts_with(start), "{question}");
    let end = "). It says: \"Gold 'looks' good\"\n\nNote Skins 1.3.1 is installed too.\n\nDo you want to install it?";
    assert!(question.ends_with(end), "{question}");
    // What cannot be used is not even asked about.
    for id in ["zoe.homemade", "../../evil", "ravi.double_notes"] {
        let answer = ask(&backend, suggest(id, ""));
        assert!(
            answer.problem.is_some() && !answer.agreed && answer.now.is_none(),
            "{id}"
        );
    }
    assert!(seen.lock().unwrap().is_empty());
    assert_eq!(installed(&backend), before, "nothing has changed so far");

    let seen = watch(&mut backend, true);
    let answer = ask(&backend, suggest("rumi.golden_notes", ""));
    assert_eq!((answer.problem, answer.agreed), (None, true));
    assert_eq!(answer.now.unwrap().mods.len(), 3);
    // The version before was withdrawn.
    ask(&backend, suggest("bo_w.hud_tweaks", ""));
    let answer = ask(&backend, suggest("ravi.strict_timing", ""));
    assert_eq!((answer.problem, answer.now.unwrap().off.len()), (None, 0));
    let last = seen.lock().unwrap().pop().unwrap();
    let expected =
        "Hits would like to switch on Strict Timing 1.0.0.\n\nDo you want to switch it on?";
    assert_eq!(last, expected);
    let expected = [
        "bo_w.hud_tweaks 1.1.0",
        "patchlab.noteskins 1.3.1",
        "ravi.double_notes 1.1.0",
        "ravi.strict_timing 1.0.0",
        "rumi.golden_notes 1.1.0",
    ];
    assert_eq!(installed(&backend), expected);
}

#[test]
fn a_mod_can_ask_to_open_a_page() {
    let folder = TempDir::new().unwrap();
    let mut backend = demo(folder.path());
    let open = |address: &str| json!({ "kind": "open", "address": address, "by": "Hits", "reason": "x".repeat(500) });
    // Nobody is there to say yes.
    assert!(!ask(&backend, open("https://a.org/b")).agreed);

    let seen = watch(&mut backend, false);
    assert!(!ask(&backend, open("https://a.org/b")).agreed);
    let question = seen.lock().unwrap().pop().unwrap();
    assert!(
        question.contains("\n\nhttps://a.org/b\n\n") && question.len() < 300,
        "{question}"
    );
    let seen = watch(&mut backend, true);
    assert!(ask(&backend, open("https://a.org/b")).agreed);
    assert_eq!(
        seen.lock().unwrap().pop().unwrap(),
        "opened https://a.org/b"
    );
    seen.lock().unwrap().clear();
    for wrong in [
        "http://a.org",
        "file:///C:/a.exe",
        "C:\\a.exe",
        "https://a.org/ b",
        "steam://run/1",
    ] {
        let answer = ask(&backend, open(wrong));
        assert!(answer.problem.is_some() && !answer.agreed, "{wrong}");
    }
    assert!(seen.lock().unwrap().is_empty());
}
/// Later the player gets updates, and is told what else changes.
#[test]
fn an_older_version_of_the_host_is_followed() {
    let folder = TempDir::new().unwrap();
    let backend = demo(folder.path());
    let answer = ask(&backend, mods("get", &[("ravi.double_notes", "1.0.0")]));
    assert_eq!(answer.problem, None);
    assert_eq!(
        installed(&backend),
        ["ravi.double_notes 1.0.0", "ravi.strict_timing 1.0.0"]
    );
    let instance = backend.instance(INSTANCE, false).unwrap();
    let id: ModId = "ravi.double_notes".parse().unwrap();
    assert_eq!(instance.wanted()[&id].version.to_string(), "*");
}

/// A mod from a file has no other source than the player who has it.
#[test]
fn a_file_on_this_computer_is_told_apart() {
    let folder = TempDir::new().unwrap();
    let backend = demo(folder.path());
    let local = folder.path().join("mods").join("me.my_first_mod");
    let manifest = local.join("patchbay.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(
        &manifest,
        text.replace("side = \"client\"", "side = \"lobby\""),
    )
    .unwrap();
    let version = patchbay_core::ManifestFile::read(&local)
        .unwrap()
        .manifest
        .version
        .to_string();
    let party = [("me.my_first_mod", &*version)];
    assert_eq!(
        ask(&backend, mods("look", &party)).offers[0].state,
        OfferState::Unknown
    );

    change(&backend, Change::AddLocal(local));
    // The game only asks because the builds differ.
    assert_eq!(
        ask(&backend, mods("look", &party)).offers[0].state,
        OfferState::Here
    );
    switch_off(&backend, "me.my_first_mod");
    assert_eq!(
        ask(&backend, mods("look", &party)).offers[0].state,
        OfferState::Off
    );
    assert_eq!(ask(&backend, mods("get", &party)).problem, None);
    let instance = backend.instance(INSTANCE, false).unwrap();
    let locked = instance.find(&"me.my_first_mod".parse().unwrap()).unwrap();
    assert!(
        locked.enabled && locked.trust == Trust::Local,
        "the file stays in use"
    );
}

/// Its author builds it again, or the player gets a newer file: the running game goes on with what is
/// installed, and switching it on brings nothing new.
#[test]
fn a_changed_file_does_not_keep_a_mod_from_being_switched_on() {
    let folder = TempDir::new().unwrap();
    let mut backend = demo(folder.path());
    let local = folder.path().join("mods").join("me.my_first_mod");
    change(&backend, Change::AddLocal(local.clone()));
    let ids = ["me.my_first_mod", "ravi.strict_timing"];
    ids.iter().for_each(|id| switch_off(&backend, id));
    watch(&mut backend, true);
    let hash = || {
        let instance = backend.instance(INSTANCE, false).unwrap();
        instance
            .find(&"me.my_first_mod".parse().unwrap())
            .unwrap()
            .sha256
            .clone()
    };
    let before = hash();

    let manifest = local.join("patchbay.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, text.replace("[mod]", "[mod]\n# another build")).unwrap();
    // Neither for this mod nor for another one.
    for id in ids {
        let answer = ask(&backend, suggest(id, ""));
        assert_eq!((answer.problem, answer.agreed), (None, true), "{id}");
        assert_eq!(hash(), before);
    }
    let instance = backend.instance(INSTANCE, false).unwrap();
    let planned = backend
        .plan(&instance, &[], None, None, Task::quiet())
        .unwrap();
    assert_eq!(
        planned.steps.len(),
        1,
        "the launcher still brings the new build"
    );
}

/// The check before the start refuses the mod, which is only possible with its files.
#[test]
fn what_would_stop_the_next_start_is_taken_back() {
    let folder = TempDir::new().unwrap();
    let mut backend = demo(folder.path());
    let source = folder.path().join("mods/jo_m.session_stats/0.2.0");
    change(&backend, Change::AddLocal(source));
    switch_off(&backend, "jo_m.session_stats");
    let before = installed(&backend);
    watch(&mut backend, true);
    let answer = ask(&backend, suggest("jo_m.session_stats", ""));
    assert!(answer.problem.unwrap().contains("Session Stats"));
    assert!(answer.now.is_none());
    assert_eq!(installed(&backend), before);
}

#[test]
fn without_a_store_the_game_still_gets_an_answer() {
    let folder = TempDir::new().unwrap();
    let backend = demo(folder.path());
    let party = mods(
        "look",
        &[
            ("rumi.golden_notes", "1.1.0"),
            ("ravi.double_notes", "1.1.0"),
        ],
    );
    let mut settings = Settings::load(&backend.home).unwrap();
    let registry = settings.registry.replace("C:\\does\\not\\exist".to_owned());
    settings.save(&backend.home).unwrap();
    let answer = ask(&backend, party.clone());
    assert!(answer.problem.is_some() && answer.offers.is_empty());
    // What is there needs no store.
    switch_off(&backend, "ravi.strict_timing");
    assert_eq!(
        ask(&backend, mods("get", &[("ravi.strict_timing", "1.0.0")])).problem,
        None
    );

    // Then every mod can only come from the host.
    settings.registry = None;
    settings.registry_keys.clear();
    settings.save(&backend.home).unwrap();
    let answer = ask(&backend, party);
    let expected = [
        ("Double Notes", OfferState::Here),
        ("rumi.golden_notes", OfferState::Unknown),
    ];
    assert_eq!(states(&answer), expected);
    assert!(registry.is_some());

    write_atomic(&backend.home.request(INSTANCE), b"{}").unwrap();
    assert!(from_game::answer(&backend, INSTANCE).is_err());
    assert!(from_game::answer(&backend, "..\\main").is_err());
}
