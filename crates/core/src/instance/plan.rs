//! Changing an instance: first find out what would happen, then do it.

use super::{FILE, Instance, LOCK, LockedMod, Shared, Wanted};
use crate::diagnostic::{Diagnostic, Severity, codes};
use crate::files;
use crate::home::Home;
use crate::internet;
use crate::manifest::{Manifest, ModId, Side};
use crate::package::{Package, PackageSource, Unpacked};
use crate::registry::{AdvisoryList, Catalog, Compatibility, Games, Trust, VersionEntry};
use crate::resolver::{self, Availability, Candidate, Candidates, Request};
use crate::task::Task;
use crate::version::{Requirement, Version};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// From the registry. Replaces the accepted versions if the mod is there already.
    Add {
        id: ModId,
        version: Requirement,
    },
    /// A mod folder or `.patchbay` file on this computer.
    AddLocal(PathBuf),
    Remove(ModId),
    Enable(ModId),
    Disable(ModId),
    /// Newest version that fits, for one mod.
    Update(ModId),
    UpdateAll,
    /// Installs again what is missing or damaged. Changes nothing else.
    Repair,
    /// Adds everything from a shared set of mods.
    Import(Shared),
    /// Local mods stay as they are installed, also if their source has changed since. For a running
    /// game, which cannot use other files of the same mod.
    KeepLocal,
}

/// Everything around the instance that a plan depends on.
#[derive(Clone, Copy)]
pub struct Context<'a> {
    pub home: &'a Home,
    /// Without it, only what is installed already and local mods can be used.
    pub catalog: Option<&'a Catalog>,
    /// Version of the mod API.
    pub patchbay: &'a Version,
    /// Build id of the installed game, to avoid versions known not to work with it.
    pub build: Option<&'a str>,
}

/// What will happen to one mod. Show this before applying.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub id: ModId,
    pub name: String,
    pub kind: StepKind,
    pub trust: Trust,
    /// Who needs it in a party.
    pub side: Side,
    /// The sites it connects to.
    pub hosts: Vec<String>,
    /// Those the version before did not connect to.
    pub new_hosts: Vec<String>,
    /// Names of the mods that need it, if the player did not add it.
    pub needed_by: Vec<String>,
}

