//! What the screens ask `patchbay-core` for. Everything here blocks and runs in jobs.

use crate::platform::{Follow, Platform, Seen};
use crate::prepare::{Prepare, Target};
use patchbay_core::components;
use patchbay_core::diagnostic::{Diagnostic, Severity, codes};
use patchbay_core::home::Settings;
use patchbay_core::install::{self, Proxy};
use patchbay_core::instance::{
    Change, Context, Instance, Instances, LockedMod, Planned, Step, StepKind, Wanted,
};
use patchbay_core::launch::{self, Components, Environment, Prepared, Session};
use patchbay_core::manifest::Side;
use patchbay_core::package::Unpacked;
use patchbay_core::registry::{
    AdvisoryList, Catalog, Client, Games, ModSummary, PublicKey, Timestamp, Trust, VersionEntry,
};
use patchbay_core::steam::{self, GAME_EXE, Game, Steam};
use patchbay_core::{Home, Manifest, ModId, Requirement, Task, Version};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Used if the settings name no registry, which only the command line writes there. A release is
/// built with both.
const REGISTRY: Option<&str> = option_env!("PATCHBAY_REGISTRY");
const REGISTRY_KEY: Option<&str> = option_env!("PATCHBAY_REGISTRY_KEY");

/// Patchbay's own files, if this is the program for players. `build.rs` puts them here.
static COMPONENTS: Option<&[u8]> = include!(concat!(env!("OUT_DIR"), "/components.rs"));

/// Of the program and of the mod API, which are released together.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Created if there is no instance yet.
const FIRST_INSTANCE: &str = "main";

/// Section of `settings.toml` that belongs to this program.
pub const SECTION: &str = "launcher";
pub const GAME_FOLDER: &str = "game_folder";

/// The folder of the game, if the player had to choose it.
pub fn chosen_game_folder(settings: &Settings) -> Option<PathBuf> {
    settings
        .other
        .get(SECTION)?
        .get(GAME_FOLDER)?
        .as_str()
        .map(PathBuf::from)
}

pub struct Backend {
    pub home: Home,
    pub components: Components,
    pub patchbay: Version,
    pub platform: Box<dyn Platform>,
    pub prepare: Box<dyn Prepare>,
    /// Starts mods the sandbox would not let through. It is only for the program that runs
    /// Patchbay's own game tests, whose mod has to look at everything. Nothing that players get sets
    /// it, and no setting, argument or file leads here.
    pub without_sandbox: bool,
}

/// Where mods come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryAddress {
    pub location: String,
    pub keys: Vec<String>,
}

impl RegistryAddress {
    pub fn of(settings: &Settings) -> Option<Self> {
        match &settings.registry {
            Some(location) => Some(Self {
                location: location.clone(),
                keys: settings.registry_keys.clone(),
            }),
            None => Some(Self {
                location: REGISTRY?.to_owned(),
                keys: REGISTRY_KEY?.split(',').map(str::to_owned).collect(),
            }),
        }
    }
}

/// The installed game.
#[derive(Debug, Clone)]
pub struct Installed {
    pub steam: Steam,
    pub game: Game,
    /// [`steam::BuildHashes::id`]
    pub build: String,
    /// Whether our `version.dll` is in the game folder.
    pub has_patchbay: bool,
    /// Whether anything of ours is there. Another program may have replaced our `version.dll`.
    pub has_files: bool,
    /// Why Steam would not start the game from this folder.
    pub obstacle: Option<Diagnostic>,
}

/// The state of everything the start depends on.
#[derive(Debug, Default)]
pub struct Examined {
    pub game: Option<Installed>,
    /// Errors first.
    pub problems: Vec<Diagnostic>,
    pub newer: NewerFiles,
    /// The game had files of another Patchbay, and has ours now.
    pub renewed: bool,
}

/// What became of newer versions in the registry.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Updated {
    /// Names of the mods that have one now.
    pub mods: BTreeSet<String>,
    /// Names of those that would connect to more sites, so that the player has to agree.
    pub asks: BTreeSet<String>,
}

