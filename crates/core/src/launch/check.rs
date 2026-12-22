//! The last look at an instance before the game starts.

use super::{Components, Environment, Session, delete_old, steam_command, write_launch_files};
use crate::diagnostic::{Diagnostic, Severity, codes};
use crate::files;
use crate::home::Home;
use crate::install;
use crate::instance::{Instance, LockedMod};
use crate::manifest::{Manifest, ModId, Side};
use crate::package::Unpacked;
use crate::registry::{Compatibility, Games};
use crate::resolver::load_order;
use crate::steam::{self, Game, Steam};
use crate::task::Task;
use patchbay_plan::{CodeFile, FORMAT, Helper, ModCode, ModEntry, Mode, OffMod, Plan, Play};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// An instance that can be started now. Do not keep it: files may change.
#[derive(Debug)]
pub struct Prepared {
    pub plan: Plan,
    /// Warnings and notes. They do not prevent the start.
    pub remarks: Vec<Diagnostic>,
    loader: PathBuf,
}

/// Checks everything that could go wrong and can be known beforehand. Returns all problems at once,
/// remarks included, if there is an error among them.
pub fn prepare(
    instance: &Instance,
    environment: Environment,
    task: Task,
) -> Result<Prepared, Vec<Diagnostic>> {
    let Environment {
        home,
        components,
        game,
        build,
        ..
    } = environment;
    let mut problems = components.check();
    if problems.is_empty() {
        problems.extend(install::check(game, &components.proxy(), home));
    }

    let mut unpacked = BTreeMap::new();
    for locked in instance.installed().iter().filter(|locked| locked.enabled) {
        match open(locked, home, task) {
            Ok(found) => drop(unpacked.insert(locked.id.clone(), found)),
            Err(problem) if problem.code == &codes::CANCELLED => return Err(vec![problem]),
            Err(problem) => problems.push(problem),
        }
    }
    let manifests: BTreeMap<&ModId, &Manifest> = unpacked
        .iter()
        .map(|(id, unpacked)| (id, &unpacked.manifest))
        .collect();
    // With missing files everything else would only repeat that they are missing.
    if unpacked.len()
        == instance
            .installed()
            .iter()
            .filter(|locked| locked.enabled)
            .count()
    {
        problems.extend(find_outdated_lock(instance, &manifests));
        problems.extend(find_contradictions(&manifests, environment));
    }
    problems.extend(find_warnings_of_registry(&manifests, environment, task).map_err(|p| vec![p])?);

    // Also without any mod: the menu in the game needs them, and shows how to get what a party has.
    let bindings = home.bindings(build);
    if !bindings.is_file() {
        problems.push(
            Diagnostic::new(
                &codes::BINDINGS_MISSING,
                "the installed version of the game has not been analysed yet",
            )
            .help("click Play in Patchbay, which does it before the game starts"),
        );
    }
    if problems.iter().any(Diagnostic::is_error) {
        return Err(problems);
    }

    let one = |problem| vec![problem];
    let ordered = load_order(
        manifests
            .values()
            .map(|manifest| (*manifest).clone())
            .collect(),
    );
    let ordered = ordered.map_err(one)?;
    problems.extend(ordered.notes);
    let play = Play {
        dotnet: components.dotnet(),
        framework: components
            .framework(environment.without_sandbox)
            .map_err(one)?,
        runtime: pinned(components.runtime()).map_err(one)?,
        shared: shared_code(components, bindings).map_err(one)?,
        session: home.session(&instance.name),
        data: instance.data(),
        mods: ordered
            .mods
            .iter()
            .map(|entry| {
                let id = &entry.manifest.id;
                let party = shared_by_party(id, &manifests);
                let needed_by = needed_by(id, instance, &manifests);
                mod_entry(&unpacked[id], &entry.uses, &party, needed_by)
            })
            .collect(),
        off: off_mods(instance, home),
        helper: environment.helper.map(|program| Helper {
            program: program.to_owned(),
            home: home.folder().to_owned(),
        }),
    };
    let plan = Plan {
        format: FORMAT,
        instance: instance.name.clone(),
        mode: Mode::Play(Box::new(play)),
        log: home.log(&instance.name),
    };
    Ok(Prepared {
        plan,
        remarks: problems,
        loader: components.loader(),
    })
}

