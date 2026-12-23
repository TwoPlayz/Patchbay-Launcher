//! The state of the program and everything that changes it.
//!
//! Screens only read the state and push an [`Action`]; [`App::act`] carries it out after the frame,
//! in a job if it takes time.

use crate::backend::{
    self, Backend, Details, Examined, GAME_FOLDER, InstalledMod, Library, NewerFiles, Overview,
    RegistryAddress, SECTION, Shop, Updated,
};
use crate::dialogs::{Confirm, Dialog, Name, NameFor};
use crate::focus::{self, Focus};
use crate::images::Images;
use crate::jobs::{Job, Jobs};
use crate::keyboard::Keyboard;
use crate::link::Link;
use crate::markdown::Document;
use crate::pads::Pads;
use crate::platform::Seen;
use crate::screens::{Screen, browse, log};
use crate::theme;
use crate::updates;
use crate::watch::Watch;
use eframe::egui::{self, Context, Key, KeyboardShortcut, Modifiers, Popup};
use patchbay_core::diagnostic::{Diagnostic, codes};
use patchbay_core::home::Settings;
use patchbay_core::install;
use patchbay_core::instance::{Change, Instances, Planned, Shared};
use patchbay_core::launch::{self, LogEntry, Phase};
use patchbay_core::registry::Catalog;
use patchbay_core::update::Release;
use patchbay_core::{ModId, Requirement, Task, Version};
use std::collections::BTreeSet;
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

const WELCOMED: &str = "welcomed";
/// The version of Patchbay and the build of the game that were tidied up after.
const TIDIED: &str = "tidied";
/// After this time it is worth it to look at everything again when the player comes back.
const LOOK_AGAIN: Duration = Duration::from_secs(20);
/// The same for the list of mods, which comes from the internet.
const REFRESH_AGAIN: Duration = Duration::from_secs(60 * 60);
/// More lines than this help nobody and cost memory.
const LOG_LIMIT: usize = 50_000;

pub struct App {
    pub(crate) jobs: Jobs,
    pub(crate) backend: Arc<Backend>,
    pub(crate) settings: Settings,
    /// Then the file must not be overwritten.
    settings_are_damaged: bool,
    watch: Watch,
    pub(crate) actions: Vec<Action>,

    pub(crate) screen: Screen,
    /// The mod whose page covers the screen.
    pub(crate) page: Option<Page>,
    /// The step of the first start.
    pub(crate) welcome: Option<usize>,
    pub(crate) dialog: Option<Dialog>,
    pub(crate) notices: Vec<(Instant, String)>,

    /// Tests press its buttons.
    pub pads: Pads,
    pub(crate) focus: Focus,
    /// The letters on the screen, while somebody types with a controller.
    pub(crate) typing: Option<Keyboard>,
    /// Whether the keys went into a field in the last frame.
    pub(crate) was_typing: bool,
    /// What has the focus: whether the instance is the chosen one, or a mod and whether it is on.
    pub(crate) focused_tile: Option<bool>,
    pub(crate) focused_mod: Option<(ModId, bool)>,

    pub(crate) library: Option<Arc<Library>>,
    /// Counts the times it was asked for, because only the last answer matters.
    library_requests: u64,
    /// Another instance was chosen, and `library` is still about the one before.
    pub(crate) is_switching: bool,
    /// An instance that cannot be read, and so not be chosen, but the player looks at it.
    pub(crate) broken: Option<String>,
    pub(crate) library_problem: Option<Diagnostic>,
    pub(crate) shop: Option<Arc<Shop>>,
    pub(crate) shop_problem: Option<Diagnostic>,
    pub(crate) is_refreshing: bool,
    pub(crate) examined: Option<Examined>,
    pub(crate) is_examining: bool,
    /// Something changed while a look was being taken.
    examine_again: bool,
    /// The player chose other mods since the last look.
    has_new_mods: bool,
    /// Mods may have newer versions, which nobody looked for since.
    may_be_old: bool,
    /// Installs newer versions right now.
    updating: Option<Arc<Job>>,
    /// What the player wants to do as soon as that is done.
    waiting: Vec<Action>,
    /// The mods the player was told about that need an answer before they are updated.
    told: BTreeSet<String>,
    last_look: Instant,
    last_refresh: Instant,
    /// Waits until the list of mods is there.
    link: Option<Link>,

    /// The game started from here, or the last start if that was one without mods.
    pub(crate) session: Option<Seen>,
    /// The instance the session belongs to.
    pub(crate) playing: Option<String>,
    /// The player wanted to play before everything was looked at.
    pub(crate) plays_soon: bool,
    /// The player wanted to play and has to see why that is not possible.
    pub(crate) show_trouble: bool,
    pub(crate) is_running: bool,
    /// The player wants it to end, which can take some seconds.
    pub(crate) is_stopping: bool,
    pub(crate) log: Vec<LogEntry>,

    pub(crate) images: Images,
    pub(crate) browse: browse::State,
    pub(crate) log_view: log::State,
    pub(crate) updates: updates::State,
}

pub struct Page {
    pub id: ModId,
    pub details: Option<Result<Details, Diagnostic>>,
    pub readme: Document,
}

#[derive(Debug)]
pub enum Action {
    Open(Screen),
    OpenMod(ModId),
    ClosePage,
    Ask(Dialog),

    Play,
    PlayWithoutMods,
    Stop,
    Examine,
    InstallPatchbay,
    RemovePatchbay,

    RefreshShop,
    Install(ModId, Option<Version>),
    Update(ModId),
    UpdateAll,
    Remove(ModId),
    Enable(ModId, bool),
    Repair,
    UseNewerFiles,
    AddLocal(PathBuf),
    PickLocal { is_folder: bool },
    Apply(Box<Confirm>),