/// What became of refused mods from this computer whose file has changed since.
#[derive(Debug, Default, PartialEq, Eq)]
pub enum NewerFiles {
    #[default]
    None,
    /// The names of the mods that were replaced.
    Used(Vec<String>),
    /// They bring something the player has to agree to, such as another site.
    Ask,
}

/// A game that was asked for.
pub struct Started {
    pub game: Box<dyn Follow>,
    pub newer: NewerFiles,
}

impl Examined {
    /// A game that was not analysed yet is no obstacle, because starting it does that.
    pub fn can_start(&self) -> bool {
        self.game.is_some() && !self.problems.iter().any(is_obstacle)
    }
}

pub fn is_obstacle(problem: &Diagnostic) -> bool {
    problem.is_error() && problem.code != &codes::BINDINGS_MISSING
}

/// Whether the view of the game that mods use is missing or damaged.
fn is_not_analysed(checked: &Result<Prepared, Vec<Diagnostic>>) -> bool {
    let is_missing = |problem: &Diagnostic| problem.code == &codes::BINDINGS_MISSING;
    matches!(checked, Err(problems) if problems.iter().any(is_missing))
}

/// Whether only other mods, or other versions of them, help.
pub fn is_about_mods(problem: &Diagnostic) -> bool {
    let codes = [
        &codes::MOD_REVOKED,
        &codes::MOD_INCOMPATIBLE,
        &codes::MOD_CONFLICT,
        &codes::PATCH_TWO_REPLACEMENTS,
    ];
    // All codes from 4000 on are about what the code of a mod does.
    codes.contains(&problem.code) || problem.code.id.starts_with("PB4")
}

/// All instances, and the chosen one in detail.
#[derive(Debug, Clone)]
pub struct Library {
    pub instances: Vec<Overview>,
    pub current: Instance,
    pub mods: Vec<InstalledMod>,
    /// Everything on this computer, whichever instance uses it.
    pub stored: BTreeSet<(ModId, Version)>,
    /// If the last start with it was one without mods.
    pub last_start: Option<Seen>,
}

#[derive(Debug, Clone)]
pub struct Overview {
    pub name: String,
    pub mods: usize,
    pub enabled: usize,
    /// If its files cannot be read.
    pub problem: Option<Diagnostic>,
}

#[derive(Debug, Clone)]
pub struct InstalledMod {
    pub locked: LockedMod,
    /// Missing if the files of the mod are gone.
    pub manifest: Option<Manifest>,
    /// What the player asked for, unless it is only here because others need it.
    pub wanted: Option<Wanted>,
    /// Names of the enabled mods that need it.
    pub needed_by: Vec<String>,
    /// Its settings and saves, once there are any.
    pub data: Option<PathBuf>,
    pub icon: Option<PathBuf>,
}

impl InstalledMod {
    pub fn name(&self) -> &str {
        self.manifest
            .as_ref()
            .map_or(self.locked.id.as_str(), |manifest| &manifest.name)
    }

    pub fn side(&self) -> Side {
        self.manifest
            .as_ref()
            .map(|manifest| manifest.side)
            .unwrap_or_default()
    }
}

/// The list of mods a registry offers.
#[derive(Clone)]
pub struct Shop {
    pub catalog: Catalog,
    pub mods: Vec<ModSummary>,
    pub games: Games,
    pub advisories: AdvisoryList,
}

/// Everything for the page of one mod.
#[derive(Debug, Clone)]
pub struct Details {
    pub id: ModId,
    /// Newest first. Empty for mods from this computer.
    pub versions: Vec<VersionEntry>,
    /// What the page describes: the installed version of a local mod, else the newest one.
    pub manifest: Manifest,
    pub readme: String,
}

impl Backend {
    /// The version the components belong to is part of the path.
    pub fn new(home: Home, platform: Box<dyn Platform>, prepare: Box<dyn Prepare>) -> Self {
        let components = Components::new(home.components(VERSION));
        let patchbay = VERSION.parse().expect("cargo accepts only valid versions");
        Self {
            home,
            components,
            patchbay,
            platform,
            prepare,
            without_sandbox: false,
        }
    }

