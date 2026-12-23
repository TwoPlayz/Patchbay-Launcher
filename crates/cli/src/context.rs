//! This computer: the Patchbay folder, the installed game, and what mods are compiled against.

use crate::components;
use crate::output::{Outcome, with_progress};
use patchbay_check::{Game as CheckedGame, Platform};
use patchbay_core::diagnostic::{Diagnostic, codes};
use patchbay_core::files;
use patchbay_core::home::Settings;
use patchbay_core::launch::{self, Components};
use patchbay_core::registry::{Catalog, Client, PublicKey, Timestamp, open_source};
use patchbay_core::steam::{self, GAME_EXE, Game, Steam};
use patchbay_core::{Home, Task, Version};
use patchbay_gameapi::GameApi;
use std::cell::OnceCell;
use std::path::{Path, PathBuf};

/// Of the program and of the mod API, which are released together.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Used if the settings name no registry. A release is built with both, like the launcher.
const REGISTRY: Option<&str> = option_env!("PATCHBAY_REGISTRY");
const REGISTRY_KEY: Option<&str> = option_env!("PATCHBAY_REGISTRY_KEY");

pub struct Context {
    pub home: Home,
    pub components: Components,
    pub patchbay: Version,
    pub settings: Settings,
    game_folder: Option<PathBuf>,
    /// Reading it takes a moment, and one command only looks at one build.
    surroundings: OnceCell<(CheckedGame, Platform)>,
}

pub struct Installed {
    pub game: Game,
    /// [`steam::BuildHashes::id`]
    pub build: String,
}

impl Context {
    pub fn new(home: Option<PathBuf>, game: Option<PathBuf>) -> Outcome<Self> {
        let folder = match home {
            Some(folder) => absolute(&folder)?,
            None => Home::default_folder().ok_or_else(|| {
                Diagnostic::new(
                    &codes::HOME_FOLDER,
                    "Windows does not say where to keep files",
                )
                .help("choose a folder with `--home`")
            })?,
        };
        let home = Home::new(folder)?;
        let settings = Settings::load(&home)?;
        // The launcher has the same choice in its settings.
        let chosen = || settings.other.get("launcher")?.get("game_folder")?.as_str();
        let game_folder = match game {
            Some(folder) => Some(absolute(&folder)?),
            None => chosen().map(PathBuf::from),
        };
        Ok(Self {
            components: Components::new(home.components(VERSION)),
            patchbay: VERSION.parse().expect("cargo accepts only valid versions"),
            home,
            settings,
            game_folder,
            surroundings: OnceCell::new(),
        })
    }

    /// What mods are checked against.
    pub fn surroundings(&self, build: &str) -> Result<&(CheckedGame, Platform), Diagnostic> {
        if let Some(known) = self.surroundings.get() {
            return Ok(known);
        }
        let platform = Platform::read(&self.components)?;
        let game = CheckedGame::read(&self.home, build)?;
        Ok(self.surroundings.get_or_init(|| (game, platform)))
    }

    /// Finds the game and computes which build it is.
    pub fn find_game(&self) -> Outcome<Installed> {
        let known = Steam::find().and_then(|steam| steam.game());
        let game = match &self.game_folder {
            None => known?,
            Some(folder) if !folder.join(GAME_EXE).is_file() => {
                let problem = format!("there is no {GAME_EXE} in {}", folder.display());
                return Err(Diagnostic::new(&codes::GAME_NOT_FOUND, problem).into());
            }
            Some(folder) => known
                .ok()
                .filter(|game| game.folder == *folder)
                .unwrap_or(Game {
                    folder: folder.clone(),
                    steam_build: "unknown".to_owned(),
                    branch: "unknown".to_owned(),
                    ready: true,
                }),
        };
        if !game.ready {
            let problem = "Steam is still installing or updating the game";
            return Err(Diagnostic::new(&codes::GAME_NOT_READY, problem)
                .help("wait until Steam has finished")
                .into());
        }
        let cache = self.home.hash_cache();
        let build = with_progress(|task| steam::hash_build(&game.folder, &cache, task))?.id();
        Ok(Installed { game, build })
    }

    /// Makes sure that Patchbay's own files are in the Patchbay folder, and that they are those that
    /// came with this program. The bindings may be gone afterwards.
    pub fn components(&self) -> Outcome<&Components> {
        components::bring(&program_folder(), &self.home, VERSION, steam::is_running())?;
        Ok(&self.components)
    }

    /// The two DLLs that look at the game. Whoever builds Patchbay from its sources cannot have the
    /// other components yet: they are compiled against the bindings. Cargo puts these two next to
    /// this program.
    pub fn index_components(&self) -> Outcome<Components> {
        let incomplete = match self.components() {
            Ok(components) => return Ok(components.clone()),
            Err(failure) => failure,
        };
        let built = Components::new(program_folder());
        if built.loader().is_file() && built.proxy().is_file() {
            Ok(built)
        } else {
            Err(incomplete)
        }
    }