    ChooseInstance(String),
    Create(String),
    Rename(String, String),
    Duplicate(String, String),
    DeleteInstance(String),
    ShareInstance(String),
    PickImport,
    Import(String),

    OpenFolder(PathBuf),
    SaveText(String),
    CopyText(String),
    CleanCache,
    PickGameFolder,
    ForgetGameFolder,
    FinishWelcome { install: bool },

    UpdatePatchbay(Release),
    OpenPage(String),
}

impl Action {
    /// Whether it changes what is installed, starts the game with it, or ends this program.
    fn needs_mods(&self) -> bool {
        matches!(
            self,
            Self::Play
                | Self::Install(..)
                | Self::Update(_)
                | Self::UpdateAll
                | Self::Remove(_)
                | Self::Enable(..)
                | Self::Repair
                | Self::UseNewerFiles
                | Self::AddLocal(_)
                | Self::Apply(_)
                | Self::Rename(..)
                | Self::Duplicate(..)
                | Self::DeleteInstance(_)
                | Self::Import(_)
                | Self::CleanCache
                | Self::UpdatePatchbay(_)
        )
    }
}

impl App {
    pub fn new(context: &Context, backend: Backend, link: Option<&str>) -> Self {
        theme::apply(context);
        // egui may run a frame twice with the same input to get sizes right. Actions happen inside
        // of a frame, so that one click could then start something twice.
        context.options_mut(|options| options.max_passes = NonZeroUsize::MIN);
        let backend = Arc::new(backend);
        let (settings, damage) = match Settings::load(&backend.home) {
            Ok(settings) => (settings, None),
            Err(problem) => (Settings::default(), Some(problem)),
        };
        let watch = {
            let backend = backend.clone();
            Watch::start(context.clone(), move || backend.platform.is_running())
        };
        let is_real = backend.platform.opens_windows();
        let mut app = Self {
            jobs: Jobs::new(context.clone()),
            watch,
            pads: Pads::new(is_real.then(|| context.clone())),
            focus: Focus::default(),
            typing: None,
            was_typing: false,
            focused_tile: None,
            focused_mod: None,
            library_requests: 0,
            is_switching: false,
            broken: None,
            playing: None,
            plays_soon: false,
            show_trouble: false,
            actions: Vec::new(),
            screen: Screen::Instances,
            page: None,
            welcome: None,
            dialog: None,
            notices: Vec::new(),
            library: None,
            library_problem: None,
            shop: None,
            shop_problem: None,
            is_refreshing: false,
            examined: None,
            is_examining: false,
            examine_again: false,
            has_new_mods: false,
            may_be_old: false,
            updating: None,
            waiting: Vec::new(),
            told: BTreeSet::new(),
            last_look: Instant::now(),
            last_refresh: Instant::now(),
            link: None,
            session: None,
            is_running: false,
            is_stopping: false,
            log: Vec::new(),
            images: Images::default(),
            browse: browse::State::default(),
            log_view: log::State::default(),
            updates: updates::State::new(backend.platform.updates()),
            settings_are_damaged: damage.is_some(),
            settings,
            backend,
        };
        if app.launcher_setting(WELCOMED).is_none() {
            app.welcome = Some(0);
        }
        if let Some(problem) = damage {
            app.show_problems("Your settings could not be read", vec![problem]);
        }
        app.load_library();
        app.load_remembered_shop();
        match link.map(Link::parse) {
            Some(Ok(link)) => app.link = Some(link),
            Some(Err(problem)) => app.show_problems("This link does not work", vec![problem]),
            None => {}
        }
        app
    }

    /// For tests, which do not want to wait until it is worth it to look again.
    pub fn forget_last_look(&mut self) {
        self.last_look -= LOOK_AGAIN;
        self.updates.look_now();
    }

    /// For tests, too: the instance everything is about.
    pub fn chosen_instance(&self) -> Option<String> {
        self.shown_instance().map(|instance| instance.name.clone())
    }

    pub fn is_keyboard_open(&self) -> bool {
        self.typing.is_some()
    }

    /// Whether everything asked for has arrived.
    pub fn is_idle(&self) -> bool {
        self.jobs.is_idle() && self.actions.is_empty()
    }

    // ---- What the screens ask about ----

    pub(crate) fn launcher_setting(&self, key: &str) -> Option<&toml::Value> {
        self.settings.other.get(SECTION)?.get(key)
    }

    pub(crate) fn chosen_game_folder(&self) -> Option<PathBuf> {
        backend::chosen_game_folder(&self.settings)
    }

    pub(crate) fn instance_name(&self) -> Option<String> {
        self.library
            .as_ref()
            .map(|library| library.current.name.clone())
    }

    /// The instance the player looks at. It is not always the one that is loaded already.
    pub(crate) fn shown_instance(&self) -> Option<&Overview> {
        let library = self.library.as_ref()?;
        let chosen = self.settings.instance.as_ref();
        let chosen = chosen.filter(|_| self.is_switching);
        let name = self.broken.as_ref().or(chosen);
        let name = name.unwrap_or(&library.current.name);
        library.instances.iter().find(|other| other.name == *name)
    }

    pub(crate) fn installed(&self, id: &ModId) -> Option<&InstalledMod> {
        self.library
            .as_ref()?
            .mods
            .iter()
            .find(|installed| installed.locked.id == *id)
    }

    /// Whether a version of a mod is on this computer, because of this or another instance.
    pub(crate) fn is_stored(&self, id: &ModId, version: &Version) -> bool {
        let library = self.library.as_ref();
        library.is_some_and(|library| library.stored.contains(&(id.clone(), version.clone())))
    }

    pub(crate) fn build(&self) -> Option<String> {
        self.examined
            .as_ref()?
            .game
            .as_ref()
            .map(|game| game.build.clone())
    }

