//! Looking inside an installed build of the game: once after every update of it to analyse it, and
//! before every start to see whether the mods fit.

use patchbay_bindgen::generate;
use patchbay_check::{Context, Game, Mod, Platform, check_mod, check_plan, refusal};
use patchbay_core::diagnostic::{Diagnostic, codes};
use patchbay_core::launch::{Components, create_index, shared_code};
use patchbay_core::{Home, ManifestFile, Task, files};
use patchbay_gameapi::GameApi;
use patchbay_plan::{CodeFile, Mode, Plan};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

/// Makes `StageTour.dll`, the C# view of the installed game, and checks mods against it. Mods
/// cannot start before.
pub trait Prepare: Send + Sync {
    /// Writes [`Home::bindings`] for the build. `game` is the folder of the game.
    fn prepare(&self, target: &Target, game: &Path, task: Task) -> Result<(), Diagnostic>;

    /// The same, but only if the game does not have to start for it. Says whether it was done.
    fn renew(&self, target: &Target, task: Task) -> Result<bool, Diagnostic>;

    /// What prevents a start with the mods of a plan, in words for players.
    fn check(&self, target: &Target, plan: &Plan) -> Vec<Diagnostic>;

    /// Why a mod must not be installed, in words for players; empty if nothing is wrong. `None` if
    /// that cannot be found out now. All are folders of mods, `others` those that run with it.
    fn look_into(
        &self,
        target: &Target,
        subject: &Path,
        others: &[PathBuf],
    ) -> Option<Vec<Diagnostic>>;
}

/// What the code of mods has to fit.
#[derive(Clone, Copy)]
pub struct Target<'a> {
    pub home: &'a Home,
    pub components: &'a Components,
    /// The installed game.
    /// [`patchbay_core::steam::BuildHashes::id`]
    pub build: &'a str,
    /// See [`crate::backend::Backend::without_sandbox`].
    pub without_sandbox: bool,
}

/// Starts the game in index mode, then generates the bindings from what it reported.
#[derive(Default)]
pub struct Analyse {
    known: Mutex<Option<Known>>,
}

/// What mods are checked against. Reading it takes seconds, so it is kept.
struct Known {
    /// The bindings and Patchbay's own assemblies it was read from.
    shared: Vec<CodeFile>,
    game: Game,
    platform: Platform,
    /// Results by the folders of the mods. A folder is named after the hash of what is in it.
    results: HashMap<Vec<PathBuf>, Vec<Diagnostic>>,
}

impl Prepare for Analyse {
    fn prepare(&self, target: &Target, game: &Path, task: Task) -> Result<(), Diagnostic> {
        let Target {
            home,
            components,
            build,
            ..
        } = *target;
        let path = home.game_index(build);
        let api = match read_index(&path, build) {
            Ok(api) => api,
            Err(_) => {
                create_index(home, components, game, build, task)?;
                read_index(&path, build)?
            }
        };
        write_bindings(target, &api, task)
    }

    fn renew(&self, target: &Target, task: Task) -> Result<bool, Diagnostic> {
        match read_index(&target.home.game_index(target.build), target.build) {
            Ok(api) => write_bindings(target, &api, task).map(|()| true),
            Err(_) => Ok(false),
        }
    }

    fn check(&self, target: &Target, plan: &Plan) -> Vec<Diagnostic> {
        let Mode::Play(play) = &plan.mode else {
            return Vec::new();
        };
        if play.mods.is_empty() {
            return Vec::new();
        }
        let look = |known: &mut Known| {
            let Known {
                game,
                platform,
                results,
                ..
            } = known;
            let mods = play.mods.iter().map(|entry| entry.folder.clone()).collect();
            let check = || check_plan(plan, game, platform, target.without_sandbox);
            results.entry(mods).or_insert_with(check).clone()
        };
        self.with_known(target, &play.shared, look)
            .unwrap_or_else(|problem| vec![problem])
    }

    fn look_into(
        &self,
        target: &Target,
        subject: &Path,
        others: &[PathBuf],
    ) -> Option<Vec<Diagnostic>> {
        let read = |folder: &Path| Mod::from_folder(ManifestFile::read(folder).ok()?, folder).ok();
        let subject = read(subject)?;
        if subject.dlls.is_empty() {
            return Some(Vec::new());
        }
        let others: Vec<Mod> = others.iter().filter_map(|folder| read(folder)).collect();
        let others: Vec<&Mod> = others.iter().collect();
        let shared = shared_code(target.components, target.home.bindings(target.build)).ok()?;
        let look = |known: &mut Known| {
            let around = Context {
                others: &others,
                ..Context::new(&known.game, &known.platform)
            };
            let manifest = &subject.manifest.manifest;
            let checked = check_mod(&subject, &around);
            refusal(&manifest.name, &manifest.version.to_string(), &checked)
                .into_iter()
                .collect()
        };
        self.with_known(target, &shared, look).ok()
    }
}

impl Analyse {
    fn with_known<T>(
        &self,
        target: &Target,
        shared: &[CodeFile],
        look: impl FnOnce(&mut Known) -> T,
    ) -> Result<T, Diagnostic> {
        let mut place = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        let known = match place.take().filter(|known| known.shared == shared) {
            Some(known) => known,
            None => Known::read(target, shared)?,
        };
        Ok(look(place.insert(known)))
    }
}

impl Known {
    fn read(target: &Target, shared: &[CodeFile]) -> Result<Self, Diagnostic> {
        // Whatever is wrong with the two files, analysing the game writes them again.
        let game = Game::read(target.home, target.build).map_err(|problem| {
            Diagnostic::new(
                &codes::BINDINGS_MISSING,
                "the game has to be analysed again",
            )
            .help("click Play in Patchbay, which does it before the game starts")
            .note(problem.message)
        })?;
        let platform = Platform::read(target.components)?;
        Ok(Self {
            shared: shared.to_vec(),
            game,
            platform,
            results: HashMap::new(),
        })
    }
}

fn write_bindings(target: &Target, api: &GameApi, task: Task) -> Result<(), Diagnostic> {
    task.step("Preparing the game for mods", 0, None)?;
    let bindings = generate(api).map_err(|error| failed(error.to_string()))?;
    task.check()?;
    files::write_atomic(&target.home.bindings(target.build), &bindings.dll)
}

/// An index of another build would make mods call the wrong functions.
fn read_index(path: &Path, build: &str) -> Result<GameApi, Diagnostic> {
    let api = GameApi::read(path).map_err(|error| failed(error.to_string()))?;
    if api.build.id() != build {
        return Err(failed(format!(
            "the game reported build {}, but {build} is installed",
            api.build.id()
        ))
        .help("wait until Steam has finished updating the game, then try again"));
    }
    Ok(api)
}

fn failed(problem: String) -> Diagnostic {
    Diagnostic::new(&codes::INDEX_FAILED, problem)
}