    /// `chosen` is the folder from the settings, for the case that Steam's record of the game is
    /// not understood.
    pub fn find_game(&self, chosen: Option<&Path>, task: Task) -> Result<Installed, Diagnostic> {
        let steam = self.platform.steam()?;
        let (game, obstacle) = match chosen {
            Some(folder) => chosen_game(folder, steam.game())?,
            None => (steam.game()?, None),
        };
        let build = steam::hash_build(&game.folder, &self.home.hash_cache(), task)?.id();
        let has_patchbay = matches!(install::find_proxy(&game.folder)?, Proxy::Ours { .. });
        let has_files = install::is_present(&game.folder)?;
        Ok(Installed {
            steam,
            game,
            build,
            has_patchbay,
            has_files,
            obstacle,
        })
    }

    /// Finds the game and everything that would go wrong when starting it. What Patchbay can put
    /// right without a question is done.
    pub fn examine(
        &self,
        instance: &str,
        chosen: Option<&Path>,
        catalog: Option<&Catalog>,
        task: Task,
    ) -> Examined {
        let incomplete = self.bring_components().err().into_iter();
        let game = match self.find_game(chosen, task) {
            Ok(game) => game,
            Err(problem) => {
                let problems = incomplete.chain([problem]).collect();
                return Examined {
                    problems,
                    ..Examined::default()
                };
            }
        };
        if game.has_patchbay {
            // Without them only links on websites do nothing.
            let _ = self.platform.open_links(true);
        }
        let renewed = self.renew_files(&game);
        let mut checked = self.check(instance, &game, catalog, task);
        if is_not_analysed(&checked)
            && self
                .prepare
                .renew(&self.target(&game.build), task)
                .is_ok_and(|is_done| is_done)
        {
            checked = self.check(instance, &game, catalog, task);
        }
        let newer = self.use_newer_files(&mut checked, instance, &game, catalog, task);
        let mut problems = match checked {
            Ok(prepared) => prepared.remarks,
            Err(problems) => problems,
        };
        if incomplete.len() > 0 {
            // It says what to do, and not only which files are missing.
            problems.retain(|problem| problem.code != &codes::COMPONENTS_MISSING);
            problems.splice(..0, incomplete);
        }
        if game.has_patchbay && self.platform.is_running() {
            // It is solved as soon as the game is closed.
            problems.retain(|problem| problem.code != &codes::HOOK_MISSING);
        }
        if !game.game.ready {
            let message = "Steam is still installing or updating the game";
            let problem = Diagnostic::new(&codes::GAME_NOT_READY, message);
            problems.push(problem.help("wait until Steam has finished"));
        }
        problems.sort_by_key(|problem| std::cmp::Reverse(problem.severity));
        Examined {
            game: Some(game),
            problems,
            newer,
            renewed,
        }
    }

    /// After an update of Patchbay the game still has the files of the one before. The player said
    /// yes to them once, so there is no new question. If it fails, the check says what is wrong.
    fn renew_files(&self, game: &Installed) -> bool {
        // A game in use holds on to them.
        game.obstacle.is_none()
            && !self.platform.is_running()
            && install::refresh(&game.game.folder, &self.components.proxy(), &self.home)
                .unwrap_or(false)
    }

    /// Deletes what earlier versions of Patchbay and of the game left.
    pub fn tidy(&self, build: &str) {
        if !self.platform.is_running() {
            components::forget_others(&self.home, VERSION, build);
        }
    }

    /// Brings the mods of all instances to the newest versions that fit. What needs an answer of
    /// the player stays as it is: a local mod, a version chosen on purpose, and one that connects to
    /// more sites. So does an instance the game would not start with afterwards.
    pub fn update_mods(&self, catalog: &Catalog, game: Option<&Installed>, task: Task) -> Updated {
        let all = Instances::new(&self.home);
        let mut updated = Updated::default();
        for name in all.list().unwrap_or_default() {
            // A running game keeps what it has loaded, and a party may be changing it right now.
            if self.platform.is_running() || task.check().is_err() {
                break;
            }
            if let Ok(instance) = all.open(&name) {
                self.update_instance(&instance, catalog, game, task, &mut updated);
            }
        }
        updated
    }