    fn catalog(&self) -> Option<Catalog> {
        self.shop.as_ref().map(|shop| shop.catalog.clone())
    }

    // ---- Every frame ----

    fn receive(&mut self) {
        while let Some(update) = self.jobs.next_update() {
            update(self);
        }
        while let Some(report) = self.watch.next_report() {
            self.log.extend(report.entries);
            if self.log.len() > LOG_LIMIT {
                self.log.drain(..self.log.len() - LOG_LIMIT);
            }
            let has_begun = report.is_running && !self.is_running;
            let has_ended = !report.is_running && self.is_running;
            self.is_running = report.is_running;
            if has_ended {
                self.after_game();
            }
            // After the player stopped it, a report may still be on its way.
            if self.is_live()
                && let Some(seen) = report.session
            {
                self.session = if self.is_stopping {
                    seen.after_stop()
                } else {
                    Some(seen)
                };
            }
            if has_begun && !self.is_live() {
                self.find_running();
            }
        }
    }

    /// A party may have brought mods, and what had to wait for the end of the game is possible now.
    fn after_game(&mut self) {
        self.may_be_old = self.shop.is_some();
        self.load_library();
    }

    /// Whether a start from here goes on.
    pub(crate) fn is_live(&self) -> bool {
        self.session.as_ref().is_some_and(|seen| !seen.is_over())
    }

    /// The game runs, and nobody here knows why. It may have been started before Patchbay was
    /// closed and opened again.
    fn find_running(&mut self) {
        let backend = self.backend.clone();
        let look = move |_: Task| backend.platform.find_running(&backend.home);
        self.jobs.start(None, look, |app, found| {
            if let Some((instance, game)) = found.filter(|_| app.is_running && !app.is_live()) {
                app.watch.session(Some(game));
                app.session = Some(Seen::new(Phase::Waiting, None));
                app.playing = Some(instance);
            }
        });
    }

    fn shortcuts(&mut self, context: &Context) {
        if self.dialog.is_some() || self.welcome.is_some() || self.jobs.shown().is_some() {
            return;
        }
        let pressed = |modifiers, key| {
            context
                .input_mut(|input| input.consume_shortcut(&KeyboardShortcut::new(modifiers, key)))
        };
        let numbers = [Key::Num1, Key::Num2, Key::Num3];
        for (key, screen) in numbers.into_iter().zip(Screen::TABS) {
            if pressed(Modifiers::COMMAND, key) {
                self.actions.push(Action::Open(screen));
            }
        }
        if pressed(Modifiers::COMMAND, Key::F) {
            let screen = if self.screen == Screen::Log {
                Screen::Log
            } else {
                Screen::Browse
            };
            self.actions.push(Action::Open(screen));
            self.browse.focus_search = screen == Screen::Browse;
            self.log_view.focus_search = screen == Screen::Log;
        }
        if pressed(Modifiers::NONE, Key::F5) {
            self.actions.push(Action::RefreshShop);
            self.actions.push(Action::Examine);
        }
        // It first closes a menu or leaves a field.
        let is_in_something = self.was_typing || Popup::is_any_open(context);
        if !is_in_something && pressed(Modifiers::NONE, Key::Escape) {
            self.go_back(context);
        }
    }