impl Prepared {
    /// Writes the plan and starts the game through Steam. Returns at once; follow the session to see
    /// what becomes of it.
    pub fn start(&self, steam: &Steam, game: &Game, home: &Home) -> Result<Session, Diagnostic> {
        if steam::is_running() {
            return Err(
                Diagnostic::new(&codes::GAME_RUNNING, "the game is running already")
                    .help("quit the game first"),
            );
        }
        if !game.ready {
            return Err(Diagnostic::new(
                &codes::GAME_NOT_READY,
                "Steam is still installing or updating the game",
            )
            .help("wait until Steam has finished"));
        }
        self.write(home)?;
        let mut command = steam_command(steam, &self.plan.instance);
        command.spawn().map_err(|error| {
            Diagnostic::new(
                &codes::LAUNCH_FAILED,
                format!("cannot start {}: {error}", steam.exe().display()),
            )
        })?;
        let status = home.session(&self.plan.instance);
        Ok(Session::new(status, &self.plan.log, home.bootstrap_log()))
    }

    /// Writes the files `version.dll` and the loader read, without starting anything.
    pub fn write(&self, home: &Home) -> Result<(), Diagnostic> {
        // Otherwise the last session would be taken for this one.
        let name = &self.plan.instance;
        let old = [
            home.session(name),
            home.request(name),
            home.answer(name),
            home.bootstrap_log(),
        ];
        for old in old.iter().chain([&self.plan.log]) {
            delete_old(old)?;
        }
        write_launch_files(home, &self.loader, &self.plan)
    }
}

fn open(locked: &LockedMod, home: &Home, task: Task) -> Result<Unpacked, Diagnostic> {
    let unpacked = Unpacked::open(&home.cache(), &locked.sha256)?.ok_or_else(|| {
        Diagnostic::new(
            &codes::MOD_DAMAGED,
            format!("the files of {} {} are missing", locked.id, locked.version),
        )
        .help("repair the instance to install the mod again")
    })?;
    unpacked.verify(task)?;
    let Manifest { id, version, .. } = &unpacked.manifest;
    if (id, version) != (&locked.id, &locked.version) {
        return Err(outdated(format!(
            "it names the files of {id} {version} for {}",
            locked.id
        )));
    }
    Ok(unpacked)
}

fn outdated(problem: String) -> Diagnostic {
    Diagnostic::new(
        &codes::LOCK_OUTDATED,
        format!("the instance is not completely installed: {problem}"),
    )
    .help("repair the instance")
}

/// Both files of an instance are always written together. They only differ after an interruption or
/// if somebody edited one.
fn find_outdated_lock(
    instance: &Instance,
    manifests: &BTreeMap<&ModId, &Manifest>,
) -> Vec<Diagnostic> {
    let mut problems = Vec::new();
    let mut needed = BTreeSet::new();
    let mut open: Vec<&ModId> = Vec::new();
    for (id, wanted) in instance.wanted() {
        match manifests.get(id) {
            Some(manifest) if wanted.enabled && !wanted.version.matches(&manifest.version) => {
                let (installed, version) = (&manifest.version, &wanted.version);
                problems.push(outdated(format!(
                    "{id} {installed} does not fit `{version}`"
                )));
            }
            Some(_) if !wanted.enabled => {
                problems.push(outdated(format!(
                    "{id} is disabled, but would still be loaded"
                )));
            }
            None if wanted.enabled => problems.push(outdated(format!("{id} is missing"))),
            _ => {}
        }
        if wanted.enabled {
            open.push(id);
        }
    }
    while let Some(id) = open.pop() {
        let Some(manifest) = manifests.get(id).filter(|_| needed.insert(id)) else {
            continue;
        };
        for (other, requirement) in &manifest.dependencies {
            if !manifests
                .get(other)
                .is_some_and(|found| requirement.matches(&found.version))
            {
                let name = &manifest.name;
                problems.push(outdated(format!("{name} needs {other} {requirement}")));
            }
            open.push(other);
        }
    }
    let extra = manifests
        .keys()
        .find(|id| !needed.contains(*id) && !instance.wanted().contains_key(id));
    problems.extend(extra.map(|id| outdated(format!("{id} is installed, but nothing needs it"))));
    problems
}