impl Step {
    /// Where it connects to, for a player who has to decide. `None` if nothing comes that does.
    pub fn internet(&self) -> Option<String> {
        let mut text = internet::describe(&self.hosts).filter(|_| self.kind.brings_files())?;
        if matches!(self.kind, StepKind::Replace { .. }) && !self.new_hosts.is_empty() {
            text += &format!(" New in this version: {}.", internet::list(&self.new_hosts));
        }
        Some(text)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepKind {
    Install(Version),
    /// The versions are equal if a local mod was built again.
    Replace {
        from: Version,
        to: Version,
    },
    /// The same version again, because its files are missing or damaged.
    Reinstall(Version),
    Remove(Version),
    Enable,
    Disable,
}

impl StepKind {
    /// Whether files come that were not there, which may do something new.
    pub fn brings_files(&self) -> bool {
        matches!(
            self,
            Self::Install(_) | Self::Replace { .. } | Self::Reinstall(_)
        )
    }
}

/// A change that was worked out but not made yet.
#[derive(Debug)]
pub struct Planned {
    pub steps: Vec<Step>,
    /// Remarks that need no decision.
    pub notes: Vec<Diagnostic>,
    /// Bytes to download.
    pub download_size: u64,
    result: Instance,
    downloads: Vec<VersionEntry>,
    damaged: Vec<String>,
    /// Hash of the files the plan is based on.
    basis: String,
}

impl Planned {
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// The instance as it will be.
    pub fn result(&self) -> &Instance {
        &self.result
    }

    /// Downloads and checks everything first, then changes the instance in one go. If anything
    /// fails, the instance stays as it was.
    pub fn apply(&self, context: Context, task: Task) -> Result<Instance, Diagnostic> {
        self.check_basis()?;
        let cache = context.home.cache();
        for sha256 in &self.damaged {
            Unpacked::remove(&cache, sha256)?;
        }
        for entry in &self.downloads {
            let catalog = context.catalog.ok_or_else(|| {
                Diagnostic::new(
                    &codes::REGISTRY_UNREACHABLE,
                    format!("{} has to be downloaded", entry.manifest.name),
                )
            })?;
            catalog.install(entry, &cache, task)?;
        }
        task.check()?;
        self.check_basis()?;
        self.result.save()?;
        Ok(self.result.clone())
    }

    fn check_basis(&self) -> Result<(), Diagnostic> {
        if fingerprint(&self.result.folder) == self.basis {
            return Ok(());
        }
        Err(Diagnostic::new(
            &codes::INSTANCE_CHANGED,
            format!(
                "the instance `{}` was changed in the meantime",
                self.result.name
            ),
        )
        .help("try again"))
    }
}

/// Hash over both files of an instance.
fn fingerprint(folder: &Path) -> String {
    let content = |name: &str| std::fs::read(folder.join(name)).unwrap_or_default();
    let hashes = [FILE, LOCK].map(|name| files::sha256(&content(name)));
    files::sha256(hashes.concat().as_bytes())
}

impl Instance {
    /// Works out the consequences of some changes, made in the given order. Nothing is changed
    /// yet, except that local mods are unpacked into the cache.
    pub fn plan(
        &self,
        changes: &[Change],
        context: Context,
        task: Task,
    ) -> Result<Planned, Vec<Diagnostic>> {
        let one = |problem| vec![problem];
        let basis = fingerprint(&self.folder);
        let mut wanted = self.wanted.clone();
        let mut preferred: BTreeMap<ModId, Version> = self
            .locked
            .iter()
            .map(|locked| (locked.id.clone(), locked.version.clone()))
            .collect();
        let mut sources = Sources::new(self, context, task).map_err(one)?;
        let repair = changes.contains(&Change::Repair);
        sources.keeps_local = changes.contains(&Change::KeepLocal);

        for change in changes {
            match change {
                Change::Add { id, version } => {
                    sources.local.remove(id);
                    let enabled = Wanted {
                        version: version.clone(),
                        enabled: true,
                        local: None,
                    };
                    if wanted
                        .insert(id.clone(), enabled)
                        .is_some_and(|old| old.local.is_some())
                    {
                        preferred.remove(id);
                    }
                }
                Change::AddLocal(path) => {
                    let unpacked = sources.unpack_local(path)?;
                    let entry = Wanted {
                        version: Requirement::any(),
                        enabled: true,
                        local: Some(path.clone()),
                    };
                    wanted.insert(unpacked.manifest.id.clone(), entry);
                }
                Change::Remove(id) => {
                    self.require(&wanted, id).map_err(one)?;
                    wanted.remove(id);
                }
                Change::Enable(id) | Change::Disable(id) => {
                    self.require(&wanted, id).map_err(one)?;
                    let entry = wanted.get_mut(id).expect("just checked");
                    entry.enabled = matches!(change, Change::Enable(_));
                }
                Change::Update(id) => {
                    if self.find(id).is_none() {
                        self.require(&wanted, id).map_err(one)?;
                    }
                    preferred.remove(id);
                }
                Change::UpdateAll => preferred.clear(),
                Change::Repair | Change::KeepLocal => {}
                Change::Import(shared) => {
                    for (id, entry) in &shared.mods {
                        sources.local.remove(id);
                        let (version, enabled) = (entry.version.clone(), entry.enabled);
                        wanted.insert(
                            id.clone(),
                            Wanted {
                                version,
                                enabled,
                                local: None,
                            },
                        );
                    }
                    preferred.extend(shared.versions.clone());
                }
            }
        }
        for (id, entry) in &wanted {
            let Some(path) = &entry.local else { continue };
            if entry.enabled {
                // A local mod has one version, which counts even if it is a pre-release.
                preferred.insert(id.clone(), sources.use_local(id, path)?);
            } else {
                sources.offer_disabled(id);
            }
        }
        // A withdrawn version may stay where it is in use, but it does not come back.
        preferred.retain(|id, version| {
            let in_use = self.find(id).filter(|locked| locked.enabled);
            in_use.is_some_and(|locked| locked.version == *version)
                || sources.advisories.find(id, version).is_none()
        });
        sources.keep = self
            .locked
            .iter()
            .filter(|locked| preferred.get(&locked.id) == Some(&locked.version))
            .map(|locked| locked.id.clone())
            .collect();

        let request = Request {
            wanted: wanted
                .iter()
                .filter(|(_, entry)| entry.enabled)
                .map(|(id, entry)| (id.clone(), entry.version.clone()))
                .collect(),
            locked: preferred,
            patchbay: context.patchbay.clone(),
        };
        sources.check_needs_of_local(&wanted)?;
        let ordered = resolver::resolve(&request, &sources, task).map_err(one)?;
        let manifests: Vec<&Manifest> = ordered.mods.iter().map(|m| &m.manifest).collect();
        check_disabled(&wanted, &manifests).map_err(one)?;

        let mut locked = Vec::new();
        for manifest in &manifests {
            locked.push(sources.lock(manifest)?);
        }
        // Disabled mods keep their files and version, so that enabling them changes nothing else.
        for (id, _) in wanted.iter().filter(|(_, entry)| !entry.enabled) {
            if let Some(old) = self.find(id) {
                locked.push(LockedMod {
                    enabled: false,
                    ..old.clone()
                });
            }
        }

        let mut notes = ordered.notes;
        notes.extend(
            manifests
                .iter()
                .filter_map(|manifest| sources.withdrawal(manifest)),
        );
        let result = Self {
            wanted,
            locked,
            ..self.clone()
        };
        let mut planned = Planned {
            steps: Vec::new(),
            notes,
            download_size: 0,
            result,
            downloads: Vec::new(),
            damaged: Vec::new(),
            basis,
        };
        planned
            .find_downloads(&sources, repair, task)
            .map_err(one)?;
        planned.steps = describe(self, &planned, &sources, &manifests).map_err(one)?;
        Ok(planned)
    }

    fn require(&self, wanted: &BTreeMap<ModId, Wanted>, id: &ModId) -> Result<(), Diagnostic> {
        if wanted.contains_key(id) {
            return Ok(());
        }
        let known = wanted.keys().map(ModId::as_str);
        let problem = Diagnostic::new(
            &codes::MOD_NOT_INSTALLED,
            format!("you did not add `{id}` to the instance `{}`", self.name),
        );
        Err(if self.find(id).is_some() {
            problem.help("it is there because another mod needs it, and goes with that mod")
        } else {
            problem.suggest(id.as_str(), known)
        })
    }
}

/// A mod the player disabled cannot be needed at the same time.
fn check_disabled(
    wanted: &BTreeMap<ModId, Wanted>,
    manifests: &[&Manifest],
) -> Result<(), Diagnostic> {
    let is_disabled = |id: &ModId| wanted.get(id).is_some_and(|entry| !entry.enabled);
    let Some(needed) = manifests.iter().find(|manifest| is_disabled(&manifest.id)) else {
        return Ok(());
    };
    let by = needing(&needed.id, manifests);
    Err(Diagnostic::new(
        &codes::MOD_DISABLED,
        format!(
            "{} is disabled, but {} needs it",
            needed.name,
            by.join(" and ")
        ),
    )
    .help(format!(
        "enable {}, or disable the mods that need it as well",
        needed.name
    )))
}

fn needing(id: &ModId, manifests: &[&Manifest]) -> Vec<String> {
    let needs = manifests
        .iter()
        .filter(|manifest| manifest.dependencies.contains_key(id));
    needs.map(|manifest| manifest.name.clone()).collect()
}

impl Planned {
    /// Which packages are not in the cache, or not intact. Files are only compared for a repair,
    /// because that takes a while; the check before every start finds damage anyway.
    fn find_downloads(
        &mut self,
        sources: &Sources,
        repair: bool,
        task: Task,
    ) -> Result<(), Diagnostic> {
        for locked in &self.result.locked {
            // Nobody needs the files of a mod that is never started.
            if sources
                .advisories
                .find(&locked.id, &locked.version)
                .is_some()
            {
                continue;
            }
            let intact = match Unpacked::open(&sources.context.home.cache(), &locked.sha256) {
                Ok(None) => false,
                Ok(Some(unpacked)) if repair => match unpacked.verify(task) {
                    Err(problem) if problem.code == &codes::MOD_DAMAGED => {
                        self.damaged.push(locked.sha256.clone());
                        false
                    }
                    other => other.map(|()| true)?,
                },
                Ok(Some(_)) => true,
                Err(_) => {
                    self.damaged.push(locked.sha256.clone());
                    false
                }
            };
            if intact {
                continue;
            }
            let entry = sources.entry(&locked.id, &locked.version)?;
            let entry = entry
                .filter(|entry| entry.sha256 == locked.sha256)
                .ok_or_else(|| {
                    Diagnostic::new(
                    &codes::MOD_DAMAGED,
                    format!(
                        "the files of {} {} are missing, and there is no registry to get them from",
                        locked.id, locked.version
                    ),
                )
                .help("connect to the internet, or remove the mod")
                })?;
            self.download_size += entry.size;
            self.downloads.push(entry);
        }
        Ok(())
    }
}

/// Compares the instance before and after.
fn describe(
    before: &Instance,
    planned: &Planned,
    sources: &Sources,
    manifests: &[&Manifest],
) -> Result<Vec<Step>, Diagnostic> {
    let after = &planned.result;
    let mut steps = Vec::new();
    let cached = |locked: &LockedMod| {
        let opened = Unpacked::open(&sources.context.home.cache(), &locked.sha256);
        opened.ok().flatten().map(|unpacked| unpacked.manifest)
    };
    for locked in &after.locked {
        let old = before.find(&locked.id);
        let to = locked.version.clone();
        let is_download = planned
            .downloads
            .iter()
            .any(|entry| entry.sha256 == locked.sha256);
        let kind = match old {
            None => StepKind::Install(to),
            Some(old) if old.sha256 != locked.sha256 => StepKind::Replace {
                from: old.version.clone(),
                to,
            },
            Some(_) if is_download => StepKind::Reinstall(to),
            Some(old) if old.enabled != locked.enabled => {
                if locked.enabled {
                    StepKind::Enable
                } else {
                    StepKind::Disable
                }
            }
            Some(_) => continue,
        };
        let known = manifests.iter().find(|manifest| manifest.id == locked.id);
        let manifest = known
            .map(|manifest| (*manifest).clone())
            .or_else(|| cached(locked));
        let is_wanted = after.wanted.contains_key(&locked.id);
        let hosts = manifest
            .as_ref()
            .map(|manifest| manifest.hosts().to_vec())
            .unwrap_or_default();
        let before = old.and_then(cached);
        let known = before.as_ref().map(Manifest::hosts).unwrap_or_default();
        steps.push(Step {
            new_hosts: hosts
                .iter()
                .filter(|host| !known.contains(host))
                .cloned()
                .collect(),
            hosts,
            side: manifest
                .as_ref()
                .map(|manifest| manifest.side)
                .unwrap_or_default(),
            name: manifest.map_or_else(|| locked.id.to_string(), |manifest| manifest.name),
            kind,
            trust: locked.trust,
            needed_by: if is_wanted {
                Vec::new()
            } else {
                needing(&locked.id, manifests)
            },
            id: locked.id.clone(),
        });
    }
    for old in before
        .locked
        .iter()
        .filter(|old| after.find(&old.id).is_none())
    {
        let manifest = cached(old);
        steps.push(Step {
            id: old.id.clone(),
            side: manifest
                .as_ref()
                .map(|manifest| manifest.side)
                .unwrap_or_default(),
            name: manifest.map_or_else(|| old.id.to_string(), |manifest| manifest.name),
            kind: StepKind::Remove(old.version.clone()),
            trust: old.trust,
            hosts: Vec::new(),
            new_hosts: Vec::new(),
            needed_by: Vec::new(),
        });
    }
    Ok(steps)
}

/// Where the versions of a mod come from: a local folder, the registry, or what is installed.
struct Sources<'a> {
    instance: &'a Instance,
    context: Context<'a>,
    task: Task<'a>,
    advisories: AdvisoryList,
    games: Games,
    local: BTreeMap<ModId, Unpacked>,
    /// See [`Change::KeepLocal`].
    keeps_local: bool,
    /// Installed mods nobody asked to change. The installed version is enough for them if the
    /// registry cannot be reached.
    keep: BTreeSet<ModId>,
    /// Documents of the registry read so far.
    entries: RefCell<BTreeMap<ModId, Vec<VersionEntry>>>,
}

impl<'a> Sources<'a> {
    fn new(
        instance: &'a Instance,
        context: Context<'a>,
        task: Task<'a>,
    ) -> Result<Self, Diagnostic> {
        let (advisories, games) = match context.catalog {
            Some(catalog) => (catalog.advisories(task)?, catalog.games(task)?),
            None => (
                AdvisoryList {
                    format: 1,
                    advisories: Vec::new(),
                },
                Games {
                    format: 1,
                    builds: BTreeMap::new(),
                },
            ),
        };
        let (local, keep, entries) = (BTreeMap::new(), BTreeSet::new(), RefCell::default());
        let keeps_local = false;
        Ok(Self {
            instance,
            context,
            task,
            advisories,
            games,
            local,
            keeps_local,
            keep,
            entries,
        })
    }