    pub fn show(&mut self, context: &Context) {
        self.receive();
        self.shortcuts(context);
        self.follow_pads(context);
        for file in context.input(|input| input.raw.dropped_files.clone()) {
            if let Some(path) = file.path.filter(|_| self.welcome.is_none()) {
                self.actions.push(Action::AddLocal(path));
            }
        }
        // While the player was in Steam, the game may have been updated or removed. While they were
        // in the game, a party may have brought mods.
        let came_back = context.input(|input| {
            input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::WindowFocused(true)))
        });
        if came_back && self.last_look.elapsed() > LOOK_AGAIN {
            self.load_library();
        }
        if came_back && self.last_refresh.elapsed() > REFRESH_AGAIN {
            self.actions.push(Action::RefreshShop);
        }

        self.leave_room_for_hints(context);
        if self.welcome.is_some() {
            self.show_welcome(context);
        } else {
            self.show_tabs(context);
            self.show_screen(context);
        }
        self.show_dialog(context);
        self.show_progress(context);
        self.show_notices(context);
        self.show_hints(context);
        self.was_typing = focus::is_typing(context);

        for action in std::mem::take(&mut self.actions) {
            match &self.updating {
                Some(job) if action.needs_mods() => {
                    job.reveal();
                    self.waiting.push(action);
                }
                _ => self.act(context, action),
            }
        }
        self.images.load(
            &mut self.jobs,
            self.shop.as_ref().map(|shop| &shop.catalog),
            context,
        );
        self.update_mods();
        self.follow_link();
        self.follow_updates(context);
    }

    /// Whether everything about the instance is known and nobody is in the middle of something.
    fn is_quiet(&self) -> bool {
        let is_looking = self.is_refreshing || self.is_examining || self.is_switching;
        self.library.is_some()
            && self.examined.is_some()
            && !is_looking
            && self.updating.is_none()
            && self.welcome.is_none()
            && self.dialog.is_none()
            && self.jobs.shown().is_none()
    }

    /// Gives all instances the newest versions of their mods. Nobody has to wait for it, unless they
    /// want to change or play an instance.
    fn update_mods(&mut self) {
        if !self.may_be_old || !self.is_quiet() || self.is_busy() {
            return;
        }
        self.may_be_old = false;
        let Some(catalog) = self.catalog() else {
            return;
        };
        let backend = self.backend.clone();
        let game = self.examined.as_ref().and_then(|found| found.game.clone());
        let work = move |task: Task| backend.update_mods(&catalog, game.as_ref(), task);
        let job = self
            .jobs
            .start_quietly("Updating your mods", work, |app, updated| {
                app.finish_update();
                for text in tell_updated(&updated, &app.told) {
                    app.notify(text);
                }
                app.told.extend(updated.asks);
                if !updated.mods.is_empty() {
                    app.load_library();
                }
            });
        self.updating = Some(job);
    }

    /// What the player wanted to do meanwhile happens now.
    fn finish_update(&mut self) {
        self.updating = None;
        self.actions.append(&mut self.waiting);
    }

    /// A link may name a mod that only the current list knows, so it waits for the first refresh.
    fn follow_link(&mut self) {
        if !self.is_quiet() {
            return;
        }
        if let Some(Link::Install { id, version }) = self.link.take() {
            let changes = vec![self.install_change(id, version)];
            self.plan("A link asks for this", changes, true, None);
        }
    }

    // ---- Messages ----

    pub(crate) fn notify(&mut self, text: impl Into<String>) {
        self.notices.push((Instant::now(), text.into()));
        // More would hide what is behind them.
        if self.notices.len() > 3 {
            self.notices.remove(0);
        }
    }

    pub(crate) fn notify_bug(&mut self) {
        self.is_examining = false;
        self.is_refreshing = false;
        self.is_stopping = false;
        self.finish_update();
        self.notify("Patchbay made a mistake and stopped what it was doing. Please try again.");
    }

    pub(crate) fn show_problems(&mut self, title: &str, problems: Vec<Diagnostic>) {
        // Whoever clicked on Cancel knows that it was cancelled.
        if problems
            .iter()
            .any(|problem| problem.code == &codes::CANCELLED)
        {
            return;
        }
        self.dialog = Some(Dialog::Problems {
            title: title.to_owned(),
            problems,
        });
    }

    // ---- Loading ----

    pub(crate) fn load_library(&mut self) {
        let (backend, name) = (self.backend.clone(), self.settings.instance.clone());
        let load = move |_: Task| backend.library(name.as_deref());
        self.library_requests += 1;
        let request = self.library_requests;
        self.jobs.start(None, load, move |app, result| {
            if request != app.library_requests {
                return;
            }
            app.is_switching = false;
            match result {
                Ok(library) => app.take_library(library),
                Err(problem) => app.library_problem = Some(problem),
            }
        });
    }

    fn take_library(&mut self, library: Library) {
        let name = &library.current.name;
        if self.instance_name().as_ref() != Some(name) {
            self.follow_logs(name);
            if !self.is_live() {
                self.session = library.last_start.clone();
                self.playing = Some(name.clone());
            }
        }
        let is_there = |name: &String| {
            let mut all = library.instances.iter();
            all.any(|other| other.name == *name && other.problem.is_some())
        };
        self.broken = self.broken.take().filter(is_there);
        self.library = Some(Arc::new(library));
        self.library_problem = None;
        self.examine();
    }

    /// Shows what the last start with an instance wrote.
    fn follow_logs(&mut self, instance: &str) {
        self.log.clear();
        self.watch.logs(launch::logs(&self.backend.home, instance));
    }

    fn load_remembered_shop(&mut self) {
        let Some(address) = RegistryAddress::of(&self.settings) else {
            return;
        };
        self.is_refreshing = true;
        let backend = self.backend.clone();
        let load = move |_: Task| backend.remembered_shop(&address);
        self.jobs.start(None, load, |app, shop| {
            app.shop = shop.map(Arc::new);
            app.refresh_shop();
        });
    }

    fn refresh_shop(&mut self) {
        let Some(address) = RegistryAddress::of(&self.settings) else {
            self.is_refreshing = false;
            return;
        };
        self.is_refreshing = true;
        self.last_refresh = Instant::now();
        let backend = self.backend.clone();
        let load = move |task: Task| backend.shop(&address, task);
        self.jobs.start(None, load, |app, result| {
            app.is_refreshing = false;
            match result {
                Ok(shop) => {
                    app.shop = Some(Arc::new(shop));
                    app.shop_problem = None;
                    app.images.forget_failures();
                    app.may_be_old = true;
                }
                Err(problem) => app.shop_problem = Some(problem),
            }
            app.examine();
        });
    }

    pub(crate) fn examine(&mut self) {
        let Some(instance) = self.instance_name() else {
            return;
        };
        if self.is_examining {
            self.examine_again = true;
            return;
        }
        self.is_examining = true;
        self.last_look = Instant::now();
        let (backend, catalog) = (self.backend.clone(), self.catalog());
        let folder = self.chosen_game_folder();
        let look =
            move |task: Task| backend.examine(&instance, folder.as_deref(), catalog.as_ref(), task);
        self.jobs.start(None, look, |app, mut examined| {
            if RegistryAddress::of(&app.settings).is_none() {
                // Refreshing would not help. That there is no registry is said where mods are listed.
                examined
                    .problems
                    .retain(|problem| problem.code != &codes::REGISTRY_UNREACHABLE);
            }
            let replaced = app.tell_newer(&examined.newer);
            if examined.renewed {
                app.notify("The files of Patchbay in the game folder are up to date again.");
            }
            let before = app.examined.replace(examined);
            app.is_examining = false;
            app.tidy();
            if replaced {
                app.load_library();
            } else if std::mem::take(&mut app.examine_again) {
                app.examine();
            } else {
                if std::mem::take(&mut app.has_new_mods) {
                    app.warn_about_mods(before.map(|before| before.problems).unwrap_or_default());
                }
                if !app.is_switching && std::mem::take(&mut app.plays_soon) {
                    app.play_or_explain();
                }
            }
        });
    }

    /// Once after every update of Patchbay or of the game.
    fn tidy(&mut self) {
        let Some(build) = self.build().filter(|_| !self.is_busy()) else {
            return;
        };
        let now = toml::Value::from(format!("{} {build}", backend::VERSION));
        if self.launcher_setting(TIDIED) == Some(&now) || self.settings_are_damaged {
            return;
        }
        self.set_launcher_setting(TIDIED, Some(now));
        let backend = self.backend.clone();
        let work = move |_: Task| backend.tidy(&build);
        self.jobs.start(None, work, |_, ()| ());
    }

    /// Says which mods were replaced, if there are any.
    fn tell_newer(&mut self, newer: &NewerFiles) -> bool {
        let NewerFiles::Used(names) = newer else {
            return false;
        };
        let names = names.join(" and ");
        self.notify(format!(
            "The old file of {names} was not allowed. The newer one is in use now."
        ));
        true
    }

    /// Says at once, and not only before the next start, that a new mod does not fit.
    fn warn_about_mods(&mut self, known: Vec<Diagnostic>) {
        let is_new = |problem: &&Diagnostic| {
            let is_known = known.iter().any(|known| known.message == problem.message);
            problem.is_error() && backend::is_about_mods(problem) && !is_known
        };
        let found = self.examined.iter().flat_map(|examined| &examined.problems);
        let new: Vec<_> = found.filter(is_new).cloned().collect();
        if !new.is_empty() && self.dialog.is_none() {
            self.show_problems("The game does not start with this", new);
        }
    }

    fn open_mod(&mut self, id: ModId) {
        self.page = Some(Page {
            id: id.clone(),
            details: None,
            readme: Document::default(),
        });
        let (backend, shop) = (self.backend.clone(), self.shop.clone());
        let installed = self.installed(&id).cloned();
        let load = move |task: Task| {
            let details = backend.details(&id, shop.as_deref(), installed.as_ref(), task);
            let readme = details
                .as_ref()
                .map(|details| Document::parse(&details.readme));
            (id, readme.unwrap_or_default(), details)
        };
        self.jobs.start(None, load, |app, (id, readme, details)| {
            // The player may have gone to another mod meanwhile.
            if let Some(page) = app.page.as_mut().filter(|page| page.id == id) {
                page.details = Some(details);
                page.readme = readme;
            }
        });
    }

    // ---- Settings ----

    pub(crate) fn save_settings(&mut self) {
        if self.settings_are_damaged {
            self.notify(
                "settings.toml is damaged, so this change is lost when you close Patchbay.",
            );
        } else if let Err(problem) = self.settings.save(&self.backend.home) {
            self.show_problems("The settings could not be saved", vec![problem]);
        }
    }

    pub(crate) fn set_launcher_setting(&mut self, key: &str, value: Option<toml::Value>) {
        let section = self
            .settings
            .other
            .entry(SECTION)
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        if let Some(table) = section.as_table_mut() {
            match value {
                Some(value) => drop(table.insert(key.to_owned(), value)),
                None => drop(table.remove(key)),
            }
        }
        self.save_settings();
    }

    // ---- Changing an instance ----

    /// The newest version is followed by updates; an older one the player chose stays.
    fn install_change(&self, id: ModId, version: Option<Version>) -> Change {
        let latest = self
            .shop
            .as_ref()
            .and_then(|shop| shop.find(&id))
            .map(|found| &found.latest);
        let version = match (&version, latest) {
            (Some(version), latest) if latest != Some(version) => Requirement::exact(version),
            (_, Some(latest)) => backend::newest(latest),
            _ => Requirement::any(),
        };
        Change::Add { id, version }
    }

    /// Works out the consequences and shows them. `clicked` is a mod the player just switched on or
    /// off: if nothing else happens, there is no question.
    fn plan(
        &mut self,
        title: &str,
        changes: Vec<Change>,
        is_from_link: bool,
        clicked: Option<ModId>,
    ) {
        // A moment after a click on another instance, it is not clear which one is meant.
        let Some(instance) = self.instance_name().filter(|_| !self.is_switching) else {
            return;
        };
        let confirm = Confirm {
            title: title.to_owned(),
            instance,
            planned: None,
            is_from_link,
            is_new_instance: false,
        };
        self.plan_for(confirm, changes, clicked);
    }

    fn plan_for(&mut self, confirm: Confirm, changes: Vec<Change>, clicked: Option<ModId>) {
        let (backend, catalog, build) = (self.backend.clone(), self.catalog(), self.build());
        let (name, is_new) = (confirm.instance.clone(), confirm.is_new_instance);
        let work = move |task: Task| {
            let instance = backend
                .instance(&name, is_new)
                .map_err(|problem| vec![problem])?;
            backend.plan(
                &instance,
                &changes,
                catalog.as_ref(),
                build.as_deref(),
                task,
            )
        };
        self.jobs.start(
            Some("One moment".into()),
            work,
            move |app, result| match result {
                Ok(planned) if planned.is_empty() && !confirm.is_new_instance => {
                    app.notify("Nothing changes. Other mods may need the versions you have.");
                    app.load_library();
                }
                Ok(planned) => {
                    let is_simple = clicked.is_some_and(|id| backend::is_simple(&planned, &id));
                    let confirm = Confirm {
                        planned: Some(planned),
                        ..confirm
                    };
                    if is_simple {
                        app.apply(confirm);
                    } else {
                        app.dialog = Some(Dialog::Confirm(Box::new(confirm)));
                    }
                }
                Err(problems) => app.show_problems("This is not possible", problems),
            },
        );
    }

    fn apply(&mut self, confirm: Confirm) {
        let Some(planned) = confirm.planned else {
            return;
        };
        let (backend, catalog, build) = (self.backend.clone(), self.catalog(), self.build());
        let is_new = confirm.is_new_instance;
        let name = confirm.instance;
        let is_download = planned.download_size > 0;
        let title = if is_download {
            "Installing"
        } else {
            "Changing your mods"
        };
        let work = move |task: Task| {
            let result = backend.apply(&planned, catalog.as_ref(), build.as_deref(), task);
            if result.is_ok() {
                backend.clean_replaced(&planned);
            }
            (planned, result)
        };
        self.jobs
            .start(Some(title.into()), work, move |app, (planned, result)| {
                match result {
                    Ok(()) => {
                        app.notify(describe(&planned));
                        app.has_new_mods = true;
                        // A mod switched on again, or one of a friend, may be an older version.
                        app.may_be_old = app.shop.is_some();
                        if is_new {
                            return app.choose_instance(name);
                        }
                    }
                    Err(problem) => {
                        let title = "Nothing was changed, because something went wrong";
                        app.show_problems(title, vec![problem]);
                    }
                }
                app.load_library();
            });
    }

    // ---- Instances ----

    fn choose_instance(&mut self, name: String) {
        self.settings.instance = Some(name);
        self.save_settings();
        self.examined = self.examined.take().map(|old| Examined {
            problems: Vec::new(),
            ..old
        });
        self.is_switching = true;
        self.plays_soon = false;
        self.broken = None;
        self.load_library();
    }

    fn work_on_instances(
        &mut self,
        title: &str,
        done: &'static str,
        act: impl FnOnce(&Instances) -> Result<Option<String>, Diagnostic> + Send + 'static,
    ) {
        let backend = self.backend.clone();
        let work = move |_: Task| act(&Instances::new(&backend.home));
        self.jobs
            .start(Some(title.into()), work, move |app, result| match result {
                Ok(choose) => {
                    app.notify(done);
                    match choose {
                        Some(name) => app.choose_instance(name),
                        None => app.load_library(),
                    }
                }
                Err(problem) => {
                    app.show_problems("This did not work", vec![problem]);
                    app.load_library();
                }
            });
    }

    fn free_instance_name(&self, wish: &str) -> String {
        let taken = self.library.as_ref().map(|library| &library.instances);
        free_name(wish, |name| {
            taken.is_some_and(|instances| instances.iter().any(|other| other.name == name))
        })
    }

    fn import(&mut self, text: &str) {
        let shared = match Shared::parse(text) {
            Ok(shared) => shared,
            Err(problem) => return self.show_problems("This cannot be imported", vec![problem]),
        };
        let name = self.free_instance_name(&shared.name);

        let confirm = Confirm {
            title: format!("Import as the new instance \u{201c}{name}\u{201d}"),
            instance: name,
            planned: None,
            is_from_link: false,
            is_new_instance: true,
        };
        self.plan_for(confirm, vec![Change::Import(shared)], None);
    }

    // ---- Actions ----

    fn act(&mut self, context: &Context, action: Action) {
        match action {
            Action::Open(screen) => {
                self.page = None;
                self.screen = screen;
            }
            Action::OpenMod(id) => self.open_mod(id),
            Action::ClosePage => self.page = None,
            Action::Ask(dialog) => self.dialog = Some(dialog),

            Action::Play => self.play(),
            Action::PlayWithoutMods => self.play_without_mods(),
            Action::Stop => self.stop(),
            Action::Examine => self.examine(),
            Action::InstallPatchbay => self.install_patchbay(),
            Action::RemovePatchbay => self.remove_patchbay(),

            Action::RefreshShop => {
                if !self.is_refreshing {
                    self.refresh_shop();
                }
            }
            Action::Install(id, version) => {
                let title = if self.installed(&id).is_some() {
                    "Change this mod"
                } else {
                    "Install"
                };
                let changes = vec![self.install_change(id.clone(), version)];
                self.plan(title, changes, false, Some(id));
            }
            Action::Update(id) => {
                let mut updates = self.updates();
                updates.retain(|(installed, _)| installed.locked.id == id);
                let changes = updates
                    .into_iter()
                    .flat_map(|(m, to)| backend::update(m, to));
                self.plan("Update", changes.collect(), false, None);
            }
            Action::UpdateAll => {
                let changes = self
                    .updates()
                    .into_iter()
                    .flat_map(|(m, to)| backend::update(m, to));
                self.plan("Update everything", changes.collect(), false, None);
            }
            Action::Remove(id) => self.plan("Remove", vec![Change::Remove(id)], false, None),
            Action::Enable(id, is_on) => {
                let change = if is_on {
                    Change::Enable(id.clone())
                } else {
                    Change::Disable(id.clone())
                };
                let title = if is_on { "Switch on" } else { "Switch off" };
                self.plan(title, vec![change], false, Some(id));
            }
            Action::Repair => self.plan("Repair", vec![Change::Repair], false, None),
            // Every plan reads the files of local mods again.
            Action::UseNewerFiles => self.plan("Use the newer file", Vec::new(), false, None),
            Action::AddLocal(path) => {
                self.plan(
                    "Add from this computer",
                    vec![Change::AddLocal(path)],
                    false,
                    None,
                );
            }
            Action::PickLocal { is_folder } => self.pick(
                move || {
                    let dialog = rfd::FileDialog::new().set_title("Choose a mod");
                    if is_folder {
                        dialog.pick_folder()
                    } else {
                        dialog.add_filter("Patchbay mod", &["patchbay"]).pick_file()
                    }
                },
                |app, path| app.actions.push(Action::AddLocal(path)),
            ),
            Action::Apply(confirm) => self.apply(*confirm),

            Action::ChooseInstance(name) => self.choose_instance(name),
            Action::Create(name) => {
                self.work_on_instances("One moment", "The instance is ready.", move |all| {
                    all.create(&name).map(|new| Some(new.name))
                });
            }
            Action::Rename(from, to) => {
                let is_current = self.instance_name().as_ref() == Some(&from);
                self.work_on_instances("One moment", "Renamed.", move |all| {
                    all.rename(&from, &to)
                        .map(|new| is_current.then_some(new.name))
                });
            }
            Action::Duplicate(from, to) => {
                self.work_on_instances("Copying the instance", "The copy is ready.", move |all| {
                    all.duplicate(&from, &to).map(|_| None)
                });
            }
            Action::DeleteInstance(name) => {
                self.work_on_instances("Deleting the instance", "Deleted.", move |all| {
                    all.delete(&name).map(|()| None)
                });
            }
            Action::ShareInstance(name) => self.share(&name),
            Action::PickImport => self.pick(
                || {
                    rfd::FileDialog::new()
                        .set_title("Choose a shared instance")
                        .add_filter("Shared instance", &["toml", "txt"])
                        .pick_file()
                },
                |app, path| match patchbay_core::files::read(&path) {
                    Ok(content) => app.import(&String::from_utf8_lossy(&content)),
                    Err(problem) => app.show_problems("This cannot be imported", vec![problem]),
                },
            ),
            Action::Import(text) => self.import(&text),

            Action::OpenFolder(path) => self.open_folder(&path),
            Action::SaveText(text) => self.pick(
                || {
                    rfd::FileDialog::new()
                        .set_title("Save the shared instance")
                        .set_file_name("stage-tour-mods.toml")
                        .save_file()
                },
                move |app, path| match patchbay_core::files::write_atomic(&path, text.as_bytes()) {
                    Ok(()) => app.notify("Saved."),
                    Err(problem) => app.show_problems("This did not work", vec![problem]),
                },
            ),
            Action::CopyText(text) => {
                context.copy_text(text);
                self.notify("Copied.");
            }
            Action::CleanCache => self.clean_cache(),
            Action::PickGameFolder => self.pick(
                || {
                    rfd::FileDialog::new()
                        .set_title("Choose the folder with StageTour.exe")
                        .pick_folder()
                },
                |app, path| {
                    let path = path.to_string_lossy().into_owned();
                    app.set_launcher_setting(GAME_FOLDER, Some(path.into()));
                    app.examine();
                },
            ),
            Action::ForgetGameFolder => {
                self.set_launcher_setting(GAME_FOLDER, None);
                self.examine();
            }
            Action::FinishWelcome { install } => {
                self.welcome = None;
                self.set_launcher_setting(WELCOMED, Some(true.into()));
                if install {
                    self.install_patchbay();
                }
            }

            Action::UpdatePatchbay(release) => self.update_patchbay(context, release),
            Action::OpenPage(address) => self.open_page(&address),
        }
    }

    fn play(&mut self) {
        let Some(instance) = self.instance_name() else {
            return;
        };
        let (backend, catalog) = (self.backend.clone(), self.catalog());
        let (folder, name) = (self.chosen_game_folder(), instance.clone());
        let work = move |task: Task| backend.play(&name, folder.as_deref(), catalog.as_ref(), task);
        self.jobs.start(
            Some("Starting the game".into()),
            work,
            move |app, result| match result {
                Ok(started) => {
                    app.tell_newer(&started.newer);
                    app.follow_logs(&instance);
                    app.watch.session(Some(started.game));
                    app.session = Some(Seen::new(Phase::Waiting, None));
                    app.playing = Some(instance);
                    app.load_library();
                }
                Err(mut problems) => {
                    // Warnings did not stop it. They are shown next to the instances.
                    problems.retain(|p| p.is_error() || p.code == &codes::CANCELLED);
                    app.show_problems("The game was not started", problems);
                    app.load_library();
                }
            },
        );
    }

    fn stop(&mut self) {
        if !self.is_running {
            // Steam was asked for the game, but there is none yet.
            self.session = None;
            return self.watch.session(None);
        }
        if std::mem::replace(&mut self.is_stopping, true) {
            return;
        }
        let backend = self.backend.clone();
        let work = move |_: Task| backend.platform.stop();
        self.jobs.start(None, work, |app, result| {
            app.is_stopping = false;
            if let Err(problem) = result {
                return app.show_problems("The game could not be closed", vec![problem]);
            }
            app.is_running = false;
            app.after_game();
            app.watch.session(None);
            let ended = |seen| Seen {
                phase: Phase::Closed,
                ..seen
            };
            app.session = app.session.take().map(ended).and_then(Seen::after_stop);
        });
    }

    fn play_without_mods(&mut self) {
        let backend = self.backend.clone();
        let work = move |_: Task| backend.play_without_mods();
        self.jobs.start(None, work, |app, result| match result {
            Ok(()) => {
                app.session = None;
                app.notify("Steam is starting the game without mods.");
            }
            Err(problem) => app.show_problems("The game was not started", vec![problem]),
        });
    }

    fn install_patchbay(&mut self) {
        let Some(game) = self.examined.as_ref().and_then(|found| found.game.clone()) else {
            // Then the reason is shown already.
            return self.examine();
        };
        let backend = self.backend.clone();
        let work = move |_: Task| backend.install_into(&game.game.folder);
        self.jobs.start(
            Some("Adding Patchbay to the game".into()),
            work,
            |app, result| {
                match result {
                    Ok(()) => app.notify("Patchbay is in the game folder now."),
                    Err(problem) => app.show_problems("Patchbay was not added", vec![problem]),
                }
                app.examine();
            },
        );
    }

    fn remove_patchbay(&mut self) {
        let Some(game) = self.examined.as_ref().and_then(|found| found.game.clone()) else {
            return;
        };
        let backend = self.backend.clone();
        let work = move |_: Task| {
            install::uninstall(&game.game.folder)?;
            backend.platform.open_links(false)
        };
        self.jobs.start(
            Some("Removing Patchbay from the game".into()),
            work,
            |app, result| {
                match result {
                    Ok(()) => app.notify("Patchbay is out of the game folder."),
                    Err(problem) => app.show_problems("Patchbay was not removed", vec![problem]),
                }
                app.examine();
            },
        );
    }

    fn share(&mut self, name: &str) {
        let instance = match self.backend.instance(name, false) {
            Ok(instance) => instance,
            Err(problem) => return self.show_problems("This did not work", vec![problem]),
        };
        let (shared, missing) = instance.share();
        self.dialog = Some(Dialog::Share {
            title: format!("Share \u{201c}{name}\u{201d}"),
            text: shared.to_text(),
            missing,
        });
    }

    /// Shows a dialog of Windows, which waits in its own thread.
    fn pick(
        &mut self,
        ask: impl FnOnce() -> Option<PathBuf> + Send + 'static,
        done: impl FnOnce(&mut Self, PathBuf) + Send + 'static,
    ) {
        if self.backend.platform.opens_windows() {
            self.jobs.start(
                None,
                move |_: Task| ask(),
                |app, path| {
                    if let Some(path) = path {
                        done(app, path);
                    }
                },
            );
        }
    }

    fn open_folder(&mut self, path: &std::path::Path) {
        if !self.backend.platform.opens_windows() {
            return;
        }
        // Explorer reports an error even if it opened the folder, so nothing is learnt from it.
        if std::process::Command::new("explorer")
            .arg(path)
            .spawn()
            .is_err()
        {
            self.notify("Windows Explorer could not be started.");
        }
    }

    fn clean_cache(&mut self) {
        let backend = self.backend.clone();
        let work = move |_: Task| Instances::new(&backend.home).clean_cache();
        self.jobs
            .start(Some("Cleaning up".into()), work, |app, result| {
                match result {
                    Ok(0) => app.notify("There was nothing to delete."),
                    Ok(1) => app.notify("One unused mod was deleted."),
                    Ok(number) => app.notify(format!("{number} unused mods were deleted.")),
                    Err(problem) => app.show_problems("This did not work", vec![problem]),
                }
                // The list says which mods are on this computer.
                app.load_library();
            });
    }

    pub(crate) fn ask_name(&mut self, purpose: NameFor, suggestion: &str) {
        let text = match purpose {
            NameFor::Rename(_) => suggestion.to_owned(),
            _ => self.free_instance_name(suggestion),
        };
        self.dialog = Some(Dialog::Name(Name {
            purpose,
            text,
            is_new: true,
        }));
    }
}

