//! A newer Patchbay is there: when the player is asked, and what comes of the answers.

use super::*;
use eframe::egui::{ViewportCommand, ViewportId, pos2};
use patchbay_core::update::Release;
use patchbay_launcher::updates::Updater;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

const OFFER: &str = "Patchbay 9.0.0 is available";
/// Longer than the player has to do nothing before a question appears.
const A_WHILE: Duration = Duration::from_millis(1600);

/// GitHub and the program file, as a test wants them.
struct Fake {
    found: Mutex<Result<Option<Release>, Diagnostic>>,
    result: Mutex<Result<(), Diagnostic>>,
    /// The download goes on until this is false.
    is_slow: AtomicBool,
    /// Whoever asks for Steam waits for this.
    steam: Mutex<()>,
    looks: AtomicU32,
    opened: AtomicU32,
    pages: Mutex<Vec<String>>,
}

impl Updater for Fake {
    fn find(&self, _: Task) -> Result<Option<Release>, Diagnostic> {
        self.looks.fetch_add(1, Ordering::Relaxed);
        self.found.lock().unwrap().clone()
    }

    fn replace(&self, release: &Release, task: Task) -> Result<(), Diagnostic> {
        let what = format!("Downloading Patchbay {}", release.version);
        while self.is_slow.load(Ordering::Relaxed) {
            task.step(&what, release.size / 3, Some(release.size))?;
            std::thread::sleep(Duration::from_millis(5));
        }
        self.result.lock().unwrap().clone()
    }

    fn opened(&self) {
        self.opened.fetch_add(1, Ordering::Relaxed);
    }
}