    /// Packs a folder like the registry would get it, so that the same rules apply.
    fn unpack_local(&mut self, path: &Path) -> Result<Unpacked, Vec<Diagnostic>> {
        let one = |problem| vec![problem];
        let cache = self.context.home.cache();
        let work = files::WorkFolder::new(&cache).map_err(one)?;
        let package = if path.is_dir() {
            PackageSource::from_folder(path)?.write(&work.path().join("package"), self.task)?
        } else if path.is_file() {
            Package::open(path, self.task)?
        } else {
            return Err(one(Diagnostic::new(
                &codes::LOCAL_MOD,
                format!("there is no mod at {}", path.display()),
            )));
        };
        // A damaged copy from an earlier time must not win over the good source.
        let intact = Unpacked::open(&cache, &package.sha256)
            .is_ok_and(|old| old.is_none_or(|old| old.verify(self.task).is_ok()));
        if !intact {
            Unpacked::remove(&cache, &package.sha256).map_err(one)?;
        }
        let unpacked = package.unpack(&cache, self.task).map_err(one)?;
        self.local
            .insert(unpacked.manifest.id.clone(), unpacked.clone());
        Ok(unpacked)
    }

    /// Reads a local mod again. If its source is gone, the installed copy still works.
    fn use_local(&mut self, id: &ModId, path: &Path) -> Result<Version, Vec<Diagnostic>> {
        if let Some(known) = self.local.get(id) {
            return Ok(known.manifest.version.clone());
        }
        if self.keeps_local || !path.exists() {
            let installed = self.instance.find(id).and_then(|locked| {
                Unpacked::open(&self.context.home.cache(), &locked.sha256)
                    .ok()
                    .flatten()
            });
            if let Some(installed) = installed {
                let version = installed.manifest.version.clone();
                self.local.insert(id.clone(), installed);
                return Ok(version);
            }
        }
        let unpacked = self.unpack_local(path)?;
        if unpacked.manifest.id != *id {
            return Err(vec![
                Diagnostic::new(
                    &codes::LOCAL_MOD,
                    format!(
                        "{} contains {} now, not {id}",
                        path.display(),
                        unpacked.manifest.id
                    ),
                )
                .help("remove the mod from the instance and add it again"),
            ]);
        }
        Ok(unpacked.manifest.version)
    }