    fn update_instance(
        &self,
        instance: &Instance,
        catalog: &Catalog,
        game: Option<&Installed>,
        task: Task,
        updated: &mut Updated,
    ) {
        let build = game.map(|game| &*game.build);
        let mut held = BTreeSet::new();
        let planned = loop {
            let ids = instance.installed().iter().map(|locked| &locked.id);
            let updates = ids.filter(|id| !held.contains(*id)).cloned();
            let updates = updates.map(Change::Update).chain([Change::KeepLocal]);
            let updates: Vec<_> = updates.collect();
            let Ok(planned) = self.plan(instance, &updates, Some(catalog), build, task) else {
                return;
            };
            let asks = |step: &&Step| step.kind.brings_files() && !step.new_hosts.is_empty();
            let asking: Vec<&Step> = planned.steps.iter().filter(asks).collect();
            if asking.is_empty() {
                break planned;
            }
            updated
                .asks
                .extend(asking.iter().map(|step| step.name.clone()));
            // The others may do without them.
            let new = asking.iter().map(|step| step.id.clone());
            let count = held.len();
            held.extend(new.filter(|id| instance.find(id).is_some()));
            if held.len() == count {
                return;
            }
        };
        if planned.is_empty() {
            return;
        }
        let refusals = || -> Vec<String> {
            let checked = game.map(|game| self.check(&instance.name, game, Some(catalog), task));
            let problems = checked.and_then(Result::err).unwrap_or_default();
            let refused = problems.into_iter();
            let refused = refused.filter(|problem| problem.is_error() && is_about_mods(problem));
            refused.map(|problem| problem.message).collect()
        };
        let before = refusals();
        if self.apply(&planned, Some(catalog), build, task).is_err() {
            return;
        }
        if refusals().iter().any(|problem| !before.contains(problem)) {
            let _ = instance.restore();
            return;
        }
        self.clean_replaced(&planned);
        let new = planned.steps.iter();
        let new = new.filter(|step| matches!(step.kind, StepKind::Replace { .. }));
        updated.mods.extend(new.map(|step| step.name.clone()));
    }

    /// Frees the room of versions nobody uses any more. It only costs room if that fails.
    pub fn clean_replaced(&self, planned: &Planned) {
        if !self.platform.is_running() {
            let _ = Instances::new(&self.home).clean_replaced(planned);
        }
    }

    /// Whoever got another file of a refused mod and put it where the old one was does not have to
    /// add it again. The new file is checked like every other.
    fn use_newer_files(
        &self,
        checked: &mut Result<Prepared, Vec<Diagnostic>>,
        instance: &str,
        game: &Installed,
        catalog: Option<&Catalog>,
        task: Task,
    ) -> NewerFiles {
        let is_refusal = |problem: &Diagnostic| problem.is_error() && is_about_mods(problem);
        // A running game keeps what it has loaded.
        if !matches!(checked, Err(problems) if problems.iter().any(is_refusal))
            || self.platform.is_running()
        {
            return NewerFiles::None;
        }
        let Ok(current) = Instances::new(&self.home).open(instance) else {
            return NewerFiles::None;
        };
        // Every plan reads the files of these mods again.
        let is_local = |locked: &LockedMod| locked.enabled && locked.trust == Trust::Local;
        if !current.installed().iter().any(is_local) {
            return NewerFiles::None;
        }
        let build = Some(&*game.build);
        let Ok(planned) = self.plan(&current, &[], catalog, build, task) else {
            return NewerFiles::None;
        };
        let is_newer = |step: &Step| {
            step.trust == Trust::Local && matches!(step.kind, StepKind::Replace { .. })
        };
        if !planned.steps.iter().any(is_newer) {
            return NewerFiles::None;
        }
        let needs_no_question = |step: &Step| is_newer(step) && step.new_hosts.is_empty();
        if !planned.steps.iter().all(needs_no_question)
            || self.apply(&planned, catalog, build, task).is_err()
        {
            return NewerFiles::Ask;
        }
        *checked = self.check(instance, game, catalog, task);
        NewerFiles::Used(planned.steps.into_iter().map(|step| step.name).collect())
    }

