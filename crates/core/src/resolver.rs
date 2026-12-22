//! Picks a version of every mod so that all requirements hold, or explains why that is impossible.
//!
//! The search itself is PubGrub, which proves impossibility instead of guessing. What we add is the
//! translation of our rules into its model, and of its proof into sentences.
//!
//! PubGrub only knows "A needs B in this range". Optional mods and conflicts say something about B
//! only *if it is there*. For every mod mentioned that way there is a second, artificial package
//! ([`Package::Presence`]) whose version is either "absent" or the version of the installed mod.

mod explain;
mod order;

pub use order::{Ordered, OrderedMod, load_order};

use crate::diagnostic::{Diagnostic, codes};
use crate::manifest::{Manifest, ModId};
use crate::task::Task;
use crate::version::{Requirement, Version};
use pubgrub::{
    Dependencies, DependencyProvider, PackageResolutionStatistics, PubGrubError, Ranges,
};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ops::Bound;

/// One version of a mod that could be chosen.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub manifest: Manifest,
    pub availability: Availability,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Availability {
    Available,
    /// Withdrawn from new installations by its author; stays where it is locked.
    Yanked,
    /// Known not to work with the installed game; stays where it is locked. With the reason.
    Incompatible(String),
    /// Withdrawn for safety. Stays where it is locked, but only if no other version fits: the other
    /// mods can still be changed then, and the check before the start refuses it. With the reason.
    Revoked(String),
}

/// Where versions come from: the registry, the cache, local folders.
pub trait Candidates {
    /// All versions of a mod in any order; none if it is unknown.
    fn candidates(&self, id: &ModId) -> Result<Vec<Candidate>, Diagnostic>;
}

#[derive(Debug, Clone)]
pub struct Request {
    /// The mods the player asked for.
    pub wanted: BTreeMap<ModId, Requirement>,
    /// Versions in use now. They are kept as long as the requirements allow; leave out a mod to
    /// update it.
    pub locked: BTreeMap<ModId, Version>,
    /// Version of the mod API.
    pub patchbay: Version,
}

/// Finds a version for every wanted mod and everything they need, in load order.
pub fn resolve(
    request: &Request,
    source: &dyn Candidates,
    task: Task,
) -> Result<Ordered, Diagnostic> {
    let mods = collect(request, source, task)?;
    let problem = Problem::new(request, mods);
    let chosen = pubgrub::resolve(&problem, Package::Root, Slot::Absent).map_err(|error| {
        match error {
            PubGrubError::NoSolution(proof) => explain::explain(&problem, &proof),
            // The provider answers from memory and never fails.
            other => Diagnostic::new(&codes::NO_SOLUTION, other.to_string()),
        }
    })?;
    let manifests = chosen
        .into_iter()
        .filter_map(|(package, slot)| match (package, slot) {
            (Package::Mod(id), Slot::Version(version)) => {
                Some(problem.candidate(&id, &version)?.manifest.clone())
            }
            _ => None,
        });
    load_order(manifests.collect())
}