    /// Only so that whoever needs it learns that it is there, but switched off.
    fn offer_disabled(&mut self, id: &ModId) {
        let Some(locked) = self.instance.find(id) else {
            return;
        };
        let cached = Unpacked::open(&self.context.home.cache(), &locked.sha256);
        if let Ok(Some(unpacked)) = cached {
            self.local.insert(id.clone(), unpacked);
        }
    }

    /// What a mod from the registry needs is there as well. Nobody saw to that for a file.
    fn check_needs_of_local(
        &self,
        wanted: &BTreeMap<ModId, Wanted>,
    ) -> Result<(), Vec<Diagnostic>> {
        let mut problems = Vec::new();
        let is_used = |id: &ModId| wanted.get(id).is_some_and(|entry| entry.enabled);
        for (_, unpacked) in self.local.iter().filter(|(id, _)| is_used(id)) {
            let Manifest {
                name, dependencies, ..
            } = &unpacked.manifest;
            for id in dependencies.keys() {
                if self
                    .candidates(id)
                    .map_err(|problem| vec![problem])?
                    .is_empty()
                {
                    let message = format!("{name} needs the mod `{id}`, which is not there");
                    let is_being_removed = self.instance.find(id).is_some();
                    problems.push(Diagnostic::new(&codes::NO_SOLUTION, message).help(
                        if is_being_removed {
                            format!("remove {name} first, or switch it off")
                        } else {
                            format!("add the file of `{id}` first, then {name}")
                        },
                    ));
                }
            }
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems)
        }
    }