    /// Files for the projects of mods, delivered together with the components.
    pub fn sdk(&self) -> Outcome<PathBuf> {
        self.components()?;
        let folder = self.home.components(VERSION).join("sdk");
        let missing = [
            "Patchbay.Sdk.props",
            "Patchbay.Sdk.targets",
            "Patchbay.Sdk.Generator.dll",
        ]
        .into_iter()
        .find(|name| !folder.join(name).is_file());
        match missing {
            None => Ok(folder),
            Some(name) => Err(Diagnostic::new(
                &codes::COMPONENTS_MISSING,
                format!("{} is missing", folder.join(name).display()),
            )
            .help("unpack Patchbay-Dev.zip again; making mods needs these files, playing does not")
            .into()),
        }
    }

    /// Whether mods can be compiled and checked against this build.
    pub fn check_bindings(&self, build: &str) -> Result<(), Diagnostic> {
        self.read_index(build)?;
        if self.home.bindings(build).is_file() {
            return Ok(());
        }
        let problem = format!("there are no bindings for build {build} of the game");
        Err(Diagnostic::new(&codes::BINDINGS_MISSING, problem).help("run `patchbay bindings`"))
    }

    /// Creates the C# view of the installed game. The game has to be started for that, unless it
    /// was looked at before.
    pub fn create_bindings(
        &self,
        installed: &Installed,
        components: &Components,
        task: Task,
    ) -> Result<(), Diagnostic> {
        let Installed { game, build } = installed;
        let api = match self.read_index(build) {
            Ok(api) => api,
            Err(_) => {
                if steam::is_running() {
                    return Err(Diagnostic::new(&codes::GAME_RUNNING, "the game is running")
                        .help("quit the game, so that Patchbay can start it to look at it"));
                }
                launch::create_index(&self.home, components, &game.folder, build, task)?;
                self.read_index(build)?
            }
        };
        task.step("Creating bindings", 0, None)?;
        let bindings = patchbay_bindgen::generate(&api)
            .map_err(|error| Diagnostic::new(&codes::INDEX_FAILED, error.to_string()))?;
        files::write_atomic(&self.home.bindings(build), &bindings.dll)
    }

    /// An index of another build would make mods call the wrong functions.
    pub fn read_index(&self, build: &str) -> Result<GameApi, Diagnostic> {
        let path = self.home.game_index(build);
        if !path.is_file() {
            return Err(Diagnostic::new(
                &codes::BINDINGS_MISSING,
                format!("build {build} of the game has not been analysed yet"),
            )
            .help("run `patchbay setup`"));
        }
        let failed = |problem| Diagnostic::new(&codes::INDEX_FAILED, problem);
        let api = GameApi::read(&path).map_err(|error| failed(error.to_string()))?;
        if api.build.id() == build {
            return Ok(api);
        }
        let problem = format!(
            "the game reported build {}, but {build} is installed",
            api.build.id()
        );
        Err(failed(problem).help("wait until Steam has finished updating the game, then try again"))
    }

    pub fn has_registry(&self) -> bool {
        self.settings.registry.is_some() || REGISTRY.zip(REGISTRY_KEY).is_some()
    }

    /// The chosen registry as this computer knows it, or as it is now if `refresh`. `None` if no
    /// registry was chosen.
    pub fn catalog(&self, refresh: bool) -> Outcome<Option<Catalog>> {
        self.catalog_of(&self.settings, refresh)
    }

    pub fn catalog_of(&self, settings: &Settings, refresh: bool) -> Outcome<Option<Catalog>> {
        let (location, keys) = match (&settings.registry, REGISTRY, REGISTRY_KEY) {
            (Some(location), ..) => (location.as_str(), settings.registry_keys.clone()),
            (None, Some(location), Some(keys)) => {
                (location, keys.split(',').map(str::to_owned).collect())
            }
            _ => return Ok(None),
        };
        let keys: Vec<PublicKey> = keys
            .iter()
            .map(|key| key.parse())
            .collect::<Result<_, String>>()
            .map_err(|error| Diagnostic::new(&codes::REGISTRY_ADDRESS, error))?;
        let client = Client::new(open_source(location)?, keys, self.home.registry(location));
        let now = Timestamp::now();
        if !refresh {
            return Ok(client.cached(now));
        }
        match with_progress(|task| client.refresh(now, task)) {
            Ok(catalog) => Ok(Some(catalog)),
            Err(problem) if problem.code == &codes::REGISTRY_UNREACHABLE => {
                match client.cached(now) {
                    Some(catalog) => {
                        eprintln!(
                            "The registry cannot be reached. Using what is known from last time."
                        );
                        Ok(Some(catalog))
                    }
                    None => Err(problem.into()),
                }
            }
            Err(problem) => Err(problem.into()),
        }
    }
}

fn program_folder() -> PathBuf {
    let program = std::env::current_exe().unwrap_or_default();
    program.parent().unwrap_or(&program).to_owned()
}

/// Without `\\?\` in front, which other programs do not understand.
pub fn absolute(path: &Path) -> Outcome<PathBuf> {
    Ok(std::path::absolute(path).map_err(|error| files::access_error("find", path, &error))?)
}
