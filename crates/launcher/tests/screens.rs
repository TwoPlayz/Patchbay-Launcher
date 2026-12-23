//! Uses the whole program like a player, with the demo in place of Steam, the game and the network.
//!
//! Set `PATCHBAY_SHOTS` to a folder to get a picture of every screen on the way.

#[path = "screens/update.rs"]
mod update;

use eframe::egui::{
    DroppedFile, Event, Key, Modifiers, OutputCommand, PointerButton, accesskit::Role, vec2,
};
use egui_kittest::kittest::{By, NodeT, Queryable};
use egui_kittest::{Harness, Node};
use patchbay_core::diagnostic::{Diagnostic, codes};
use patchbay_core::files::write_atomic;
use patchbay_core::home::Settings;
use patchbay_core::instance::{Change, Instances};
use patchbay_core::launch::{Components, Phase, Prepared};
use patchbay_core::package::Unpacked;
use patchbay_core::registry::Source;
use patchbay_core::steam::{Game, Steam};
use patchbay_core::{Home, ModId, Task, Version};
use patchbay_launcher::app::App;
use patchbay_launcher::backend::{Backend, RegistryAddress};
use patchbay_launcher::demo;
use patchbay_launcher::pads::{Button, Kind};
use patchbay_launcher::platform::{Follow, Platform, Seen};
use patchbay_launcher::prepare::{Prepare, Target};
use patchbay_plan::{Mode, Plan};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::TempDir;

struct Player {
    folder: PathBuf,
    harness: Harness<'static, Option<App>>,
    shots: Option<PathBuf>,
    size: &'static str,
}

const LARGE: (&str, f32, f32) = ("1280x800", 1280.0, 800.0);
const SMALL: (&str, f32, f32) = ("900x600", 900.0, 600.0);