    fn entries(&self, id: &ModId) -> Result<Vec<VersionEntry>, Diagnostic> {
        if let Some(known) = self.entries.borrow().get(id) {
            return Ok(known.clone());
        }
        let list = match self.context.catalog {
            Some(catalog) => match catalog.versions(id, self.task) {
                Err(problem)
                    if problem.code == &codes::REGISTRY_UNREACHABLE && self.keep.contains(id) =>
                {
                    None
                }
                result => result?,
            },
            None => None,
        };
        let entries = list.map(|list| list.versions).unwrap_or_default();
        self.entries
            .borrow_mut()
            .insert(id.clone(), entries.clone());
        Ok(entries)
    }

    fn entry(&self, id: &ModId, version: &Version) -> Result<Option<VersionEntry>, Diagnostic> {
        if self.local.contains_key(id) {
            return Ok(None);
        }
        Ok(self
            .entries(id)?
            .into_iter()
            .find(|entry| entry.manifest.version == *version))
    }

    fn lock(&self, manifest: &Manifest) -> Result<LockedMod, Vec<Diagnostic>> {
        let entry = self
            .entry(&manifest.id, &manifest.version)
            .map_err(|problem| vec![problem])?;
        let (sha256, trust) = if let Some(local) = self.local.get(&manifest.id) {
            (local.sha256.clone(), Trust::Local)
        } else if let Some(entry) = entry {
            (entry.sha256, entry.trust)
        } else {
            // Only the installed version can come from neither.
            let installed = self
                .instance
                .find(&manifest.id)
                .expect("offered as a candidate");
            (installed.sha256.clone(), installed.trust)
        };
        let (id, version) = (manifest.id.clone(), manifest.version.clone());
        Ok(LockedMod {
            id,
            version,
            sha256,
            trust,
            enabled: true,
        })
    }