    /// Everything that is checked before a start.
    pub(crate) fn check(
        &self,
        instance: &str,
        game: &Installed,
        catalog: Option<&Catalog>,
        task: Task,
    ) -> Result<Prepared, Vec<Diagnostic>> {
        if let Some(problem) = &game.obstacle {
            // Whatever else is wrong in this folder would not matter.
            return Err(vec![problem.clone()]);
        }
        let instance = Instances::new(&self.home)
            .open(instance)
            .map_err(|p| vec![p])?;
        let program = std::env::current_exe().ok();
        let environment = Environment {
            home: &self.home,
            components: &self.components,
            game: &game.game.folder,
            build: &game.build,
            patchbay: &self.patchbay,
            catalog,
            helper: program.as_deref(),
            without_sandbox: self.without_sandbox,
        };
        let prepared = launch::prepare(&instance, environment, task)?;
        let mut problems = self
            .prepare
            .check(&self.target(&game.build), &prepared.plan);
        if problems.is_empty() {
            return Ok(prepared);
        }
        problems.extend(prepared.remarks);
        Err(problems)
    }

    fn target<'a>(&'a self, build: &'a str) -> Target<'a> {
        let Self {
            home,
            components,
            without_sandbox,
            ..
        } = self;
        Target {
            home,
            components,
            build,
            without_sandbox: *without_sandbox,
        }
    }

    /// Patchbay's own files are in this program, or in the package around it.
    fn bring_components(&self) -> Result<(), Diagnostic> {
        if let Some(archive) = COMPONENTS {
            let is_running = self.platform.is_running();
            return components::unpack(archive, &self.home, VERSION, is_running);
        }
        let program = std::env::current_exe().ok();
        let folder = program
            .as_deref()
            .and_then(Path::parent)
            .unwrap_or(Path::new("."));
        components::bring(folder, &self.home, VERSION, self.platform.is_running())
    }

    /// Checks again and starts the game. The game is analysed first if that is all that is missing.
    /// Also without any mod it starts with Patchbay, because only then a player can get the mods of
    /// a party in the game.
    pub fn play(
        &self,
        instance: &str,
        chosen: Option<&Path>,
        catalog: Option<&Catalog>,
        task: Task,
    ) -> Result<Started, Vec<Diagnostic>> {
        let one = |problem| vec![problem];
        task.step("Checking your mods", 0, None).map_err(one)?;
        // Steam may have updated the game since the last look.
        let game = self.find_game(chosen, task).map_err(one)?;
        self.renew_files(&game);
        let mut checked = self.check(instance, &game, catalog, task);
        if is_not_analysed(&checked)
            && !matches!(&checked, Err(problems) if problems.iter().any(is_obstacle))
        {
            self.analyse(&game, task).map_err(one)?;
            checked = self.check(instance, &game, catalog, task);
        }
        let newer = self.use_newer_files(&mut checked, instance, &game, catalog, task);
        let prepared = checked?;
        task.step("Asking Steam to start the game", 0, None)
            .map_err(one)?;
        let started = self
            .platform
            .start(&prepared, &game.steam, &game.game, &self.home);
        Ok(Started {
            game: started.map_err(one)?,
            newer,
        })
    }

    pub fn play_without_mods(&self) -> Result<(), Diagnostic> {
        self.platform.start_without_mods(&self.platform.steam()?)
    }

    pub fn analyse(&self, game: &Installed, task: Task) -> Result<(), Diagnostic> {
        if self.platform.is_running() {
            return Err(Diagnostic::new(&codes::GAME_RUNNING, "the game is running")
                .help("quit the game, so that Patchbay can start it to look at it"));
        }
        self.prepare
            .prepare(&self.target(&game.build), &game.game.folder, task)
    }

    pub fn install_into(&self, game: &Path) -> Result<(), Diagnostic> {
        self.bring_components()?;
        install::install(game, &self.components.proxy(), &self.home)
    }