/// Loads every mod that could play a role: what is wanted, what that needs, and so on.
fn collect(
    request: &Request,
    source: &dyn Candidates,
    task: Task,
) -> Result<BTreeMap<ModId, Vec<Candidate>>, Diagnostic> {
    let mut mods = BTreeMap::new();
    let mut open: Vec<ModId> = request.wanted.keys().cloned().collect();
    while let Some(id) = open.pop() {
        if mods.contains_key(&id) {
            continue;
        }
        task.step(
            "Reading the requirements of the mods",
            mods.len() as u64,
            None,
        )?;
        let mut candidates = source.candidates(&id)?;
        if candidates.is_empty() && request.wanted.contains_key(&id) {
            return Err(Diagnostic::new(
                &codes::MOD_NOT_FOUND,
                format!("there is no mod `{id}` in the registry"),
            )
            .help("check the spelling, or refresh the list of mods"));
        }
        candidates.sort_by(|a, b| b.manifest.version.cmp(&a.manifest.version));
        let locked = request.locked.get(&id);
        for Candidate {
            manifest,
            availability,
        } in &candidates
        {
            if !matches!(availability, Availability::Revoked(_))
                || locked == Some(&manifest.version)
            {
                open.extend(manifest.dependencies.keys().cloned());
            }
        }
        mods.insert(id, candidates);
    }
    Ok(mods)
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Package {
    /// The player's wishes.
    Root,
    /// The mod API, which has exactly one version.
    Patchbay,
    Mod(ModId),
    /// Whether, and in which version, a mod is there.
    Presence(ModId),
}

impl fmt::Display for Package {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

/// The artificial version "absent" is below every real one.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Slot {
    Absent,
    Version(Version),
}

impl fmt::Display for Slot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

/// The versions a requirement accepts, never including "absent".
fn accepted(requirement: &Requirement) -> Ranges<Slot> {
    let slot = |bound: &Bound<Version>, open: Bound<Slot>| match bound {
        Bound::Included(version) => Bound::Included(Slot::Version(version.clone())),
        Bound::Excluded(version) => Bound::Excluded(Slot::Version(version.clone())),
        Bound::Unbounded => open,
    };
    requirement
        .range()
        .iter()
        .fold(Ranges::empty(), |all, (start, end)| {
            let start = slot(start, Bound::Excluded(Slot::Absent));
            all.union(&Ranges::from_range_bounds((
                start,
                slot(end, Bound::Unbounded),
            )))
        })
}

struct Problem<'a> {
    request: &'a Request,
    /// Newest first.
    mods: BTreeMap<ModId, Vec<Candidate>>,
    /// Mods that appear in [optional] or [conflicts] of others.
    mentioned: BTreeSet<ModId>,
    /// All requirements for a mod, to find out which pre-releases somebody asks for.
    requirements: BTreeMap<ModId, Vec<Requirement>>,
}

impl<'a> Problem<'a> {
    fn new(request: &'a Request, mods: BTreeMap<ModId, Vec<Candidate>>) -> Self {
        let mut mentioned = BTreeSet::new();
        let mut requirements: BTreeMap<ModId, Vec<Requirement>> = BTreeMap::new();
        let manifests = mods.values().flatten().map(|candidate| &candidate.manifest);
        for manifest in manifests.clone() {
            mentioned.extend(
                manifest
                    .optional
                    .keys()
                    .chain(manifest.conflicts.keys())
                    .cloned(),
            );
        }
        let needs = manifests.flat_map(|manifest| &manifest.dependencies);
        for (id, requirement) in needs.chain(&request.wanted) {
            requirements
                .entry(id.clone())
                .or_default()
                .push(requirement.clone());
        }
        mentioned.retain(|id| mods.contains_key(id));
        Self {
            request,
            mods,
            mentioned,
            requirements,
        }
    }

    fn candidate(&self, id: &ModId, version: &Version) -> Option<&Candidate> {
        self.mods
            .get(id)?
            .iter()
            .find(|candidate| candidate.manifest.version == *version)
    }

    /// Why a version is out of the question, or `None` if it can be chosen.
    fn obstacle(&self, candidate: &Candidate) -> Option<String> {
        let Manifest { id, version, .. } = &candidate.manifest;
        let locked = self.request.locked.get(id) == Some(version);
        match &candidate.availability {
            _ if locked => None,
            Availability::Revoked(reason) => Some(format!("was withdrawn: {reason}")),
            Availability::Yanked => Some("is no longer offered by its author".to_owned()),
            Availability::Incompatible(reason) => Some(format!(
                "does not work with this build of the game: {reason}"
            )),
            Availability::Available => {
                let asked = self.requirements.get(id).into_iter().flatten();
                let hidden = !version.pre.is_empty()
                    && !asked.into_iter().any(|r| r.asks_for_prerelease(version));
                hidden.then(|| "is a pre-release nobody asked for".to_owned())
            }
        }
    }