impl eframe::App for App {
    fn update(&mut self, context: &Context, _frame: &mut eframe::Frame) {
        self.show(context);
    }
}

/// `main`, `main-2`, `main-3`, ...
fn free_name(name: &str, is_taken: impl Fn(&str) -> bool) -> String {
    if !is_taken(name) {
        return name.to_owned();
    }
    let short: String = name.chars().take(60).collect();
    let numbered = (2..).map(|number| format!("{short}-{number}"));
    numbered
        .into_iter()
        .find(|name| !is_taken(name))
        .expect("there are endless numbers")
}

/// Says what an update did. Of the mods that need an answer only those are named that were not `told`
/// before.
fn tell_updated(updated: &Updated, told: &BTreeSet<String>) -> Vec<String> {
    let list = |names: &[&str]| match names {
        [] => None,
        [one] => Some((*one).to_owned()),
        [some @ .., last] if some.len() < 3 => Some(format!("{} and {last}", some.join(", "))),
        many => Some(format!("{} mods", many.len())),
    };
    let new: Vec<&str> = updated.mods.iter().map(String::as_str).collect();
    let asks: Vec<&str> = updated.asks.difference(told).map(String::as_str).collect();
    let new = list(&new).map(|names| format!("Updated to the newest version: {names}."));
    let asks = list(&asks).map(|names| {
        format!(
            "There is a newer version of {names}, which uses more of the internet. Update it on \
             the page with your mods if you agree."
        )
    });
    new.into_iter().chain(asks).collect()
}