    /// Opens the instance used last, or another one if it is gone.
    pub fn library(&self, name: Option<&str>) -> Result<Library, Diagnostic> {
        let all = Instances::new(&self.home);
        let mut names = all.list()?;
        if names.is_empty() {
            all.create(FIRST_INSTANCE)?;
            names.push(FIRST_INSTANCE.to_owned());
        }
        let overview = |name: &String| match all.open(name) {
            Ok(instance) => Overview {
                name: name.clone(),
                mods: instance.installed().len(),
                enabled: instance
                    .installed()
                    .iter()
                    .filter(|locked| locked.enabled)
                    .count(),
                problem: None,
            },
            Err(problem) => Overview {
                name: name.clone(),
                mods: 0,
                enabled: 0,
                problem: Some(problem),
            },
        };
        let instances: Vec<_> = names.iter().map(overview).collect();
        let name = name.filter(|name| names.iter().any(|other| other == name));
        let current = all.open(name.unwrap_or(&names[0]))?;
        let mods = self.installed_mods(&current);
        let stored = Unpacked::all(&self.home.cache()).into_iter();
        let stored = stored.map(|Unpacked { manifest, .. }| (manifest.id, manifest.version));
        let last_start = Session::last_without_mods(&self.home, &current.name);
        let last_start = last_start.as_ref().map(Seen::from);
        Ok(Library {
            instances,
            current,
            mods,
            stored: stored.collect(),
            last_start,
        })
    }

    fn installed_mods(&self, instance: &Instance) -> Vec<InstalledMod> {
        let cache = self.home.cache();
        let mut mods: Vec<_> = instance
            .installed()
            .iter()
            .map(|locked| {
                let unpacked = Unpacked::open(&cache, &locked.sha256).ok().flatten();
                let icon = unpacked.as_ref().map(|u| u.folder.join(&u.manifest.icon));
                let data = instance.data().join(locked.id.as_str());
                InstalledMod {
                    locked: locked.clone(),
                    manifest: unpacked.map(|unpacked| unpacked.manifest),
                    wanted: instance.wanted().get(&locked.id).cloned(),
                    needed_by: Vec::new(),
                    data: data.is_dir().then_some(data),
                    icon,
                }
            })
            .collect();
        for index in 0..mods.len() {
            let id = &mods[index].locked.id;
            let needs = |other: &&InstalledMod| {
                let manifest = other.manifest.as_ref().filter(|_| other.locked.enabled);
                manifest.is_some_and(|manifest| manifest.dependencies.contains_key(id))
            };
            mods[index].needed_by = mods
                .iter()
                .filter(needs)
                .map(|other| other.name().to_owned())
                .collect();
        }
        mods.sort_by_key(|installed| installed.name().to_lowercase());
        mods
    }