    /// The player learns that a mod was withdrawn, although it stays for now.
    fn withdrawal(&self, manifest: &Manifest) -> Option<Diagnostic> {
        let Manifest {
            id, name, version, ..
        } = manifest;
        let reason = &self.advisories.find(id, version)?.reason;
        let message = format!("{name} {version} was withdrawn: {reason}");
        Some(
            Diagnostic::new(&codes::MOD_REVOKED, message)
                .severity(Severity::Warning)
                .note(format!(
                    "{id} stays at {version}, but the game is not started with it"
                ))
                .help(format!(
                    "remove {name}, or disable it until there is another version"
                )),
        )
    }

    fn availability(&self, manifest: &Manifest, entry: Option<&VersionEntry>) -> Availability {
        if let Some(advisory) = self.advisories.find(&manifest.id, &manifest.version) {
            return Availability::Revoked(advisory.reason.clone());
        }
        let Some(entry) = entry else {
            return Availability::Available;
        };
        let build = self.context.build;
        match build.and_then(|build| self.games.compatibility(entry, build)) {
            _ if entry.yanked => Availability::Yanked,
            Some(Compatibility::Broken { reason }) => Availability::Incompatible(reason.clone()),
            _ => Availability::Available,
        }
    }
}

impl Candidates for Sources<'_> {
    fn candidates(&self, id: &ModId) -> Result<Vec<Candidate>, Diagnostic> {
        let candidate = |manifest: Manifest, entry: Option<&VersionEntry>| {
            let availability = self.availability(&manifest, entry);
            Candidate {
                manifest,
                availability,
            }
        };
        if let Some(local) = self.local.get(id) {
            return Ok(vec![candidate(local.manifest.clone(), None)]);
        }
        let entries = self.entries(id)?;
        let mut found: Vec<Candidate> = entries
            .iter()
            .map(|entry| candidate(entry.manifest.clone(), Some(entry)))
            .collect();
        // What is installed stays possible without a registry. A former local mod does not: the
        // player removed it, or asked for the registry's version.
        if let Some(locked) = self
            .instance
            .find(id)
            .filter(|locked| locked.trust != Trust::Local)
            && entries
                .iter()
                .all(|entry| entry.manifest.version != locked.version)
        {
            let cached = Unpacked::open(&self.context.home.cache(), &locked.sha256);
            if let Ok(Some(unpacked)) = cached {
                found.push(candidate(unpacked.manifest, None));
            }
        }
        Ok(found)
    }
}