fn describe(planned: &Planned) -> String {
    use patchbay_core::instance::StepKind;
    let [step] = planned.steps.as_slice() else {
        return format!("Done: {} mods changed.", planned.steps.len());
    };
    let name = &step.name;
    match &step.kind {
        StepKind::Install(version) => format!("{name} {version} is installed."),
        StepKind::Replace { to, .. } => format!("{name} has version {to} now."),
        StepKind::Reinstall(_) => format!("{name} is repaired."),
        StepKind::Remove(_) => format!("{name} is removed."),
        StepKind::Enable => format!("{name} is on."),
        StepKind::Disable => format!("{name} is off."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_update_is_told_in_a_few_words() {
        let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
        let tell = |mods: &[&str], asks: &[&str]| {
            let updated = Updated {
                mods: names(mods),
                asks: names(asks),
            };
            tell_updated(&updated, &names(&["Known"]))
        };
        assert!(tell(&[], &["Known"]).is_empty(), "nothing is said twice");
        assert_eq!(tell(&["A"], &[]), ["Updated to the newest version: A."]);
        let three = "Updated to the newest version: A, B and C.";
        assert_eq!(tell(&["C", "B", "A"], &[]), [three]);
        let many = tell(&["A", "B", "C", "D"], &["Known", "Chat"]);
        assert_eq!(many[0], "Updated to the newest version: 4 mods.");
        assert!(many[1].starts_with("There is a newer version of Chat, which"));
    }

    #[test]
    fn a_taken_name_gets_a_number() {
        let taken = ["main", "main-2"];
        let is_taken = |name: &str| taken.contains(&name);
        assert_eq!(free_name("co-op", is_taken), "co-op");
        assert_eq!(free_name("main", is_taken), "main-3");
    }
}