impl Player {
    fn new(folder: &Path, size: (&'static str, f32, f32), link: Option<&str>) -> Self {
        // Set before any thread of the program runs, and always to the same value.
        unsafe { std::env::set_var("PATCHBAY_NO_WINDOWS", "1") };
        Self::with(demo::open(folder).unwrap(), folder, size, link)
    }

    fn with(
        backend: Backend,
        folder: &Path,
        (size, width, height): (&'static str, f32, f32),
        link: Option<&str>,
    ) -> Self {
        let link = link.map(str::to_owned);
        let mut backend = Some(backend);
        let harness = Harness::builder()
            .with_size(vec2(width, height))
            .wgpu()
            .build_state(
                move |context, app: &mut Option<App>| {
                    match app {
                        // The fonts it brings can be used from the next frame on.
                        None => {
                            *app = Some(App::new(context, backend.take().unwrap(), link.as_deref()))
                        }
                        Some(app) => app.show(context),
                    }
                },
                None,
            );
        let shots = std::env::var_os("PATCHBAY_SHOTS").map(PathBuf::from);
        let mut player = Self {
            folder: folder.to_owned(),
            harness,
            shots,
            size,
        };
        player.settle();
        player
    }

    /// Past the first start, with Patchbay in the game folder and the game analysed.
    fn ready(folder: &Path, size: (&'static str, f32, f32), link: Option<&str>) -> Self {
        let mut player = Self::new(folder, size, None);
        player.click("Continue");
        player.click("Continue");
        player.click("Add Patchbay to the game");
        drop(player);
        let backend = demo::open(folder).unwrap();
        let game = backend.find_game(None, Task::quiet()).unwrap();
        backend.analyse(&game, Task::quiet()).unwrap();
        // Started again, like on the next day.
        Self::new(folder, size, link)
    }

    /// Lets the program work until it waits for the player.
    fn settle(&mut self) {
        let start = Instant::now();
        // Several quiet frames in a row, because a result may ask for more, and a dialog takes some
        // to find its size.
        let mut quiet = 0;
        while quiet < 5 {
            self.harness.step();
            let is_idle = self.harness.state().as_ref().is_some_and(App::is_idle);
            quiet = if is_idle { quiet + 1 } else { 0 };
            assert!(
                start.elapsed() < Duration::from_secs(60),
                "the program does not come to rest"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn wait_for(&mut self, text: &str) {
        let start = Instant::now();
        while !self.sees(text) {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "`{text}` never appeared"
            );
            std::thread::sleep(Duration::from_millis(20));
            self.harness.step();
        }
        // The first frame of a dialog only finds its size, and nothing in it can be clicked yet.
        self.harness.step();
    }

    fn sees(&self, text: &str) -> bool {
        self.harness
            .query_all_by_label_contains(text)
            .next()
            .is_some()
    }

    /// The last one with this name: what is on top is drawn last.
    fn button<'a>(&'a self, name: &'a str) -> Node<'a> {
        let all = self.harness.query_all_by_role_and_label(Role::Button, name);
        all.last()
            .unwrap_or_else(|| panic!("there is no button `{name}`"))
    }

    fn is_disabled(&self, name: &str) -> bool {
        self.button(name).accesskit_node().is_disabled()
    }

    /// Opens the page of a mod from a list.
    fn open(&mut self, name: &str) {
        let link = |node: &Node| matches!(node.accesskit_node().role(), Role::Button | Role::Link);
        let found = self.harness.query_all_by_label(name).rfind(link);
        found.unwrap_or_else(|| panic!("no way to {name}")).click();
        self.settle();
    }

    /// Clicks and waits for the consequences.
    fn click(&mut self, name: &'static str) {
        self.press(name);
        self.settle();
    }

    fn press(&mut self, name: &'static str) {
        assert!(!self.is_disabled(name), "`{name}` is disabled");
        self.bring(|player| player.button(name));
        self.button(name).click();
        self.harness.step();
    }

    /// Scrolls to something, as a click only reaches what can be seen.
    fn bring(&mut self, find: impl Fn(&Self) -> Node<'_>) {
        let window = self.harness.ctx.content_rect();
        if !window.contains_rect(find(self).rect()) {
            find(self).scroll_to_me();
            self.harness.run_steps(40);
        }
    }

    /// Into the field that has the keyboard.
    fn paste(&mut self, text: &str) {
        self.harness.event(Event::Paste(text.to_owned()));
        self.settle();
    }

    /// Drops the file or folder of a mod on the window.
    fn drop_mod(&mut self, path: &str) {
        let path = Some(self.folder.join("mods").join(path));
        self.harness.input_mut().dropped_files.push(DroppedFile {
            path,
            ..DroppedFile::default()
        });
        self.settle();
    }

    /// With the tabs at the top, and to the pages of an instance from there.
    fn go_to(&mut self, screen: &str) {
        let (tab, pages) = match screen {
            "Mods" => ("Instances", &["Manage mods"][..]),
            "Add mods" => ("Instances", &["Manage mods", "Add mods"][..]),
            "Log" => ("Instances", &["Open the log"][..]),
            tab => (tab, &[][..]),
        };
        let mut tabs = self.harness.query_all_by_role_and_label(Role::Button, tab);
        tabs.next().unwrap().click();
        drop(tabs);
        self.settle();
        for page in pages {
            // It also says how many updates there are.
            let find = |player: &Self| {
                let mut all = player.harness.query_all_by_label_contains(page);
                all.next().unwrap().rect().center()
            };
            let window = self.harness.ctx.content_rect();
            assert!(window.contains(find(self)), "{page} is out of sight");
            let mut all = self.harness.query_all_by_label_contains(page);
            all.next().unwrap().click();
            drop(all);
            self.settle();
        }
    }

    fn app(&self) -> &App {
        self.harness.state().as_ref().unwrap()
    }

    /// Presses buttons of a controller, one after the other.
    fn pad(&mut self, buttons: &[Button]) {
        for button in buttons {
            self.app().pads.press(*button);
            self.settle();
            // What was opened has to be seen before something in it gets the focus.
            self.harness.run_steps(3);
        }
    }

    /// The name of what has the focus.
    fn focused(&self) -> String {
        let all = self.harness.query_all(By::new());
        let mut found = all.filter(|node| node.accesskit_node().is_focused());
        let found = found.next().map(|node| node.accesskit_node());
        let name = found.and_then(|node| node.label().or(node.value()));
        name.unwrap_or_default()
    }

    /// Goes in one direction until something with this name has the focus.
    fn pad_to(&mut self, direction: Button, name: &str) {
        let mut seen = Vec::new();
        while !self.focused().starts_with(name) {
            seen.push(self.focused());
            assert!(
                seen.len() < 40,
                "no way {direction:?} to `{name}`: {seen:?}"
            );
            self.pad(&[direction]);
        }
    }

    fn shot(&mut self, name: &str) {
        let Some(folder) = &self.shots else { return };
        let path = folder.join(format!("{name}-{}.png", self.size));
        std::fs::create_dir_all(folder).unwrap();
        self.harness.step();
        self.harness.render().unwrap().save(path).unwrap();
    }

    /// Id and version of what is installed, read from the disk.
    fn installed(&self, instance: &str) -> Vec<String> {
        let home = Home::new(self.folder.join("home")).unwrap();
        let instance = Instances::new(&home).open(instance).unwrap();
        let mut list: Vec<_> = instance
            .installed()
            .iter()
            .map(|m| format!("{} {}", m.id, m.version))
            .collect();
        list.sort();
        list
    }

    fn is_on(&self, id: &str) -> bool {
        let home = Home::new(self.folder.join("home")).unwrap();
        let instance = Instances::new(&home).open("main").unwrap();
        instance.find(&id.parse().unwrap()).unwrap().enabled
    }

    /// What is in the field.
    fn search(&self) -> String {
        let field = self.harness.get_by_role(Role::TextInput);
        field.accesskit_node().value().unwrap_or_default()
    }

    fn has(&self, instance: &str, installed: &str) -> bool {
        self.installed(instance)
            .iter()
            .any(|entry| entry == installed)
    }
}

/// Installs a version that is not the newest one, as somebody has it who was away for a while.
fn install_old(folder: &Path, instance: &str, id: &str, version: &str) {
    let backend = demo::open(folder).unwrap();
    let settings = Settings::load(&backend.home).unwrap();
    let address = RegistryAddress::of(&settings).unwrap();
    let shop = backend.shop(&address, Task::quiet()).unwrap();
    let exact = format!("={version}");
    let change = Change::Add {
        id: id.parse().unwrap(),
        version: exact.parse().unwrap(),
    };
    let catalog = Some(&shop.catalog);
    let old = backend.instance(instance, false).unwrap();
    let planned = backend
        .plan(&old, &[change], catalog, None, Task::quiet())
        .unwrap();
    backend
        .apply(&planned, catalog, None, Task::quiet())
        .unwrap();
    let file = old.folder().join("instance.toml");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains(&exact));
    std::fs::write(&file, text.replace(&exact, "*")).unwrap();
}

/// Name and version of every mod on the disk.
fn stored(folder: &Path) -> Vec<String> {
    let all = Unpacked::all(&folder.join("home/cache"));
    let mut all: Vec<_> = all
        .iter()
        .map(|unpacked| format!("{} {}", unpacked.manifest.name, unpacked.manifest.version))
        .collect();
    all.sort();
    all
}

/// The demo with a game that does what a test says: what is seen of it, and whether it runs. Also
/// whether links open Patchbay.
#[derive(Clone)]
struct Scripted(Arc<Mutex<(Seen, bool)>>, Arc<Mutex<Option<bool>>>);

impl Scripted {
    /// Clicks on Play in a program that waits for Steam.
    fn start(folder: &Path) -> (Self, Player) {
        drop(Player::ready(folder, SMALL, None));
        let script = Self::new();
        let mut player = script.open(folder);
        script.start_again(&mut player);
        (script, player)
    }

    fn new() -> Self {
        let state = (Seen::new(Phase::Waiting, None), false);
        Self(Arc::new(Mutex::new(state)), Arc::default())
    }

    fn open(&self, folder: &Path) -> Player {
        let mut backend = demo::open(folder).unwrap();
        backend.platform = Box::new(ScriptedPlatform(backend.platform, self.clone()));
        Player::with(backend, folder, SMALL, None)
    }

    fn start_again(&self, player: &mut Player) {
        self.set(Seen::new(Phase::Waiting, None), false);
        player.click("Play");
        player.wait_for("Waiting for Steam to start the game");
    }

    fn set(&self, seen: Seen, is_running: bool) {
        *self.0.lock().unwrap() = (seen, is_running);
    }
}

impl Follow for Scripted {
    fn poll(&mut self) -> Seen {
        self.0.lock().unwrap().0.clone()
    }
}

struct ScriptedPlatform(Box<dyn Platform>, Scripted);

impl Platform for ScriptedPlatform {
    fn steam(&self) -> Result<Steam, Diagnostic> {
        self.0.steam()
    }

    fn start(
        &self,
        _: &Prepared,
        _: &Steam,
        _: &Game,
        _: &Home,
    ) -> Result<Box<dyn Follow>, Diagnostic> {
        Ok(Box::new(self.1.clone()))
    }

    fn start_without_mods(&self, steam: &Steam) -> Result<(), Diagnostic> {
        self.0.start_without_mods(steam)
    }

    fn is_running(&self) -> bool {
        self.1.0.lock().unwrap().1
    }

    fn open_registry(&self, location: &str) -> Result<Box<dyn Source>, Diagnostic> {
        self.0.open_registry(location)
    }

    /// `main` is the only one a test plays.
    fn find_running(&self, _: &Home) -> Option<(String, Box<dyn Follow>)> {
        let game = Box::new(self.1.clone());
        self.is_running().then(|| ("main".to_owned(), game as _))
    }

    /// By force, so that the game cannot say that it was closed.
    fn stop(&self) -> Result<(), Diagnostic> {
        let mut game = self.1.0.lock().unwrap();
        *game = (
            Seen {
                phase: Phase::Crashed,
                ..game.0.clone()
            },
            false,
        );
        drop(game);
        // The watching thread sees it first.
        std::thread::sleep(Duration::from_millis(900));
        Ok(())
    }

    fn opens_windows(&self) -> bool {
        false
    }

    fn open_links(&self, is_on: bool) -> Result<(), Diagnostic> {
        *self.1.1.lock().unwrap() = Some(is_on);
        Ok(())
    }
}

#[test]
fn from_the_first_start_to_the_running_game() {
    for size in [LARGE, SMALL] {
        let folder = TempDir::new().unwrap();
        let mut player = Player::new(folder.path(), size, None);
        let game = folder.path().join("steam/steamapps/common/STAGE TOUR");
        player.shot("01-welcome-files");
        player.click("Continue");
        assert!(
            player.sees("Mods run in a sandbox"),
            "the risk is explained"
        );
        player.shot("02-welcome-risk");
        player.click("Continue");
        player.shot("03-welcome-fair");
        assert!(
            !game.join("version.dll").exists(),
            "nothing is added without a click"
        );
        player.click("Add Patchbay to the game");
        assert!(game.join("version.dll").exists());
        assert!(game.join("patchbay.ini").exists());

        assert!(
            player.sees("The game opens and closes once"),
            "it was not analysed yet"
        );
        assert!(!player.sees("PB6011"), "Play solves it");
        player.shot("04-play-new-game");
        player.press("Play");
        player.wait_for("Analysing the game");
        player.shot("05-analysing");
        player.wait_for("The game is running with your mods");
        assert!(!player.is_disabled("Stop"));
        player.wait_for("Mods report problems");
        player.shot("06-play-running");
        player.go_to("Mods");
        player.wait_for("Practice Loop is running");
        assert!(!player.is_disabled("Stop"));
        player.shot("06b-mods-running");
        player.open("Log");
        player.wait_for("which costs frames");
        player.shot("07-log");
        assert!(player.sees("Crowd Meter 0.4.0 was not loaded."));
        assert!(
            player.sees("at CrowdMeter.OnLoad()"),
            "nobody has to look for the reason"
        );
        assert!(!player.sees("verified the hashes"));
        player.harness.get_by_label("Errors").click();
        player.settle();
        assert!(player.sees("MissingMethodException"));
        assert!(!player.sees("which costs frames"));
        player.press("Copy");
        let commands = &player.harness.output().platform_output.commands;
        let copied = commands.iter().find_map(|command| match command {
            OutputCommand::CopyText(text) => Some(text),
            _ => None,
        });
        for hidden in [
            "[bootstrap] loader started",
            "verified the hashes",
            "which costs frames",
        ] {
            assert!(
                copied.unwrap().contains(hidden),
                "the whole log is copied: {copied:?}"
            );
        }
    }
}

#[test]
fn every_screen_can_be_opened() {
    for size in [LARGE, SMALL] {
        let folder = TempDir::new().unwrap();
        let mut player = Player::ready(folder.path(), size, None);
        assert!(player.sees("Ready"));
        player.shot("10-instances");
        player.go_to("Add mods");
        assert!(player.sees("Session Stats"));
        assert!(player.sees("Only you need it"));
        player.shot("11-browse");
        player.open("Session Stats");
        player.shot("12-page-new");
        player.click("Back");
        player.open("Stream Overlay");
        assert!(player.sees(patchbay_core::sandbox::FOR_PLAYERS));
        assert!(player.sees("It connects to irc-ws.chat.twitch.tv and api.twitch.tv."));
        player.shot("13-page-internet");
        player.go_to("Mods");
        assert!(player.sees("Only you need it") && player.sees("Everyone in the party needs it"));
        assert!(!player.sees("No registry is set up"));
        player.shot("14-mods");
        player.open("Neon Frets");
        assert!(
            player.sees("If the picture stutters"),
            "the readme is shown"
        );
        assert!(
            player.sees("[image: Notes glowing in the dark]"),
            "without its picture"
        );
        player.shot("15-page-readme");
        player.go_to("Settings");
        player.shot("17-settings");
        player.go_to("About");
        assert!(player.sees("An unofficial project by fans"));
        assert!(!player.sees("Licences of the parts"), "the demo has none");
        let home = Home::new(folder.path().join("home")).unwrap();
        let components = Components::new(home.components(env!("CARGO_PKG_VERSION")));
        write_atomic(&components.licences(), b"MIT").unwrap();
        player.settle();
        player.bring(|player| player.harness.get_by_label("Licences of the parts"));
        player.open("Licences of the parts");
        player.shot("18-about");
        player.go_to("Log");
        player.shot("19-log-empty");
    }
}

#[test]
fn an_update_lists_everything_and_waits_for_the_answer() {
    for size in [LARGE, SMALL] {
        let folder = TempDir::new().unwrap();
        let mut player = Player::ready(folder.path(), size, None);
        player.go_to("Add mods");
        let search = player.harness.get_by_role(Role::TextInput);
        search.focus();
        search.type_text("neon ann");
        player.settle();
        assert!(!player.sees("Double Notes"));
        player.shot("20-search");
        player.open("Neon Frets");
        player.click("Update to 1.2.0");
        assert!(player.sees("update 1.1.0 \u{2192} 1.2.0"));
        player.shot("21-confirm-update");
        player.click("Cancel");
        assert!(player.has("main", "ann_k.neon_frets 1.1.0"));

        player.click("Update to 1.2.0");
        let update = player.harness.get_by_label_contains("Update (");
        update.click();
        player.harness.step();
        player.settle();
        assert!(player.has("main", "ann_k.neon_frets 1.2.0"));
        assert!(!player.sees("Update to 1.2.0"));

        player.click("Back");
        let search = player.harness.get_by_role(Role::TextInput);
        search.focus();
        player
            .harness
            .key_press_modifiers(eframe::egui::Modifiers::COMMAND, Key::A);
        player
            .harness
            .get_by_role(Role::TextInput)
            .type_text("stream");
        player.settle();
        player.open("Stream Overlay");
        player.click("Install");
        let internet = "It connects to irc-ws.chat.twitch.tv and api.twitch.tv.";
        assert!(player.sees(internet));
        assert!(
            player.sees("Mods run in a sandbox"),
            "what a mod can do is said before every installation"
        );
        player.shot("22-confirm-install");
        player.harness.get_by_label_contains("Install (").click();
        player.harness.step();
        player.settle();
        player.go_to("Mods");
        assert!(player.sees(internet));
        player.shot("22b-mods-internet");
    }
}

#[test]
fn new_versions_come_by_themselves() {
    let folder = TempDir::new().unwrap();
    drop(Player::ready(folder.path(), SMALL, None));
    // One in an instance that is not even chosen, and one that wants more than before.
    install_old(folder.path(), "friday-band", "ravi.double_notes", "1.0.0");
    install_old(folder.path(), "main", "otto.stream_overlay", "1.0.0");
    let of = |name: &str| {
        let mut stored = stored(folder.path());
        stored.retain(|entry| entry.starts_with(name));
        stored
    };
    assert_eq!(
        of("Double Notes"),
        ["Double Notes 1.0.0", "Double Notes 1.1.0"]
    );

    let mut player = Player::new(folder.path(), SMALL, None);
    assert!(player.has("friday-band", "ravi.double_notes 1.1.0"));
    assert!(player.sees("Updated to the newest version: Double Notes."));
    assert_eq!(
        of("Double Notes"),
        ["Double Notes 1.1.0"],
        "it is there once"
    );
    let chosen = "ann_k.neon_frets 1.1.0";
    assert!(player.has("main", chosen), "the player wants this version");

    assert!(player.has("main", "otto.stream_overlay 1.0.0"));
    assert!(player.sees("There is a newer version of Stream Overlay, which uses more"));
    player.shot("26-updated");
    player.go_to("Mods");
    player.click("Update to 1.4.0");
    assert!(player.sees("New in this version: "), "now it is a question");
    let update = player.harness.get_by_label_contains("Update (");
    update.click();
    player.settle();
    assert!(player.has("main", "otto.stream_overlay 1.4.0"));
    assert_eq!(of("Stream Overlay"), ["Stream Overlay 1.4.0"]);
}

#[test]
fn a_running_game_keeps_its_mods_until_it_is_closed() {
    let folder = TempDir::new().unwrap();
    drop(Player::ready(folder.path(), SMALL, None));
    install_old(folder.path(), "main", "ravi.double_notes", "1.0.0");
    let game = folder.path().join("steam/steamapps/common/STAGE TOUR");
    let old = b"an older patchbay_loader_start";
    std::fs::write(game.join("version.dll"), old).unwrap();

    let script = Scripted::new();
    script.set(running(), true);
    let mut player = script.open(folder.path());
    player.wait_for("The game is running with your mods");
    player.settle();
    assert!(player.has("main", "ravi.double_notes 1.0.0"));
    assert_eq!(std::fs::read(game.join("version.dll")).unwrap(), old);
    assert!(!player.sees("PB6009"), "it solves itself");

    script.set(Seen::new(Phase::Closed, None), false);
    player.wait_for("Updated to the newest version: Double Notes.");
    player.settle();
    assert!(player.has("main", "ravi.double_notes 1.1.0"));
    assert_ne!(std::fs::read(game.join("version.dll")).unwrap(), old);
}

/// After an update of Patchbay. Nobody has to click on anything.
#[test]
fn the_files_in_the_game_folder_are_renewed_without_a_question() {
    let folder = TempDir::new().unwrap();
    drop(Player::ready(folder.path(), SMALL, None));
    let game = folder.path().join("steam/steamapps/common/STAGE TOUR");
    let ours = std::fs::read(game.join("version.dll")).unwrap();
    std::fs::write(game.join("version.dll"), "older patchbay_loader_start").unwrap();
    let home = folder.path().join("home");
    let old = home.join("components/0.0.9/loader.dll");
    write_atomic(&old, b"old").unwrap();
    let mut settings = Settings::load(&Home::new(&home).unwrap()).unwrap();
    let launcher = settings.other["launcher"].as_table_mut().unwrap();
    launcher.insert("tidied".to_owned(), "0.0.9 of this build".into());
    settings.save(&Home::new(&home).unwrap()).unwrap();

    let script = Scripted::new();
    let mut player = script.open(folder.path());
    assert_eq!(std::fs::read(game.join("version.dll")).unwrap(), ours);
    assert!(player.sees("The files of Patchbay in the game folder are up to date again."));
    assert!(!player.is_disabled("Play") && !player.sees("PB6009"));
    assert!(!old.parent().unwrap().exists(), "that is 100 MB less");
    assert_eq!(*script.1.lock().unwrap(), Some(true));

    // Whoever took them out does not get them back.
    player.go_to("Settings");
    player.click("Remove Patchbay from the game");
    player.click("Remove");
    assert_eq!(*script.1.lock().unwrap(), Some(false));
    let player = script.open(folder.path());
    assert!(!game.join("version.dll").exists());
    assert_eq!(*script.1.lock().unwrap(), Some(false));
    assert!(player.sees("PB6009"));
}

#[test]
fn a_mod_of_another_instance_is_added_with_one_click() {
    let folder = TempDir::new().unwrap();
    let mut player = Player::ready(folder.path(), LARGE, None);
    let before = stored(folder.path());
    player.open("practice");
    player.go_to("Add mods");
    assert!(player.sees("Install Stream Overlay"), "nobody has it");
    player.click("On this PC");
    assert!(!player.sees("Stream Overlay"));
    player.shot("27-on-this-pc");
    player.click("Add to instance Big Note Text");
    assert!(!player.sees("Cancel"), "there is nothing to ask about");
    assert!(player.has("practice", "kit.big_note_text 1.0.0"));
    assert_eq!(stored(folder.path()), before, "it is shared");

    // The same from its page.
    player.open("Double Notes");
    player.shot("28-page-add");
    player.click("Add to instance");
    assert!(player.has("practice", "ravi.double_notes 1.1.0"));
    assert!(player.sees("Installed: 1.1.0"));
    // Of a mod that was only removed there are still the files.
    player.click("Remove");
    player.click("Remove");
    player.click("Add to instance");
    assert!(player.has("practice", "ravi.double_notes 1.1.0"));
}

/// Sites on the internet are shown before every installation.
#[test]
fn a_mod_with_internet_is_never_added_without_a_question() {
    let folder = TempDir::new().unwrap();
    let mut player = Player::ready(folder.path(), LARGE, None);
    for instance in ["main", "practice"] {
        player.go_to("Instances");
        player.open(instance);
        player.go_to("Add mods");
        player.open("Stream Overlay");
        let is_stored = instance == "practice";
        player.click(if is_stored {
            "Add to instance"
        } else {
            "Install"
        });
        assert!(player.sees("It connects to irc-ws.chat.twitch.tv and api.twitch.tv."));
        let installed = "otto.stream_overlay 1.4.0";
        assert!(!player.has(instance, installed));
        if is_stored {
            break;
        }
        player.harness.get_by_label_contains("Install (").click();
        player.settle();
        assert!(player.has(instance, installed));
    }
}

#[test]
fn a_cancelled_download_changes_nothing() {
    let folder = TempDir::new().unwrap();
    let link = Some("patchbay://install?id=the_long_tail.everything_everywhere");
    let mut player = Player::ready(folder.path(), LARGE, link);
    player.wait_for("A link asks for this");
    let before = player.installed("main");
    let install = player.harness.get_by_label_contains("Install (");
    install.click();
    player.harness.step();
    player.wait_for("Downloading");
    player.shot("23-download");
    player.press("Cancel");
    player.settle();
    assert_eq!(player.installed("main"), before);
    assert!(!player.sees("went wrong"), "who cancels needs no message");
}

#[test]
fn a_link_only_asks() {
    let folder = TempDir::new().unwrap();
    let link = Some("patchbay://install?id=lou.quiet_menu&version=1.0.2");
    let mut player = Player::ready(folder.path(), SMALL, link);
    player.wait_for("A link asks for this");
    assert!(player.sees("Continue only if you wanted it"));
    assert!(!player.has("main", "lou.quiet_menu 1.0.2"));
    player.shot("24-link");
    player.harness.key_press(Key::Escape);
    player.settle();
    assert!(!player.sees("A link asks for this"));
    assert!(!player.has("main", "lou.quiet_menu 1.0.2"));
}

#[test]
fn a_bad_link_is_explained() {
    let folder = TempDir::new().unwrap();
    let mut player = Player::ready(folder.path(), SMALL, Some("patchbay://format?disk=c"));
    // It waits behind the first start.
    player.wait_for("This link does not work");
    player.shot("25-bad-link");
}

#[test]
fn instances_are_made_copied_and_deleted_after_a_question() {
    for size in [LARGE, SMALL] {
        let folder = TempDir::new().unwrap();
        let mut player = Player::ready(folder.path(), size, None);
        player.click("New instance");
        player
            .harness
            .get_by_role(Role::TextInput)
            .type_text("Late Night");
        player.settle();
        assert!(player.sees("Will be called"));
        player.shot("30-new-instance");
        player.harness.key_press(Key::Enter);
        player.settle();
        assert!(player.installed("late-night").is_empty());
        player.go_to("Mods");
        assert!(player.sees("Nothing is plugged in"));
        player.shot("39-mods-empty");
        player.go_to("Instances");

        player.open("friday-band");
        player.click("Duplicate");
        player.click("Duplicate");
        assert_eq!(
            player.installed("friday-band-2"),
            player.installed("friday-band")
        );
        player.shot("16-instances");

        player.click("Delete");
        player.shot("31-delete-instance");
        player.click("Keep it");
        assert!(!player.installed("friday-band").is_empty());
        player.click("Delete");
        player.click("Delete for good");
        assert!(!folder.path().join("home/instances/friday-band").exists());

        player.open("main");
        player.click("Share as text or file");
        player.shot("32-share");
        player.click("Close");
        player.click("Import");
        player.shot("33-import");
        assert!(player.sees("Paste the text a friend sent you"));
    }
}

#[test]
fn an_imported_instance_comes_with_the_answer() {
    let folder = TempDir::new().unwrap();
    let mut player = Player::ready(folder.path(), SMALL, None);
    let import = |player: &mut Player, text: &str| {
        player.go_to("Instances");
        player.click("Import");
        player.paste(text);
        player.click("Continue");
    };
    let text = "format = 1\nname = \"co-op\"\n[mods.\"ravi.strict_timing\"]\nversion = \"*\"\nenabled = true";
    import(&mut player, text);
    assert!(player.sees("Import as the new instance \u{201c}co-op\u{201d}"));
    assert!(!folder.path().join("home/instances/co-op").exists());
    player.click("Install");
    assert_eq!(player.installed("co-op"), ["ravi.strict_timing 1.0.0"]);
    // Nothing is in it, but the player wants it.
    import(&mut player, "format = 1\nname = \"co-op\"");
    player.click("Create");
    assert!(player.installed("co-op-2").is_empty());
}

#[test]
fn a_switch_works_at_once_unless_others_are_affected() {
    let folder = TempDir::new().unwrap();
    let mut player = Player::ready(folder.path(), SMALL, None);
    player.go_to("Mods");
    player.bring(|player| player.harness.get_by_label("Photo Mode is on"));
    player.harness.get_by_label("Photo Mode is on").click();
    player.settle();
    assert!(!player.sees("Cancel"), "there is nothing to ask about");
    let home = Home::new(folder.path().join("home")).unwrap();
    let id: ModId = "juno.photo_mode".parse().unwrap();
    let instance = Instances::new(&home).open("main").unwrap();
    assert!(instance.find(&id).unwrap().enabled);
    // It takes the mod with it that only it needs.
    player.bring(|player| player.harness.get_by_label("Neon Frets is on"));
    player.harness.get_by_label("Neon Frets is on").click();
    player.settle();
    assert!(player.sees("Note Skins"));
    assert!(player.sees("switch off"));
    player.shot("36-switch-off");
}

#[test]
fn patchbay_can_be_removed_from_the_game() {
    let folder = TempDir::new().unwrap();
    let mut player = Player::ready(folder.path(), SMALL, None);
    let game = folder.path().join("steam/steamapps/common/STAGE TOUR");
    player.go_to("Settings");
    player.click("Remove Patchbay from the game");
    player.shot("37-remove");
    assert!(game.join("version.dll").exists());
    player.click("Remove");
    assert!(!game.join("version.dll").exists());
    assert!(!game.join("patchbay.ini").exists());
    player.go_to("Instances");
    assert!(player.sees("PB6009"));
    assert!(player.is_disabled("Play"));
}

#[test]
fn the_keyboard_is_enough() {
    let folder = TempDir::new().unwrap();
    let mut player = Player::ready(folder.path(), SMALL, None);
    player
        .harness
        .key_press_modifiers(eframe::egui::Modifiers::COMMAND, Key::F);
    player.settle();
    let is_focused = |player: &Player| {
        player
            .harness
            .get_by_role(Role::TextInput)
            .accesskit_node()
            .is_focused()
    };
    assert!(is_focused(&player), "Ctrl+F goes to the search");
    player
        .harness
        .get_by_role(Role::TextInput)
        .type_text("latency");
    player.settle();
    // Tab to the card that is left, then Enter.
    for _ in 0..30 {
        if player
            .button("Latency Helper")
            .accesskit_node()
            .is_focused()
        {
            break;
        }
        player.harness.key_press(Key::Tab);
        player.harness.step();
    }
    player.shot("38-keyboard");
    player.harness.key_press(Key::Enter);
    player.settle();
    assert!(player.sees("Measures the delay of your guitar") && player.sees("What it can do"));
}

#[test]
fn trouble_is_explained_where_it_matters() {
    let folder = TempDir::new().unwrap();
    let mut player = Player::ready(folder.path(), SMALL, None);
    player.go_to("Add mods");
    let search = player.harness.get_by_role(Role::TextInput);
    search.focus();
    search.type_text("no such thing");
    player.settle();
    player.shot("40-nothing-found");

    // Offline, the remembered list is shown, and playing works.
    std::fs::remove_file(folder.path().join("registry/root.json")).unwrap();
    let mut player = Player::new(folder.path(), SMALL, None);
    assert!(!player.is_disabled("Play"));
    player.go_to("Add mods");
    assert!(player.sees("Neon Frets"));
    assert!(player.sees("PB5101"), "the reason is named");
    player.shot("41-offline");

    let game = folder.path().join("steam/steamapps/common/STAGE TOUR");
    std::fs::remove_file(game.join("StageTour.exe")).unwrap();
    let mut player = Player::new(folder.path(), SMALL, None);
    assert!(player.is_disabled("Play"));
    assert!(player.sees("PB600"));
    player.shot("42-no-game");
}

#[test]
fn without_a_registry_mods_come_from_files() {
    let folder = TempDir::new().unwrap();
    drop(Player::ready(folder.path(), SMALL, None));
    let home = Home::new(folder.path().join("home")).unwrap();
    let mut settings = Settings::load(&home).unwrap();
    settings.registry = None;
    settings.registry_keys.clear();
    settings.save(&home).unwrap();
    let mut player = Player::new(folder.path(), SMALL, None);
    assert!(
        !player.sees("PB5101"),
        "there is nothing that could be refreshed"
    );
    let entries = player.harness.query_all_by_label_contains("Add mods");
    assert_eq!(entries.count(), 0, "that is on the page with the mods");
    player.go_to("Mods");
    assert!(player.sees("Patchbay cannot tell you if a mod was withdrawn"));
    player.shot("43-no-registry-mods");
    player.go_to("Add mods");
    player.shot("43-no-registry");
    assert!(player.sees("There is no list of mods"));
}

#[test]
fn an_unfit_mod_cannot_be_installed_by_accident() {
    let folder = TempDir::new().unwrap();
    let mut player = Player::ready(folder.path(), LARGE, None);
    player.go_to("Add mods");
    player.harness.get_by_role(Role::TextInput).focus();
    player.harness.get_by_role(Role::TextInput).type_text("fog");
    player.settle();
    player.open("Stage Fog");
    player.shot("44-unfit");
    player.click("Install");
    player.shot("45-unfit-install");
    assert!(!player.has("main", "nova.stage_fog 0.9.0"));
    assert!(
        player
            .harness
            .query_by_label_contains("Install (")
            .is_none()
    );
}

#[test]
fn a_mod_that_does_not_fit_is_named_at_once_and_stops_the_start() {
    let folder = TempDir::new().unwrap();
    let mut player = Player::ready(folder.path(), SMALL, None);
    player.go_to("Add mods");
    player.harness.get_by_role(Role::TextInput).focus();
    player
        .harness
        .get_by_role(Role::TextInput)
        .type_text("stats");
    player.settle();
    player.open("Session Stats");
    player.click("Install");
    let install = player.harness.get_by_label_contains("Install (");
    install.click();
    player.settle();
    assert!(player.has("main", "jo_m.session_stats 0.2.0"));
    assert!(player.sees("Session Stats 0.2.0 does not fit this version of the game"));
    player.shot("46-unfit-found");
    player.click("Close");

    player.go_to("Instances");
    assert!(player.is_disabled("Play"));
    assert!(player.sees("switch it off until there is an update"));
    player.shot("47-unfit-play");
    player.click("Open the mods");
    assert!(player.sees("switch it off until there is an update"));
    player.shot("47b-unfit-mods");
    player.bring(|player| player.harness.get_by_label("Session Stats is on"));
    player.harness.get_by_label("Session Stats is on").click();
    player.settle();
    assert!(!player.is_disabled("Play"));
}

/// The player closed the window in which Steam asked something.
#[test]
fn waiting_for_steam_can_be_given_up() {
    let folder = TempDir::new().unwrap();
    let (script, mut player) = Scripted::start(folder.path());
    assert!(player.is_disabled("Play without mods"));
    assert!(player.sees("look for a message in the window of Steam"));
    player.shot("50-waiting");
    player.click("Stop");
    assert!(!player.is_disabled("Play") && !player.is_disabled("Play without mods"));
    assert!(!player.sees("Waiting for Steam"));

    script.start_again(&mut player);
    script.set(Seen::new(Phase::Waiting, None), true);
    player.wait_for("The game is starting");
    assert!(!player.sees("message in the window of Steam"));
}

fn running() -> Seen {
    let status = r#"{ "process": 1, "state": "running", "mods": [], "errors": [] }"#;
    Seen::new(Phase::Running, serde_json::from_str(status).ok())
}

#[test]
fn a_running_instance_can_be_stopped_but_not_deleted() {
    let folder = TempDir::new().unwrap();
    let (script, mut player) = Scripted::start(folder.path());
    script.set(running(), true);
    player.wait_for("The game is running with your mods");
    for button in ["Delete", "Rename"] {
        assert!(player.is_disabled(button), "{button}");
    }
    assert!(!player.is_disabled("Duplicate"));
    player.shot("56-running");
    // Every other one can go.
    player.open("practice");
    assert!(!player.is_disabled("Delete") && player.is_disabled("Play"));
    player.open("main");

    player.press("Stop");
    player.wait_for("The game is closing");
    assert!(player.is_disabled("Stopping"));
    player.shot("56b-stopping");
    player.settle();
    assert!(!player.is_disabled("Play") && !player.is_disabled("Delete"));
    assert!(
        !player.sees("ended unexpectedly") && !player.sees("without your mods"),
        "that was the player"
    );

    // Before any mod is loaded, too.
    script.start_again(&mut player);
    script.set(Seen::new(Phase::Waiting, None), true);
    player.wait_for("The game is starting");
    player.click("Stop");
    assert!(!player.sees("ended") && !player.sees("without your mods"));
    assert!(!player.is_disabled("Play"));
}

/// Patchbay was closed while the game went on.
#[test]
fn a_running_game_is_found_again() {
    let folder = TempDir::new().unwrap();
    let (script, player) = Scripted::start(folder.path());
    drop(player);
    script.set(running(), true);
    let mut backend = demo::open(folder.path()).unwrap();
    backend.platform = Box::new(ScriptedPlatform(backend.platform, script.clone()));
    let mut player = Player::with(backend, folder.path(), SMALL, None);
    player.wait_for("The game is running with your mods");
    assert!(player.is_disabled("Delete"));
    player.click("Stop");
    assert!(!player.is_disabled("Play") && !player.is_disabled("Delete"));
}

#[test]
fn a_game_that_never_loaded_a_mod_is_not_blamed_on_the_mods() {
    let folder = TempDir::new().unwrap();
    let (script, mut player) = Scripted::start(folder.path());
    let half = "switch off half of your mods";
    let failed = |phase| Seen {
        reason: Some("cannot load C:\\x.dll (Windows error 126)".into()),
        ..Seen::new(phase, None)
    };
    script.set(failed(Phase::Failed), true);
    player.wait_for("The game runs without your mods");
    assert!(player.sees("Cannot load C:\\x.dll (Windows error 126)."));
    assert!(!player.sees("Waiting for Steam"));
    player.shot("51-without-mods");
    script.set(failed(Phase::Closed), false);
    player.wait_for("The game ran without your mods");
    assert!(
        player.sees("Cannot load C:\\x.dll"),
        "the reason is still there afterwards"
    );
    assert!(!player.sees(half));
    assert!(!player.is_disabled("Play"));

    script.start_again(&mut player);
    let status = r#"{ "process": 1, "state": "failed", "mods": [], "errors": [] }"#;
    let refused = |phase| Seen {
        reason: Some("No mod was loaded. The game is another one.".into()),
        ..Seen::new(phase, serde_json::from_str(status).ok())
    };
    script.set(refused(Phase::Failed), true);
    player.wait_for("The game runs without your mods");
    script.set(refused(Phase::Closed), false);
    player.wait_for("The game ran without your mods");
    assert!(player.sees("The game is another one.") && player.sees("a newer Patchbay"));
    assert!(!player.sees("virus scanner") && !player.sees("Mods report problems"));

    script.start_again(&mut player);
    script.set(Seen::new(Phase::Crashed, None), false);
    player.wait_for("The game ended before your mods were loaded");
    assert!(player.sees("That is normal if you started it in Steam yourself"));
    assert!(!player.sees(half));

    script.start_again(&mut player);
    let status = r#"{ "process": 1, "state": "running", "mods": [], "errors": [] }"#;
    script.set(
        Seen::new(Phase::Crashed, serde_json::from_str(status).ok()),
        false,
    );
    player.wait_for("The game ended unexpectedly");
    assert!(player.sees(half));
}

/// The game says nothing about it, or it is closed already when the player comes back.
#[test]
fn the_reason_for_a_start_without_mods_stays_until_the_next_start() {
    let folder = TempDir::new().unwrap();
    drop(Player::ready(folder.path(), SMALL, None));
    let home = Home::new(folder.path().join("home")).unwrap();
    let session = r#"{ "process": 1, "state": "failed", "mods": [], "errors": [ { "source": "runtime",
        "text": "No mod was loaded. The score upload cannot be blocked in this version of the game.",
        "time": "2026-01-31T12:00:00Z" } ] }"#;
    write_atomic(&home.launch_file("main"), b"").unwrap();
    write_atomic(&home.session("main"), session.as_bytes()).unwrap();

    let mut player = Player::new(folder.path(), SMALL, None);
    let reason = "The score upload cannot be blocked in this version of the game.";
    assert!(player.sees("The game ran without your mods") && player.sees(reason));
    assert!(!player.is_disabled("Play"));
    player.shot("54-last-start");
    // It belongs to this instance only.
    player.open("friday-band");
    assert!(!player.sees(reason));
    player.open("main");
    assert!(player.sees(reason));

    player.click("Play");
    assert!(!player.sees(reason));
    drop(player);
    assert!(!Player::new(folder.path(), SMALL, None).sees(reason));
}

#[test]
fn a_mod_from_a_file_is_looked_into_before_it_is_added() {
    let folder = TempDir::new().unwrap();
    let mut player = Player::ready(folder.path(), SMALL, None);
    player.click("New instance");
    player.click("Create");
    player.drop_mod("lou.quiet_menu/1.0.2");
    assert!(
        player.sees("Quiet Menu 1.0.2 is not allowed: it goes to the internet without Patchbay")
    );
    player.shot("57-file-refused");
    player.click("Close");
    drop(player);

    let backend = demo::open(folder.path()).unwrap();
    let game = backend.find_game(None, Task::quiet()).unwrap();
    std::fs::remove_file(backend.home.bindings(&game.build)).unwrap();
    let mut settings = Settings::load(&backend.home).unwrap();
    settings.registry = None;
    settings.registry_keys.clear();
    settings.save(&backend.home).unwrap();
    let mut player = Player::with(backend, folder.path(), SMALL, None);
    player.drop_mod("lou.quiet_menu/1.0.2");
    assert!(!player.sees("is not allowed"));
    assert!(player.sees("Patchbay could not look into Quiet Menu yet"));
    player.shot("58-file-unknown");
    player.click("Cancel");

    player.drop_mod("rumi.golden_notes/1.1.0");
    assert!(player.sees("Golden Notes needs the mod patchlab.noteskins, which is not there"));
    assert!(player.sees("Add the file of patchlab.noteskins first"));
    player.shot("59-file-needs");
    player.click("Close");
    player.drop_mod("patchlab.noteskins/1.3.1");
    player.click("Install");
    player.go_to("Mods");
    player.harness.get_by_label("Note Skins is on").click();
    player.settle();
    player.drop_mod("rumi.golden_notes/1.1.0");
    assert!(player.sees("Note Skins is disabled, but Golden Notes needs it"));
    player.click("Close");
}

/// The demo with a rule that `My First Mod` breaks until its author has built it again.
struct Stricter(Box<dyn Prepare>);

impl Stricter {
    fn refuse(folder: &Path) -> Option<Diagnostic> {
        let manifest = std::fs::read_to_string(folder.join("patchbay.toml")).unwrap();
        let is_old = manifest.contains("My First Mod") && !manifest.contains("allowed");
        is_old.then(|| Diagnostic::new(&codes::OUTSIDE_FILES, "My First Mod is not allowed"))
    }
}

impl Prepare for Stricter {
    fn prepare(&self, target: &Target, game: &Path, task: Task) -> Result<(), Diagnostic> {
        self.0.prepare(target, game, task)
    }