    /// Versions that can be chosen, best first: the one in use, then from new to old. One that was
    /// withdrawn while it was in use comes last.
    fn usable(&self, id: &ModId) -> Vec<&Version> {
        let mut candidates: Vec<&Candidate> = self
            .mods
            .get(id)
            .into_iter()
            .flatten()
            .filter(|candidate| self.obstacle(candidate).is_none())
            .collect();
        let locked = self.request.locked.get(id);
        candidates.sort_by_key(|candidate| match candidate.availability {
            Availability::Revoked(_) => 2,
            _ if Some(&candidate.manifest.version) == locked => 0,
            _ => 1,
        });
        candidates
            .into_iter()
            .map(|candidate| &candidate.manifest.version)
            .collect()
    }

    fn slots(&self, package: &Package) -> Vec<Slot> {
        let versions = |id| self.usable(id).into_iter().cloned().map(Slot::Version);
        match package {
            Package::Root => vec![Slot::Absent],
            Package::Patchbay => vec![Slot::Version(self.request.patchbay.clone())],
            Package::Mod(id) => versions(id).collect(),
            Package::Presence(id) => std::iter::once(Slot::Absent).chain(versions(id)).collect(),
        }
    }

    fn dependencies(&self, manifest: &Manifest) -> Vec<(Package, Ranges<Slot>)> {
        let mut found = vec![(Package::Patchbay, accepted(&manifest.game.patchbay))];
        for (id, requirement) in &manifest.dependencies {
            found.push((Package::Mod(id.clone()), accepted(requirement)));
        }
        let mentioned = |id: &&ModId| self.mentioned.contains(*id);
        for id in Some(&manifest.id).into_iter().filter(mentioned) {
            let version = Slot::Version(manifest.version.clone());
            found.push((Package::Presence(id.clone()), Ranges::singleton(version)));
        }
        for (id, requirement) in manifest.optional.iter().filter(|(id, _)| mentioned(id)) {
            let range = accepted(requirement).union(&Ranges::singleton(Slot::Absent));
            found.push((Package::Presence(id.clone()), range));
        }
        for (id, conflict) in manifest.conflicts.iter().filter(|(id, _)| mentioned(id)) {
            let range = accepted(&conflict.version).complement();
            found.push((Package::Presence(id.clone()), range));
        }
        found
    }
}

impl DependencyProvider for Problem<'_> {
    type P = Package;
    type V = Slot;
    type VS = Ranges<Slot>;
    type M = String;
    type Err = std::convert::Infallible;
    type Priority = (u8, u32, Reverse<usize>);

    /// The player's own mods first, so that they get the newest versions if there is a choice.
    /// Presence comes last, when it is known which mods are there.
    fn prioritize(
        &self,
        package: &Package,
        range: &Ranges<Slot>,
        statistics: &PackageResolutionStatistics,
    ) -> Self::Priority {
        let rank = match package {
            Package::Root | Package::Patchbay => 3,
            Package::Mod(id) if self.request.wanted.contains_key(id) => 2,
            Package::Mod(_) => 1,
            Package::Presence(_) => 0,
        };
        let choices = self
            .slots(package)
            .iter()
            .filter(|slot| range.contains(*slot))
            .count();
        (rank, statistics.conflict_count(), Reverse(choices))
    }

    fn choose_version(
        &self,
        package: &Package,
        range: &Ranges<Slot>,
    ) -> Result<Option<Slot>, Self::Err> {
        Ok(self
            .slots(package)
            .into_iter()
            .find(|slot| range.contains(slot)))
    }

    fn get_dependencies(
        &self,
        package: &Package,
        version: &Slot,
    ) -> Result<Dependencies<Package, Ranges<Slot>, String>, Self::Err> {
        let found = match (package, version) {
            (Package::Root, _) => {
                let wanted = self.request.wanted.iter();
                wanted
                    .map(|(id, need)| (Package::Mod(id.clone()), accepted(need)))
                    .collect()
            }
            (Package::Mod(id), Slot::Version(version)) => self
                .candidate(id, version)
                .map(|candidate| self.dependencies(&candidate.manifest))
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        Ok(Dependencies::Available(found.into_iter().collect()))
    }
}

#[cfg(test)]
mod tests;
