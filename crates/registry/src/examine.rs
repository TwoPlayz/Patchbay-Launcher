//! Checking packages against every build of the game the registry knows.

use crate::{Repository, refused};
use patchbay_check::{Context, Game, Mod, Platform, check_mod};
use patchbay_core::diagnostic::{Diagnostic, Severity, codes};
use patchbay_core::launch::Components;
use patchbay_core::package::Package;
use patchbay_core::registry::Compatibility;
use patchbay_core::{Manifest, ModId, Requirement, Task};
use patchbay_gameapi::GameApi;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub struct Examiner {
    games: Vec<KnownGame>,
    platform: Platform,
}

struct KnownGame {
    build: String,
    steam_build: String,
    game: Game,
}

/// Gives the package a mod gets that needs another one in some versions, see [`Repository::find`].
pub type Find<'a> = dyn Fn(&ModId, &Requirement) -> Result<Option<PathBuf>, Diagnostic> + 'a;

/// What the registry can say about a package that follows the rules.
pub struct Examined {
    pub package: Package,
    /// By build id.
    pub games: BTreeMap<String, Compatibility>,
    /// Warnings, among them why it does not work with a build.
    pub remarks: Vec<Diagnostic>,
}

impl Examined {
    /// A mod for a build that is gone is fine; one that never worked is not.
    pub fn check_works(self) -> Result<Self, Vec<Diagnostic>> {
        let works = |result: &Compatibility| *result == Compatibility::Works;
        if self.games.is_empty() || self.games.values().any(works) {
            return Ok(self);
        }
        let Manifest { id, version, .. } = &self.package.manifest.manifest;
        let problem = refused(format!(
            "{id} {version} works with no build the registry knows"
        ))
        .help("build the mod again with the current version of the game");
        Err(std::iter::once(problem).chain(self.remarks).collect())
    }
}

impl Examiner {
    pub fn new(repository: &Repository, components: &Components) -> Result<Self, Diagnostic> {
        let game = |build: String| {
            let (info, index) = repository.game(&build)?;
            let api = read_index(&index)?;
            if api.build.id() != build {
                let actual = api.build.id();
                return Err(refused(format!(
                    "games/{build} contains the index of build {actual}"
                )));
            }
            Ok(KnownGame {
                build,
                steam_build: info.steam_build,
                game: Game::new(api)?,
            })
        };
        let games = repository
            .games()?
            .into_iter()
            .map(game)
            .collect::<Result<_, _>>()?;
        Ok(Self {
            games,
            platform: Platform::read(components)?,
        })
    }

    #[cfg(test)]
    pub(crate) fn without_games(platform: Platform) -> Self {
        Self {
            games: Vec::new(),
            platform,
        }
    }

    /// Fails if the package breaks a rule, whatever the game looks like.
    pub fn examine(
        &self,
        file: &Path,
        find: &Find,
        task: Task,
    ) -> Result<Examined, Vec<Diagnostic>> {
        let package = Package::open(file, task)?;
        let manifest = package.manifest.manifest.clone();
        let name = format!("{} {}", manifest.id, manifest.version);
        let (others, missing) = find_others(&manifest, &name, find, task)?;
        let mut examined = Examined {
            games: BTreeMap::new(),
            remarks: Vec::new(),
            package,
        };
        if manifest.code.is_none() {
            return Ok(examined);
        }
        if self.games.is_empty() {
            return Err(vec![
                refused("the registry knows no build of the game, so it cannot check code")
                    .help("add the installed one with `patchbay registry game`"),
            ]);
        }

        let subject = Mod::from_package(&examined.package)?;
        let others: Vec<&Mod> = others.iter().collect();
        let (mut works, mut broken) = (Vec::new(), Vec::new());
        for KnownGame {
            build,
            steam_build,
            game,
        } in &self.games
        {
            let context = Context {
                others: &others,
                ..Context::new(game, &self.platform)
            };
            let checked = check_mod(&subject, &context);
            let (about_game, mut rules): (Vec<_>, Vec<_>) = checked
                .diagnostics
                .into_iter()
                .partition(|p| p.is_error() && is_about_game(p));
            if rules.iter().any(Diagnostic::is_error) {
                for problem in rules
                    .iter_mut()
                    .filter(|p| p.code == &codes::REFERENCE_MISSING)
                {
                    problem.notes.extend(missing.iter().cloned());
                }
                return Err(rules);
            }
            let result = match about_game.first() {
                Some(problem) => Compatibility::Broken {
                    reason: problem.message.clone(),
                },
                None => Compatibility::Works,
            };
            if about_game.is_empty() {
                works.push(build.as_str());
            } else {
                broken.push((format!("{build} (Steam {steam_build})"), about_game));
            }
            examined.games.insert(build.clone(), result);
            // Most of them are the same for every build. Notes are not worth a line for each mod.
            for remark in rules
                .into_iter()
                .filter(|remark| remark.severity == Severity::Warning)
            {
                let remark = remark.note(format!("in {name}"));
                if !examined.remarks.contains(&remark) {
                    examined.remarks.push(remark);
                }
            }
        }
        let works = match works.is_empty() {
            true => "with no other one either".to_owned(),
            false => format!("but with {}", works.join(" and ")),
        };
        for (build, problems) in broken {
            let note = format!("{name} does not work with build {build}, {works}");
            let warnings = problems
                .into_iter()
                .map(|p| p.severity(Severity::Warning).note(&*note));
            examined.remarks.extend(warnings);
        }
        Ok(examined)
    }
}

/// The mods this one builds on: it may use their DLLs. Also returns which of the optional ones are
/// not in the registry.
fn find_others(
    manifest: &Manifest,
    name: &str,
    find: &Find,
    task: Task,
) -> Result<(Vec<Mod>, Vec<String>), Vec<Diagnostic>> {
    let (mut others, mut missing) = (Vec::new(), Vec::new());
    let needed = manifest.dependencies.iter().map(|other| (other, true));
    let optional = manifest.optional.iter().map(|other| (other, false));
    for ((id, requirement), is_needed) in needed.chain(optional) {
        match find(id, requirement).map_err(|problem| vec![problem])? {
            Some(path) => others.push(Mod::from_package(&Package::open(&path, task)?)?),
            None if is_needed => {
                let problem = format!("{name} needs {id} {requirement}, which the registry lacks");
                return Err(vec![refused(problem).help("submit that mod first")]);
            }
            None => missing.push(format!(
                "{id} {requirement} is optional and not in the registry"
            )),
        }
    }
    Ok((others, missing))
}

/// `PB2...` compares with the game, `PB3...` is about patched methods. Both can be right for one
/// build and wrong for the next.
fn is_about_game(problem: &Diagnostic) -> bool {
    let id = problem.code.id;
    (id.starts_with("PB2") && problem.code != &codes::MOD_API_MISSING) || id.starts_with("PB3")
}

pub(crate) fn read_index(content: &[u8]) -> Result<GameApi, Diagnostic> {
    GameApi::from_bytes(content)
        .map_err(|error| refused(format!("the index of the game cannot be used: {error}")))
}