/// What the resolver would have refused. It matters after an update of Patchbay.
fn find_contradictions(
    manifests: &BTreeMap<&ModId, &Manifest>,
    environment: Environment,
) -> Vec<Diagnostic> {
    let mut problems = Vec::new();
    for manifest in manifests.values() {
        let Manifest { name, version, .. } = manifest;
        if !manifest.game.patchbay.matches(environment.patchbay) {
            problems.push(
                Diagnostic::new(
                    &codes::PATCHBAY_VERSION,
                    format!(
                        "{name} {version} needs Patchbay {}, but this is {}",
                        manifest.game.patchbay, environment.patchbay
                    ),
                )
                .help(format!("update or disable {name}")),
            );
        }
        for (id, conflict) in &manifest.conflicts {
            let Some(other) = manifests
                .get(id)
                .filter(|m| conflict.version.matches(&m.version))
            else {
                continue;
            };
            let reason = conflict.reason.as_ref().map(|reason| format!(": {reason}"));
            problems.push(
                Diagnostic::new(
                    &codes::MOD_CONFLICT,
                    format!(
                        "{name} does not work together with {}{}",
                        other.name,
                        reason.unwrap_or_default()
                    ),
                )
                .help("disable one of them"),
            );
        }
    }
    problems
}

/// Withdrawn mods and mods that are known not to work with this build. Local mods count too: a file
/// from elsewhere may be the withdrawn version.
fn find_warnings_of_registry(
    manifests: &BTreeMap<&ModId, &Manifest>,
    environment: Environment,
    task: Task,
) -> Result<Vec<Diagnostic>, Diagnostic> {
    if manifests.is_empty() {
        return Ok(Vec::new());
    }
    let unknown = |code, message: &str| {
        Diagnostic::new(code, message)
            .severity(Severity::Warning)
            .help("connect to the internet and refresh the list of mods")
    };
    let nobody_knows = || {
        let message = "whether one of the mods was withdrawn could not be checked";
        vec![unknown(&codes::REGISTRY_UNREACHABLE, message)]
    };
    let Some(catalog) = environment.catalog else {
        return Ok(nobody_knows());
    };
    let (advisories, games) = match (catalog.advisories(task), catalog.games(task)) {
        (Ok(advisories), Ok(games)) => (advisories, games),
        (Err(problem), _) | (_, Err(problem)) => {
            return if problem.code == &codes::CANCELLED {
                Err(problem)
            } else {
                Ok(nobody_knows())
            };
        }
    };
    let mut problems = Vec::new();
    if catalog.is_expired() {
        let message = "the list of withdrawn mods is out of date";
        problems.push(unknown(&codes::REGISTRY_EXPIRED, message));
    }
    for manifest in manifests.values() {
        let Manifest {
            id, name, version, ..
        } = manifest;
        if let Some(advisory) = advisories.find(id, version) {
            problems.push(
                Diagnostic::new(
                    &codes::MOD_REVOKED,
                    format!("{name} {version} was withdrawn: {}", advisory.reason),
                )
                .help(format!("update {name}, or remove it")),
            );
        }
        if let Some(reason) = broken_on(manifest, &games, environment.build) {
            problems.push(
                Diagnostic::new(
                    &codes::MOD_INCOMPATIBLE,
                    format!(
                        "{name} {version} does not work with this version of the game: {reason}"
                    ),
                )
                .help(format!(
                    "update {name}, or disable it until there is an update"
                )),
            );
        }
    }
    Ok(problems)
}

fn broken_on<'a>(manifest: &Manifest, games: &'a Games, build: &str) -> Option<&'a str> {
    match games.checked(&manifest.id, &manifest.version, build)? {
        Compatibility::Broken { reason } => Some(reason),
        Compatibility::Works => None,
    }
}

/// What the code of mods is made for: the mod API and the view of one build of the game.
pub fn shared_code(
    components: &Components,
    bindings: PathBuf,
) -> Result<Vec<CodeFile>, Diagnostic> {
    [components.api(), bindings, components.game_api()]
        .into_iter()
        .map(pinned)
        .collect()
}

fn pinned(path: PathBuf) -> Result<CodeFile, Diagnostic> {
    let sha256 = files::sha256(&files::read(&path)?);
    Ok(CodeFile { path, sha256 })
}

/// A mod with everything it cannot run without.
fn with_dependencies<'a>(
    id: &'a ModId,
    manifests: &BTreeMap<&'a ModId, &'a Manifest>,
) -> BTreeSet<&'a ModId> {
    let mut found = BTreeSet::new();
    let mut open = vec![id];
    while let Some(id) = open.pop() {
        if found.insert(id) {
            open.extend(
                manifests
                    .get(id)
                    .into_iter()
                    .flat_map(|m| m.dependencies.keys()),
            );
        }
    }
    found
}