    fn renew(&self, target: &Target, task: Task) -> Result<bool, Diagnostic> {
        self.0.renew(target, task)
    }

    fn check(&self, _: &Target, plan: &Plan) -> Vec<Diagnostic> {
        let Mode::Play(play) = &plan.mode else {
            return Vec::new();
        };
        play.mods
            .iter()
            .filter_map(|entry| Self::refuse(&entry.folder))
            .collect()
    }

    fn look_into(&self, _: &Target, subject: &Path, _: &[PathBuf]) -> Option<Vec<Diagnostic>> {
        Some(Self::refuse(subject).into_iter().collect())
    }
}

#[test]
fn the_newer_file_of_a_refused_mod_is_used_by_itself() {
    let folder = TempDir::new().unwrap();
    drop(Player::ready(folder.path(), SMALL, None));
    let open = || {
        let mut backend = demo::open(folder.path()).unwrap();
        backend.prepare = Box::new(Stricter(backend.prepare));
        Player::with(backend, folder.path(), SMALL, None)
    };
    let file = folder.path().join("mods/me.my_first_mod/patchbay.toml");
    let old = std::fs::read_to_string(&file).unwrap();
    let build = |description: &str, more: &str| {
        let new = old.replace("Says hello when the menu opens.", description);
        std::fs::write(&file, new + more).unwrap();
    };

    let player = open();
    assert!(player.sees("My First Mod is not allowed") && player.is_disabled("Play"));
    assert!(player.sees("Open the mods"), "there is no other file");
    drop(player);
    build("Still not what it should be.", "");
    let player = open();
    assert!(player.sees("My First Mod is not allowed") && player.is_disabled("Play"));
    assert!(!player.sees("in use now"));
    drop(player);

    // It needs an answer if the mod wants more than before.
    build("Is allowed.", "[internet]\nhosts = [\"example.com\"]\n");
    let mut player = open();
    assert!(player.sees("My First Mod is not allowed") && player.is_disabled("Play"));
    player.shot("60-newer-file");
    player.click("Use the newer file");
    assert!(player.sees("New in this version: example.com"));
    player.shot("61-newer-file-asks");
    player.click("Cancel");
    drop(player);

    build("Is allowed.", "");
    let mut player = open();
    assert!(player.sees("The old file of My First Mod was not allowed. The newer one is in use"));
    assert!(!player.sees("My First Mod is not allowed") && !player.is_disabled("Play"));
    player.shot("62-newer-file-used");
    drop(player);
    assert!(!open().sees("The old file of"), "this happens once");
}

#[test]
fn a_refused_start_names_only_what_stopped_it() {
    let folder = TempDir::new().unwrap();
    let mut player = Player::ready(folder.path(), SMALL, None);
    player.go_to("Add mods");
    player.open("Session Stats");
    player.click("Install");
    player.harness.get_by_label_contains("Install (").click();
    player.settle();
    drop(player);
    // Not analysed yet, so that only the click on Play finds out. And there is no registry, so
    // nobody can say whether a mod was withdrawn.
    let backend = demo::open(folder.path()).unwrap();
    let game = backend.find_game(None, Task::quiet()).unwrap();
    std::fs::remove_file(backend.home.bindings(&game.build)).unwrap();
    let mut settings = Settings::load(&backend.home).unwrap();
    settings.registry = None;
    settings.registry_keys.clear();
    settings.save(&backend.home).unwrap();
    let mut player = Player::with(backend, folder.path(), SMALL, None);
    player.click("Play");
    assert!(player.sees("The game was not started"));
    assert!(player.sees("Session Stats 0.2.0 does not fit this version of the game"));
    assert!(
        !player.sees("PB5101"),
        "refreshing the list of mods would not help"
    );
    player.shot("52-refused");
}

#[test]
fn what_another_mod_loader_left_of_patchbay_can_be_removed() {
    let folder = TempDir::new().unwrap();
    drop(Player::ready(folder.path(), SMALL, None));
    let game = folder.path().join("steam/steamapps/common/STAGE TOUR");
    std::fs::write(game.join("version.dll"), "of another mod loader").unwrap();
    let mut player = Player::new(folder.path(), SMALL, None);
    player.go_to("Settings");
    assert!(player.sees("Only patchbay.ini is left"));
    player.shot("53-leftover");
    player.click("Remove Patchbay from the game");
    player.click("Remove");
    assert!(!game.join("patchbay.ini").exists());
    assert!(game.join("version.dll").exists(), "it is not ours");
    assert!(player.sees("Patchbay is not in the game folder"));
}

/// They once kept the size of the dialog before for some frames, so that clicks missed the buttons.
#[test]
fn dialogs_stay_open_however_often_they_are_opened() {
    let folder = TempDir::new().unwrap();
    let mut player = Player::ready(folder.path(), SMALL, None);
    for _ in 0..4 {
        player.click("Delete");
        player.click("Keep it");
        player.click("Import");
        player.click("Cancel");
        player.click("Share as text or file");
        player.click("Close");
    }
}

/// Somebody who only wants to join a friend gets the mods for that in the game.
#[test]
fn without_a_mod_the_game_starts_with_patchbay_too() {
    let folder = TempDir::new().unwrap();
    let mut player = Player::ready(folder.path(), SMALL, None);
    player.click("New instance");
    player.click("Create");
    player.wait_for("Ready. No mod is on, but you can get some in a party");
    player.shot("55-no-mod");
    player.click("Play");
    let home = Home::new(folder.path().join("home")).unwrap();
    assert!(home.launch_file("new").exists() && home.plan("new").exists());
    player.wait_for("The game is running");
}

/// The game changes mods through the same files.
#[test]
fn a_mod_switched_off_in_the_game_is_off_here_too() {
    let folder = TempDir::new().unwrap();
    let mut player = Player::ready(folder.path(), SMALL, None);
    player.go_to("Mods");
    let backend = demo::open(folder.path()).unwrap();
    let instance = backend.instance("main", false).unwrap();
    let change = Change::Disable("mika.practice_loop".parse().unwrap());
    let planned = backend
        .plan(&instance, &[change], None, None, Task::quiet())
        .unwrap();
    backend.apply(&planned, None, None, Task::quiet()).unwrap();
    let on = instance
        .installed()
        .iter()
        .filter(|locked| locked.enabled)
        .count();
    assert!(player.sees(&format!(", {on} on")));
    // Only after a while, because looking at everything takes a moment.
    player
        .harness
        .state_mut()
        .as_mut()
        .unwrap()
        .forget_last_look();
    player.harness.event(Event::WindowFocused(true));
    player.settle();
    assert!(player.sees(&format!(", {} on", on - 1)));
}

/// From the sofa: another instance, one mod less, a new one, and into the game.
#[test]
fn a_controller_is_enough() {
    for size in [LARGE, SMALL] {
        let folder = TempDir::new().unwrap();
        let mut player = Player::new(folder.path(), size, None);
        player.app().pads.plug_in(Kind::Controller);
        player.settle();
        player.shot("70-pad-welcome");
        // The first press only shows where one is.
        player.pad(&[Button::South]);
        assert_eq!(player.focused(), "Continue");
        player.pad(&[Button::South, Button::East, Button::South, Button::South]);
        assert_eq!(player.focused(), "Add Patchbay to the game");
        player.pad(&[Button::South]);

        assert_eq!(player.focused(), "main");
        player.shot("71-pad-instances");
        player.pad_to(Button::Right, "practice");
        player.pad(&[Button::South]);
        assert_eq!(
            player.app().chosen_instance().as_deref(),
            Some("practice"),
            "A chooses what is not chosen yet"
        );
        player.pad_to(Button::Left, "main");
        player.pad(&[Button::South]);

        // Into the list, to a switch, and to what is on the right.
        player.pad(&[Button::North]);
        assert!(player.sees("Add a file"));
        player.pad_to(Button::Down, "Photo Mode");
        player.pad(&[Button::West]);
        assert!(player.is_on("juno.photo_mode"));
        assert_eq!(player.focused(), "Photo Mode", "the focus stays");
        player.pad(&[Button::Left]);
        assert_eq!(player.focused(), "Photo Mode is on");
        player.shot("72-pad-mods");
        player.pad(&[Button::South]);
        assert!(!player.is_on("juno.photo_mode"));
        player.pad(&[Button::Right, Button::Right]);
        assert!(!player.focused().starts_with("Photo Mode"));

        // A page and back to the same row.
        player.pad_to(Button::Left, "Photo Mode");
        player.pad(&[Button::South]);
        assert!(player.sees("What it can do"));
        player.shot("73-pad-page");
        player.pad(&[Button::East]);
        assert_eq!(player.focused(), "Photo Mode");

        // Search for a mod with the letters on the screen, and install it.
        player.pad(&[Button::North, Button::North]);
        assert!(player.app().is_keyboard_open());
        let to_letters: [(usize, usize, &str); 5] = [
            (2, 1, "s"),
            (1, 4, "t"),
            (1, 3, "r"),
            (1, 2, "e"),
            (2, 0, "a"),
        ];
        let mut at = (1, 0);
        for (row, column, letter) in to_letters {
            let down = (row + 5 - at.0) % 5;
            let right = (column + 10 - at.1) % 10;
            player.pad(&vec![Button::Down; down]);
            player.pad(&vec![Button::Right; right]);
            player.pad(&[Button::South]);
            at = (row, column);
            assert!(player.search().ends_with(letter), "{letter}");
        }
        player.shot("74-pad-keyboard");
        player.pad(&[Button::West]);
        assert_eq!(player.search(), "stre");
        player.pad(&[Button::Start]);
        assert!(!player.app().is_keyboard_open());
        player.pad_to(Button::Down, "Stream Overlay");
        player.pad(&[Button::Right]);
        assert_eq!(player.focused(), "Install Stream Overlay");
        player.shot("75-pad-browse");
        player.pad(&[Button::South]);
        assert!(player.focused().starts_with("Install ("));
        player.shot("76-pad-confirm");
        player.pad(&[Button::East]);
        assert!(!player.sees("Mods run in a sandbox"), "B says no");
        assert_eq!(player.focused(), "Install Stream Overlay");
        player.pad(&[Button::South, Button::South]);
        let installed = player.installed("main");
        assert!(installed.iter().any(|m| m.contains("stream_overlay")));

        // The tabs of the instance, then those at the top.
        player.pad(&[Button::RightBumper]);
        assert!(player.sees("Everything"));
        player.shot("77-pad-log");
        player.pad(&[Button::East]);
        assert!(player.focused().starts_with("main"));
        player.pad(&[Button::RightBumper]);
        assert!(player.sees("Delete unused mods"));
        player.shot("78-pad-settings");
        player.pad(&[Button::LeftBumper]);
        assert!(player.focused().starts_with("main"), "{}", player.focused());

        player.app().pads.press(Button::Start);
        player.harness.step();
        player.wait_for("The game is running with your mods");
    }
}

/// In a menu, only its entries can be reached.
#[test]
fn a_controller_goes_through_menus_and_lists() {
    let folder = TempDir::new().unwrap();
    let mut player = Player::ready(folder.path(), SMALL, None);
    player.app().pads.plug_in(Kind::Controller);
    player.pad(&[Button::North, Button::Up]);
    player.pad_to(Button::Left, "Add a file");
    player.pad(&[Button::South]);
    player.shot("80-pad-menu");
    assert_eq!(player.focused(), "A .patchbay file \u{2026}");
    player.pad(&[Button::Down]);
    assert!(player.focused().starts_with("The folder of a mod"));
    player.pad(&[Button::Down, Button::East]);
    assert_eq!(player.focused(), "Add a file");
    assert!(!player.sees("A .patchbay file \u{2026}"));

    player.pad(&[Button::North, Button::Up, Button::Up]);
    player.pad_to(Button::Right, "Recently updated");
    player.pad(&[Button::South]);
    assert!(
        player.focused().starts_with("Recently updated"),
        "{}",
        player.focused()
    );
    player.pad_to(Button::Down, "Name");
    player.pad(&[Button::South]);
    assert!(!player.sees("Recently updated"), "chosen and closed");
    player.shot("81-pad-order");

    // To the end of a long list and back up again.
    let mut last = String::new();
    for _ in 0..60 {
        player.pad(&[Button::Down]);
        if player.focused() == last {
            break;
        }
        last = player.focused();
    }
    player.shot("82-pad-end");
    let window = player.harness.ctx.content_rect();
    let row = player.button(&last).rect();
    assert!(window.contains_rect(row), "{last} at {row:?} can be seen");
    player.pad_to(Button::Up, "Instances");
}

/// It has no sticks and no triggers, and its strum bar only knows two directions.
#[test]
fn a_guitar_is_enough_too() {
    let folder = TempDir::new().unwrap();
    let mut player = Player::ready(folder.path(), SMALL, None);
    player.app().pads.plug_in(Kind::Guitar);
    player.pad(&[Button::Down]);
    assert_eq!(player.focused(), "main");
    player.shot("85-guitar");
    player.pad_to(Button::Down, "friday-band");
    player.pad(&[Button::South]);
    assert_eq!(
        player.app().chosen_instance().as_deref(),
        Some("friday-band")
    );
    player.pad(&[Button::North]);
    player.pad_to(Button::Down, "Strict Timing is on");
    player.pad(&[Button::East, Button::LeftBumper, Button::LeftBumper]);
    assert!(player.sees("An unofficial project by fans"));
    player.pad(&[Button::LeftBumper]);
    assert_eq!(player.focused(), "friday-band");
}

/// A fast double click must not start what was chosen before.
#[test]
fn a_double_click_plays_that_instance() {
    let folder = TempDir::new().unwrap();
    let mut player = Player::ready(folder.path(), SMALL, None);
    let home = Home::new(folder.path().join("home")).unwrap();
    let place = player.button("practice").rect().center();
    for _ in 0..2 {
        // In one frame, because a frame is a quarter of a second here.
        let click = |pressed| Event::PointerButton {
            pos: place,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let events = [Event::PointerMoved(place), click(true), click(false)];
        player.harness.input_mut().events.extend(events);
        player.harness.step();
    }
    player.wait_for("The game is running with your mods");
    assert!(home.launch_file("practice").exists());
    assert!(!home.launch_file("main").exists());

    player.open("main");
    assert!(player.sees("The game is running with \u{201c}practice\u{201d}"));
    assert!(player.is_disabled("Play"));
    assert!(
        !player.sees("Mods report problems"),
        "that is about the other one"
    );
    player.shot("86-other-runs");
}

/// It cannot be chosen, but looked at and deleted.
#[test]
fn a_broken_instance_is_explained_and_can_be_deleted() {
    let folder = TempDir::new().unwrap();
    drop(Player::ready(folder.path(), SMALL, None));
    let broken = folder.path().join("home/instances/friday-band");
    std::fs::write(broken.join("instance.toml"), "this is = not [ toml").unwrap();
    let mut player = Player::new(folder.path(), SMALL, None);
    let state = player.button("friday-band").accesskit_node().value();
    assert_eq!(state.as_deref(), Some("Cannot be read"));
    assert!(!player.is_disabled("Play"), "the chosen one is fine");
    player.open("friday-band");
    player.shot("87-broken");
    assert!(player.harness.query_by_label("Play").is_none());
    player.click("Delete");
    player.click("Delete for good");
    assert!(!broken.exists());
    assert!(!player.is_disabled("Play"));
}