fn release() -> Release {
    let notes = "\
## New

- Patchbay **updates itself**. It asks you first.
- Mods that are in more than one instance need their space only once.
- The list of mods opens faster, also with many hundred mods in it.

## Better

- A controller that is plugged in later is found at once.
- The log says which mod has changed what.
- Texts are easier to read on small screens.

## Repaired

- The game could start twice if somebody clicked very fast.
- A mod with a very long name was in the way of its switch.
- The page of a mod jumped to its start after an update.

See the [whole list](https://github.com/TwoPlayz/Patchbay-Launcher/releases).
";
    Release {
        version: Version::new(9, 0, 0),
        notes: notes.to_owned(),
        address: "https://github.com/x/releases/download/v9.0.0/Patchbay.exe".to_owned(),
        size: 61_400_000,
        sha256: "a".repeat(64),
    }
}

struct WithUpdates(Box<dyn Platform>, Arc<Fake>);

impl Platform for WithUpdates {
    fn steam(&self) -> Result<Steam, Diagnostic> {
        drop(self.1.steam.lock().unwrap());
        self.0.steam()
    }

    fn start(
        &self,
        prepared: &Prepared,
        steam: &Steam,
        game: &Game,
        home: &Home,
    ) -> Result<Box<dyn Follow>, Diagnostic> {
        self.0.start(prepared, steam, game, home)
    }

    fn start_without_mods(&self, steam: &Steam) -> Result<(), Diagnostic> {
        self.0.start_without_mods(steam)
    }

    fn is_running(&self) -> bool {
        self.0.is_running()
    }

    fn find_running(&self, home: &Home) -> Option<(String, Box<dyn Follow>)> {
        self.0.find_running(home)
    }

    fn stop(&self) -> Result<(), Diagnostic> {
        self.0.stop()
    }

    fn open_registry(&self, location: &str) -> Result<Box<dyn Source>, Diagnostic> {
        self.0.open_registry(location)
    }

    fn opens_windows(&self) -> bool {
        false
    }

    fn open_page(&self, address: &str) -> Result<(), Diagnostic> {
        self.1.pages.lock().unwrap().push(address.to_owned());
        Ok(())
    }

    fn updates(&self) -> Option<Arc<dyn Updater>> {
        Some(self.1.clone())
    }
}

/// A program that has just looked and found nothing newer.
struct Setup {
    player: Player,
    fake: Arc<Fake>,
    /// Goes last, because the program has files in it.
    _folder: TempDir,
}

impl Setup {
    fn new(size: (&'static str, f32, f32)) -> Self {
        let folder = TempDir::new().unwrap();
        drop(Player::ready(folder.path(), size, None));
        Self::with(folder, size, |platform| platform)
    }

    fn with(
        folder: TempDir,
        size: (&'static str, f32, f32),
        wrap: impl FnOnce(Box<dyn Platform>) -> Box<dyn Platform>,
    ) -> Self {
        let fake = Arc::new(Fake {
            found: Mutex::new(Ok(None)),
            result: Mutex::new(Ok(())),
            is_slow: AtomicBool::new(false),
            steam: Mutex::new(()),
            looks: AtomicU32::new(0),
            opened: AtomicU32::new(0),
            pages: Mutex::new(Vec::new()),
        });
        let mut backend = demo::open(folder.path()).unwrap();
        backend.platform = Box::new(WithUpdates(wrap(backend.platform), fake.clone()));
        Self {
            player: Player::with(backend, folder.path(), size, None),
            fake,
            _folder: folder,
        }
    }

    /// A newer version comes out, and it is time to look again.
    fn publish(&mut self) {
        *self.fake.found.lock().unwrap() = Ok(Some(release()));
        self.look();
    }

    fn look(&mut self) {
        let looks = self.fake.looks.load(Ordering::Relaxed);
        self.player
            .harness
            .state_mut()
            .as_mut()
            .unwrap()
            .forget_last_look();
        self.player.harness.step();
        let start = Instant::now();
        while self.fake.looks.load(Ordering::Relaxed) == looks {
            assert!(start.elapsed() < Duration::from_secs(20), "nobody looks");
            self.player.harness.step();
        }
    }

    fn offered(size: (&'static str, f32, f32)) -> Self {
        let mut setup = Self::new(size);
        setup.publish();
        setup.player.wait_for(OFFER);
        setup.player.settle();
        setup
    }

    /// Whether the player is still not asked after a while.
    fn stays_silent(&mut self) -> bool {
        let start = Instant::now();
        while start.elapsed() < A_WHILE {
            self.player.harness.step();
            std::thread::sleep(Duration::from_millis(5));
        }
        !self.player.sees(OFFER)
    }

    /// Whether the program ends itself once it has nothing more to do.
    fn closes(&mut self) -> bool {
        let start = Instant::now();
        while start.elapsed() < A_WHILE {
            self.player.harness.step();
            let output = &self.player.harness.output().viewport_output[&ViewportId::ROOT];
            if output.commands.contains(&ViewportCommand::Close) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }
}

#[test]
fn a_newer_patchbay_is_offered_once_and_stays_on_the_page_about() {
    for size in [LARGE, SMALL] {
        let mut setup = Setup::offered(size);
        let player = &mut setup.player;
        assert!(player.sees("updates itself"), "what is new is shown");
        assert!(player.sees("You have version"));
        player.shot("90-update");
        player.click("Later");
        assert!(!player.sees(OFFER));

        setup.look();
        assert!(setup.stays_silent(), "Later is not in four hours");

        let player = &mut setup.player;
        player.go_to("About");
        assert!(player.sees(OFFER));
        player.shot("91-update-about");
        player.click("See what is new");
        assert!(player.sees("You have version"));
        player.harness.key_press(Key::Escape);
        player.settle();
        assert!(!player.sees("You have version"));
        assert_eq!(setup.fake.opened.load(Ordering::Relaxed), 1);
    }
}

#[test]
fn the_question_waits_until_the_player_is_done() {
    // The pages of the first start.
    let mut setup = Setup::with(TempDir::new().unwrap(), SMALL, |platform| platform);
    setup.publish();
    assert!(setup.stays_silent());
    setup.player.click("Continue");
    setup.player.click("Continue");
    setup.player.click("Add Patchbay to the game");
    setup.player.wait_for(OFFER);

    // Another dialog.
    let mut setup = Setup::new(SMALL);
    setup.player.click("Rename");
    setup.publish();
    assert!(setup.stays_silent());
    setup.player.click("Cancel");
    setup.player.wait_for(OFFER);

    // A field.
    let mut setup = Setup::new(SMALL);
    setup.player.go_to("Add mods");
    setup.player.harness.get_by_role(Role::TextInput).click();
    setup.player.settle();
    setup.publish();
    assert!(setup.stays_silent());
    setup.player.go_to("Settings");
    setup.player.wait_for(OFFER);

    // Something that takes time, even if nobody waits for it.
    let mut setup = Setup::new(SMALL);
    let fake = setup.fake.clone();
    let steam = fake.steam.lock().unwrap();
    setup.player.harness.key_press(Key::F5);
    setup.publish();
    assert!(setup.stays_silent());
    drop(steam);
    setup.player.wait_for(OFFER);
}

#[test]
fn a_moving_mouse_is_not_interrupted() {
    let mut setup = Setup::new(SMALL);
    setup.publish();
    let start = Instant::now();
    while start.elapsed() < A_WHILE {
        let x = 100.0 + start.elapsed().as_millis() as f32 / 10.0;
        setup.player.harness.hover_at(pos2(x, 300.0));
        setup.player.harness.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!setup.player.sees(OFFER));
    setup.player.wait_for(OFFER);

    // A click beside it was meant for something else.
    let beside = pos2(5.0, 595.0);
    for pressed in [true, false] {
        setup.player.harness.event(Event::PointerButton {
            pos: beside,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        setup.player.settle();
    }
    assert!(setup.player.sees(OFFER));
}

#[test]
fn nobody_is_asked_while_the_game_runs() {
    let folder = TempDir::new().unwrap();
    let (script, player) = Scripted::start(folder.path());
    drop(player);
    script.set(running(), true);
    let mut setup = Setup::with(folder, SMALL, |platform| {
        Box::new(ScriptedPlatform(platform, script.clone()))
    });
    setup.player.wait_for("The game is running with your mods");
    setup.publish();
    assert!(setup.stays_silent());
    script.set(Seen::new(Phase::Closed, None), false);
    setup.player.wait_for(OFFER);
    setup.player.settle();
    assert!(!setup.player.is_disabled("Update now"));

    // It can also be started while the question is there.
    script.set(running(), true);
    setup.player.wait_for("Close the game before you update");
    assert!(setup.player.is_disabled("Update now"));
}

#[test]
fn an_update_can_be_cancelled_and_ends_the_program_when_it_is_done() {
    for size in [LARGE, SMALL] {
        let mut setup = Setup::offered(size);
        setup.fake.is_slow.store(true, Ordering::Relaxed);
        setup.player.press("Update now");
        setup.player.wait_for("Downloading Patchbay 9.0.0");
        setup.player.shot("92-update-progress");
        setup.player.click("Cancel");
        assert!(!setup.player.sees("Updating Patchbay"));
        assert!(!setup.player.sees("was not updated"), "that is no failure");
        assert!(!setup.closes());

        setup.fake.is_slow.store(false, Ordering::Relaxed);
        setup.player.go_to("About");
        setup.player.click("See what is new");
        setup.player.press("Update now");
        assert!(setup.closes(), "the new program has taken over");
    }
}

#[test]
fn an_update_that_did_not_work_is_explained() {
    for size in [LARGE, SMALL] {
        let mut setup = Setup::offered(size);
        let message = "Windows does not let Patchbay change files in C:\\Program Files\\Patchbay: \
                       Access is denied. (os error 5)";
        let problem = Diagnostic::new(&codes::UPDATE_FOLDER, message)
            .help("download the new version yourself, or move Patchbay.exe into another folder");
        *setup.fake.result.lock().unwrap() = Err(problem);
        setup.player.click("Update now");
        assert!(setup.player.sees("Patchbay was not updated"));
        assert!(setup.player.sees("PB6103"));
        setup.player.shot("93-update-failed");
        assert!(!setup.closes());
        setup.player.click("Open the download page");
        assert_eq!(
            *setup.fake.pages.lock().unwrap(),
            ["https://github.com/TwoPlayz/Patchbay-Launcher/releases/tag/v9.0.0"]
        );
        assert!(!setup.player.sees("Patchbay was not updated"));
        assert!(setup.stays_silent(), "it is not asked again by itself");
    }
}

#[test]
fn a_controller_answers_the_question() {
    let mut setup = Setup::new(SMALL);
    setup.player.app().pads.plug_in(Kind::Controller);
    setup.player.pad(&[Button::South]);
    setup.publish();
    setup.player.wait_for(OFFER);
    let player = &mut setup.player;
    player.settle();
    // Whoever was about to press A for something else does not start an update with it.
    assert_eq!(player.focused(), "Later");
    player.shot("94-pad-update");
    player.pad(&[Button::RightTrigger]);
    player.shot("95-pad-update-scrolled");
    player.pad(&[Button::East]);
    assert!(!player.sees(OFFER));

    player.go_to("About");
    player.pad_to(Button::Down, "See what is new");
    player.pad(&[Button::South]);
    assert_eq!(player.focused(), "Update now");
    player.pad(&[Button::Left]);
    assert_eq!(player.focused(), "Later");
    player.pad(&[Button::Right]);
    player.app().pads.press(Button::South);
    assert!(setup.closes());
}

#[test]
fn without_a_newer_version_there_is_no_question() {
    let mut setup = Setup::new(SMALL);
    assert!(setup.stays_silent());
    setup.player.go_to("About");
    assert!(setup.player.sees("This is the newest version"));

    // Nobody has asked, so nobody hears that GitHub does not answer.
    let problem = Diagnostic::new(&codes::REGISTRY_UNREACHABLE, "GitHub does not answer");
    *setup.fake.found.lock().unwrap() = Err(problem);
    setup.look();
    assert!(setup.stays_silent());
    assert!(!setup.player.sees("GitHub"));

    // The demo never looks for one.
    let folder = TempDir::new().unwrap();
    let mut player = Player::ready(folder.path(), SMALL, None);
    player.go_to("About");
    assert!(player.sees("Mods for STAGE TOUR") && !player.sees("newest version"));
}