    pub fn client(&self, address: &RegistryAddress) -> Result<Client, Diagnostic> {
        let wrong = |problem: String| {
            Diagnostic::new(&codes::REGISTRY_ADDRESS, problem)
                .help("copy the address and the key from the website of the registry")
        };
        let keys = address
            .keys
            .iter()
            .map(|key| key.trim().parse::<PublicKey>())
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| wrong(format!("the key of the registry is wrong: {error}")))?;
        if keys.is_empty() {
            return Err(wrong(
                "the registry needs a key, which proves that its data is real".into(),
            ));
        }
        let source = self.platform.open_registry(&address.location)?;
        Ok(Client::new(
            source,
            keys,
            self.home.registry(&address.location),
        ))
    }

    /// What was received last time, for a quick start and for playing offline.
    pub fn remembered_shop(&self, address: &RegistryAddress) -> Option<Shop> {
        let catalog = self.client(address).ok()?.cached(Timestamp::now())?;
        Shop::load(catalog, Task::quiet()).ok()
    }

    pub fn shop(&self, address: &RegistryAddress, task: Task) -> Result<Shop, Diagnostic> {
        Shop::load(self.client(address)?.refresh(Timestamp::now(), task)?, task)
    }

    pub fn details(
        &self,
        id: &ModId,
        shop: Option<&Shop>,
        installed: Option<&InstalledMod>,
        task: Task,
    ) -> Result<Details, Diagnostic> {
        let mut versions = match shop {
            Some(shop) => shop.catalog.versions(id, task)?.map(|list| list.versions),
            None => None,
        }
        .unwrap_or_default();
        versions.sort_by(|a, b| b.manifest.version.cmp(&a.manifest.version));

        let is_local =
            installed.is_some_and(|m| m.wanted.as_ref().is_some_and(|w| w.local.is_some()));
        let newest = shop
            .and_then(|shop| shop.mods.iter().find(|summary| summary.id == *id))
            .and_then(|summary| {
                versions
                    .iter()
                    .find(|v| v.manifest.version == summary.latest)
            })
            .or(versions.first());
        if let (Some(entry), Some(shop), false) = (newest, shop, is_local) {
            let readme = shop.catalog.readme(&entry.readme, task)?;
            let manifest = entry.manifest.clone();
            return Ok(Details {
                id: id.clone(),
                versions,
                manifest,
                readme,
            });
        }
        let missing = || {
            Diagnostic::new(
                &codes::MOD_NOT_FOUND,
                format!("nothing is known about {id}"),
            )
            .help("connect to the internet and refresh the list of mods")
        };
        let locked = &installed.ok_or_else(missing)?.locked;
        let unpacked = Unpacked::open(&self.home.cache(), &locked.sha256)?.ok_or_else(missing)?;
        let readme = patchbay_core::files::read(&unpacked.folder.join(&unpacked.manifest.readme))?;
        let readme = String::from_utf8_lossy(&readme).into_owned();
        Ok(Details {
            id: id.clone(),
            versions,
            manifest: unpacked.manifest,
            readme,
        })
    }

    /// A new one is only on the disk after a change of it was applied.
    pub fn instance(&self, name: &str, is_new: bool) -> Result<Instance, Diagnostic> {
        let all = Instances::new(&self.home);
        if is_new {
            all.draft(name)
        } else {
            all.open(name)
        }
    }

    pub fn plan(
        &self,
        instance: &Instance,
        changes: &[Change],
        catalog: Option<&Catalog>,
        build: Option<&str>,
        task: Task,
    ) -> Result<Planned, Vec<Diagnostic>> {
        let one = |problem| vec![problem];
        task.step("Working out what changes", 0, None)
            .map_err(one)?;
        let mut planned = instance.plan(changes, self.context(catalog, build), task)?;
        if !self.without_sandbox {
            self.look_into_files(&mut planned, build, task)?;
        }
        Ok(planned)
    }

    /// The registry looked into its mods. A file from elsewhere is not even installed if it reaches
    /// out of the sandbox.
    fn look_into_files(
        &self,
        planned: &mut Planned,
        build: Option<&str>,
        task: Task,
    ) -> Result<(), Vec<Diagnostic>> {
        let cache = self.home.cache();
        let folder =
            |locked: &LockedMod| Some(Unpacked::open(&cache, &locked.sha256).ok()??.folder);
        for index in 0..planned.steps.len() {
            let step = &planned.steps[index];
            if step.trust != Trust::Local || !step.kind.brings_files() {
                continue;
            }
            let (id, name) = (&step.id, step.name.clone());
            task.step(&format!("Looking into {name}"), 0, None)
                .map_err(|problem| vec![problem])?;
            let result = planned.result();
            let others = result
                .installed()
                .iter()
                .filter(|other| other.enabled && other.id != *id);
            let others: Vec<PathBuf> = others.filter_map(folder).collect();
            let found = build
                .zip(result.find(id).and_then(folder))
                .and_then(|(build, subject)| {
                    self.prepare
                        .look_into(&self.target(build), &subject, &others)
                });
            match found {
                Some(problems) if problems.is_empty() => continue,
                Some(problems) => return Err(problems),
                None => {}
            }
            // Mostly because the game was not analysed yet.
            let message = format!(
                "Patchbay could not look into {name} yet. It does so before the game starts, and \
                 does not start a mod that reaches out of the game"
            );
            let note = Diagnostic::new(&codes::LOCAL_MOD, message).severity(Severity::Note);
            planned.notes.push(note);
        }
        Ok(())
    }

    pub fn apply(
        &self,
        planned: &Planned,
        catalog: Option<&Catalog>,
        build: Option<&str>,
        task: Task,
    ) -> Result<(), Diagnostic> {
        planned.apply(self.context(catalog, build), task).map(drop)
    }

    fn context<'a>(&'a self, catalog: Option<&'a Catalog>, build: Option<&'a str>) -> Context<'a> {
        Context {
            home: &self.home,
            catalog,
            patchbay: &self.patchbay,
            build,
        }
    }
}