/// The mods everybody in a party must have in the same version for this one to be active: every
/// lobby mod it is or needs, each with its own dependencies. A library stays active for client mods
/// even if a lobby mod that uses it is switched off.
fn shared_by_party<'a>(
    id: &'a ModId,
    manifests: &BTreeMap<&'a ModId, &'a Manifest>,
) -> BTreeSet<&'a ModId> {
    with_dependencies(id, manifests)
        .into_iter()
        .filter(|id| {
            manifests
                .get(id)
                .is_some_and(|manifest| manifest.side == Side::Lobby)
        })
        .flat_map(|id| with_dependencies(id, manifests))
        .collect()
}

/// Empty if the player asked for the mod.
fn needed_by(
    id: &ModId,
    instance: &Instance,
    manifests: &BTreeMap<&ModId, &Manifest>,
) -> Vec<String> {
    if instance.wanted().contains_key(id) {
        return Vec::new();
    }
    let needing = manifests
        .values()
        .filter(|manifest| manifest.dependencies.contains_key(id));
    needing.map(|manifest| manifest.name.clone()).collect()
}

/// Nobody runs these, so what is missing or damaged is only left out.
fn off_mods(instance: &Instance, home: &Home) -> Vec<OffMod> {
    let cache = home.cache();
    let open = |locked: &LockedMod| Unpacked::open(&cache, &locked.sha256).ok().flatten();
    let off = instance
        .installed()
        .iter()
        .filter(|locked| !locked.enabled)
        .filter_map(open);
    off.map(|unpacked| OffMod {
        id: unpacked.manifest.id.to_string(),
        name: unpacked.manifest.name.clone(),
        version: unpacked.manifest.version.to_string(),
        folder: unpacked.folder.clone(),
        is_lobby: unpacked.manifest.side == Side::Lobby,
    })
    .collect()
}

fn mod_entry(
    unpacked: &Unpacked,
    uses: &[ModId],
    party: &BTreeSet<&ModId>,
    needed_by: Vec<String>,
) -> ModEntry {
    let manifest = &unpacked.manifest;
    // The hashes come from the package, whose own hash is in the lock.
    let file = |name: &String| CodeFile {
        path: native_path(&unpacked.folder, name),
        sha256: unpacked.files[name].clone(),
    };
    ModEntry {
        id: manifest.id.to_string(),
        name: manifest.name.clone(),
        version: manifest.version.to_string(),
        folder: unpacked.folder.clone(),
        code: manifest.code.as_ref().map(|code| ModCode {
            main: file(&code.main),
            libraries: code.libraries.iter().map(file).collect(),
        }),
        uses: uses.iter().map(ModId::to_string).collect(),
        capabilities: Vec::new(),
        hosts: manifest.hosts().to_vec(),
        party: party.iter().map(ToString::to_string).collect(),
        needed_by,
    }
}

/// Paths in packages use `/`, but some .NET functions want `\`.
fn native_path(folder: &Path, name: &str) -> PathBuf {
    name.split('/')
        .fold(folder.to_owned(), |path, part| path.join(part))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    #[test]
    fn a_party_has_to_share_lobby_mods_and_what_they_need() {
        let manifest = |id: &str, side: &str, needs: &[&str]| {
            let needs: String = needs
                .iter()
                .map(|id| format!("\"{id}\" = \"^1\"\n"))
                .collect();
            let text = testing::manifest(id, "1.0.0", &format!("[dependencies]\n{needs}"));
            Manifest::parse(&text.replace("[code]", &format!("side = \"{side}\"\n[code]"))).unwrap()
        };
        let mods = [
            manifest("zoe.base", "client", &[]),
            manifest("ann.notes", "lobby", &["zoe.base"]),
            manifest("ann.skins", "client", &["zoe.base"]),
            manifest("ann.addon", "client", &["ann.notes"]),
        ];
        let manifests: BTreeMap<_, _> = mods.iter().map(|m| (&m.id, m)).collect();
        let party = |index: usize| {
            let party = shared_by_party(&mods[index].id, &manifests);
            party.into_iter().map(ModId::as_str).collect::<Vec<_>>()
        };
        assert_eq!(
            party(0),
            Vec::<&str>::new(),
            "the library itself is always there"
        );
        assert_eq!(party(1), ["ann.notes", "zoe.base"]);
        assert_eq!(party(2), Vec::<&str>::new());
        assert_eq!(
            party(3),
            ["ann.notes", "zoe.base"],
            "useless without the lobby mod it needs"
        );
    }
}