impl Shop {
    fn load(catalog: Catalog, task: Task) -> Result<Self, Diagnostic> {
        let (mods, games) = (catalog.mods(task)?, catalog.games(task)?);
        let advisories = catalog.advisories(task)?;
        Ok(Self {
            catalog,
            mods,
            games,
            advisories,
        })
    }

    pub fn find(&self, id: &ModId) -> Option<&ModSummary> {
        self.mods.iter().find(|summary| summary.id == *id)
    }

    /// The version an installed mod could be updated to.
    pub fn update_for(&self, installed: &InstalledMod) -> Option<&Version> {
        let is_local = installed
            .wanted
            .as_ref()
            .is_some_and(|wanted| wanted.local.is_some());
        let latest = &self
            .find(&installed.locked.id)
            .filter(|_| !is_local)?
            .latest;
        (*latest > installed.locked.version).then_some(latest)
    }
}

/// Takes the folder without a record of Steam, unless there is one for the same folder. Steam
/// starts the game from the folder it knows, so choosing another one leads nowhere.
fn chosen_game(
    folder: &Path,
    known: Result<Game, Diagnostic>,
) -> Result<(Game, Option<Diagnostic>), Diagnostic> {
    if !folder.join(GAME_EXE).is_file() {
        return Err(Diagnostic::new(
            &codes::GAME_NOT_FOUND,
            format!("there is no {GAME_EXE} in {}", folder.display()),
        )
        .help("choose another folder in the settings, or let Patchbay find the game"));
    }
    let obstacle = match known {
        Ok(game) if is_same_folder(&game.folder, folder) => return Ok((game, None)),
        Ok(game) => {
            let (used, folder) = (game.folder.display(), folder.display());
            let message = format!("Steam starts the game from {used}, not from {folder}");
            let problem = Diagnostic::new(&codes::GAME_NOT_FOUND, message);
            Some(
                problem.help("choose the folder of Steam in the settings, or let Patchbay find it"),
            )
        }
        Err(problem) => Some(problem).filter(|problem| problem.code == &codes::GAME_NOT_FOUND),
    };
    let game = Game {
        folder: folder.to_owned(),
        steam_build: "unknown".to_owned(),
        branch: "unknown".to_owned(),
        ready: true,
    };
    Ok((game, obstacle))
}

/// Steam does not always write a path as Windows does.
fn is_same_folder(a: &Path, b: &Path) -> bool {
    let full = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
    full(a) == full(b)
}

/// Whether nothing happens except what the player just clicked on, so that no question is needed.
/// The same goes for adding a mod that another instance has already, unless something about it would
/// have to be said.
pub fn is_simple(planned: &Planned, id: &ModId) -> bool {
    let is_switch =
        |step: &Step| step.id == *id && matches!(step.kind, StepKind::Enable | StepKind::Disable);
    let is_known = |step: &Step| {
        matches!(step.kind, StepKind::Install(_))
            && step.hosts.is_empty()
            && step.trust != Trust::Local
    };
    let steps = &planned.steps;
    let is_adding = steps.iter().any(|step| step.id == *id && is_known(step));
    steps.iter().all(is_switch)
        || is_adding && planned.download_size == 0 && steps.iter().all(is_known)
}

/// Updating means the newest version, even if an older one was chosen before. A mod that is only
/// here because others need it stays that way.
pub fn update(installed: &InstalledMod, latest: &Version) -> Vec<Change> {
    let id = &installed.locked.id;
    let add = Change::Add {
        id: id.clone(),
        version: newest(latest),
    };
    let add = installed.wanted.is_some().then_some(add);
    add.into_iter()
        .chain([Change::Update(id.clone())])
        .collect()
}

/// Follows all later versions. `*` leaves out previews, so one of those has to be named.
pub fn newest(latest: &Version) -> Requirement {
    if latest.pre.is_empty() {
        return Requirement::any();
    }
    format!(">={latest}")
        .parse()
        .expect("this is how requirements are written")
}
