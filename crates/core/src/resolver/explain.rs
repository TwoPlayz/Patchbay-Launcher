//! Turns PubGrub's proof of impossibility into sentences a player can act on.
//!
//! The proof is a tree whose leaves are facts: "these versions of A need B in this range" and
//! "there is no version of B in this range". The inner nodes combine them and are of no interest to
//! people. So the facts are collected, grouped by what they say, and ordered from what the player
//! asked for to where it breaks.

use super::{Availability, Package, Problem, Slot};
use crate::diagnostic::{Diagnostic, codes};
use crate::manifest::{Manifest, ModId};
use crate::version::Version;
use pubgrub::{DerivationTree, External, Ranges};
use std::collections::{BTreeMap, BTreeSet};

type Proof = DerivationTree<Package, Ranges<Slot>, String>;

/// The versions saying the same, by (who says it, about whom, what).
type Found = BTreeMap<(Option<ModId>, Option<ModId>, String), BTreeSet<Version>>;

/// More lines than this do not help anybody.
const MAX_FACTS: usize = 10;

/// Something said about one mod (or about Patchbay, `None`).
struct Fact {
    /// Who says it; `None` is the player.
    by: Option<ModId>,
    about: Option<ModId>,
    /// "needs Noteskins >=2"
    says: String,
    versions: BTreeSet<Version>,
}

pub fn explain(problem: &Problem, proof: &Proof) -> Diagnostic {
    let explanation = Explanation { problem };
    let facts = explanation.facts(proof);
    let headline = explanation.headline(&facts);
    let mut diagnostic = Diagnostic::new(&codes::NO_SOLUTION, headline);
    for fact in facts.iter().take(MAX_FACTS) {
        diagnostic = diagnostic.note(explanation.sentence(fact));
    }
    if facts.len() > MAX_FACTS {
        diagnostic = diagnostic.note(format!("and {} more requirements", facts.len() - MAX_FACTS));
    }
    diagnostic.help(explanation.advice(&facts))
}

struct Explanation<'a> {
    problem: &'a Problem<'a>,
}

impl Explanation<'_> {
    fn name(&self, id: &ModId) -> String {
        let candidates = self
            .problem
            .mods
            .get(id)
            .and_then(|candidates| candidates.first());
        candidates.map_or_else(|| id.to_string(), |newest| newest.manifest.name.clone())
    }

    fn facts(&self, proof: &Proof) -> Vec<Fact> {
        let mut found = Found::new();
        let mut open = vec![proof];
        while let Some(node) = open.pop() {
            match node {
                DerivationTree::Derived(derived) => {
                    open.extend([&*derived.cause1, &*derived.cause2]);
                }
                DerivationTree::External(External::FromDependencyOf(by, versions, about, _)) => {
                    self.read_dependency(by, versions, about, &mut found);
                }
                DerivationTree::External(_) => {}
            }
        }

        // From the player's wishes outwards: a fact follows once its speaker has been introduced.
        let mut open: Vec<Fact> = found
            .into_iter()
            .map(|((by, about, says), versions)| Fact {
                by,
                about,
                says,
                versions,
            })
            .collect();
        let (mut introduced, mut ordered) = (BTreeSet::from([None]), Vec::new());
        while !open.is_empty() {
            let known = open
                .iter()
                .position(|fact| introduced.contains(&fact.by))
                .unwrap_or(0);
            let fact = open.remove(known);
            introduced.extend([fact.by.clone(), fact.about.clone()]);
            ordered.push(fact);
        }
        ordered
    }

    fn read_dependency(
        &self,
        by: &Package,
        versions: &Ranges<Slot>,
        about: &Package,
        found: &mut Found,
    ) {
        match (by, about) {
            (Package::Root, Package::Mod(about)) => {
                let requirement = &self.problem.request.wanted[about];
                let says = match requirement.to_string().as_str() {
                    "*" => format!("want {}", self.name(about)),
                    text => format!("want {} {text}", self.name(about)),
                };
                found.entry((None, Some(about.clone()), says)).or_default();
            }
            (Package::Mod(by), about) => {
                let candidates = self.problem.mods.get(by).into_iter().flatten();
                for Manifest { version, .. } in candidates.map(|candidate| &candidate.manifest) {
                    let slot = Slot::Version(version.clone());
                    if !versions.contains(&slot) {
                        continue;
                    }
                    let manifest = &self
                        .problem
                        .candidate(by, version)
                        .expect("listed")
                        .manifest;
                    if let Some((about, says)) = self.says(manifest, about) {
                        let key = (Some(by.clone()), about, says);
                        found.entry(key).or_default().insert(version.clone());
                    }
                }
            }
            _ => {}
        }
    }

    fn says(&self, manifest: &Manifest, about: &Package) -> Option<(Option<ModId>, String)> {
        match about {
            Package::Patchbay => Some((None, format!("needs Patchbay {}", manifest.game.patchbay))),
            Package::Mod(id) => {
                let requirement = manifest.dependencies.get(id)?;
                Some((
                    Some(id.clone()),
                    format!("needs {} {requirement}", self.name(id)),
                ))
            }
            Package::Presence(id) => {
                let name = self.name(id);
                let says = if let Some(requirement) = manifest.optional.get(id) {
                    format!("works together with {name} only in {requirement}")
                } else {
                    let conflict = manifest.conflicts.get(id)?;
                    let which = match conflict.version.to_string().as_str() {
                        "*" => name,
                        range => format!("{name} {range}"),
                    };
                    match &conflict.reason {
                        Some(reason) => format!("does not work together with {which} ({reason})"),
                        None => format!("does not work together with {which}"),
                    }
                };
                Some((Some(id.clone()), says))
            }
            Package::Root => None,
        }
    }

    fn advice(&self, facts: &[Fact]) -> &'static str {
        let is_about_patchbay = |fact: &Fact| fact.about.is_none();
        if facts.iter().any(is_about_patchbay)
            && facts
                .iter()
                .all(|fact| fact.by.is_none() || is_about_patchbay(fact))
        {
            return "update Patchbay, or choose a version of the mod that supports this one";
        }
        let mut mods = facts.iter().filter_map(|fact| fact.about.as_ref());
        let unusable = mods.find(|id| self.problem.usable(id).is_empty());
        let newest = unusable.and_then(|id| self.problem.mods.get(id)?.first());
        match newest.map(|candidate| &candidate.availability) {
            Some(Availability::Revoked(_)) => "remove it, and the mods that need it",
            Some(Availability::Yanked) => "ask its author for a new version, or choose another mod",
            Some(Availability::Incompatible(_)) => {
                "wait for an update of it, or disable it until then"
            }
            _ => "remove one of these mods, or ask for another version of it",
        }
    }

    /// "Fancy Highway 1.2.0 needs Noteskins >=2"
    fn sentence(&self, fact: &Fact) -> String {
        let Some(by) = &fact.by else {
            return format!("you {}", fact.says);
        };
        let versions: Vec<&Version> = fact.versions.iter().collect();
        let which = match versions.as_slice() {
            [one] => format!("{one}"),
            [one, other] => format!("{one} and {other}"),
            [first, .., last] => format!("{first} to {last}"),
            [] => String::new(),
        };
        let (verb, rest) = fact.says.split_once(' ').unwrap_or((&fact.says, ""));
        let verb = match verb {
            "does" if versions.len() > 1 => "do",
            _ if versions.len() > 1 => verb.trim_end_matches('s'),
            _ => verb,
        };
        format!("{} {which} {verb} {rest}", self.name(by))
    }

    /// The contradiction in one sentence. Two statements about the same mod are the usual reason;
    /// otherwise a statement asks for something that does not exist.
    fn headline(&self, facts: &[Fact]) -> String {
        // Statements about the mod mentioned last are closest to where it breaks.
        for fact in facts.iter().rev() {
            let Some(about) = &fact.about else {
                return format!(
                    "{}, but this is Patchbay {}",
                    self.sentence(fact),
                    self.problem.request.patchbay
                );
            };
            // A plain wish for any version contradicts nothing.
            let any =
                |fact: &Fact| fact.by.is_none() && !fact.says.contains(['<', '>', '=', '^', '~']);
            let other = facts.iter().find(|other| {
                other.about.as_ref() == Some(about) && other.by != fact.by && !any(other)
            });
            let conflict = fact.says.starts_with("does not work");
            match other {
                Some(other) if !any(fact) => {
                    let (first, second) = (self.sentence(other), self.sentence(fact));
                    return format!("{first}, but {second}");
                }
                None if conflict || fact.says.starts_with("works together") => {
                    return self.sentence(fact);
                }
                None if !any(fact) => {
                    return format!("{}, but {}", self.sentence(fact), self.supply(about));
                }
                _ => {}
            }
        }
        // Nothing contradicts, so something the player wants cannot be had at all.
        let wanted = facts.iter().rev().filter_map(|fact| fact.about.as_ref());
        let missing = wanted
            .into_iter()
            .find(|id| self.problem.usable(id).is_empty());
        missing.map_or_else(
            || "the requirements of these mods contradict each other".to_owned(),
            |id| self.supply(id),
        )
    }

    /// What there is of a mod, and why other versions do not count.
    fn supply(&self, id: &ModId) -> String {
        let candidates = self
            .problem
            .mods
            .get(id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        if candidates.is_empty() {
            return format!("there is no mod `{id}` in the registry");
        }
        let name = self.name(id);
        let hidden = candidates.iter().find_map(|candidate| {
            let obstacle = self.problem.obstacle(candidate)?;
            Some(format!("{name} {} {obstacle}", candidate.manifest.version))
        });
        let mut usable = self.problem.usable(id);
        usable.sort();
        match (usable.as_slice(), hidden) {
            ([], Some(hidden)) => hidden,
            (_, Some(hidden)) => format!("{hidden}, and the others do not fit"),
            ([one], None) => format!("the only version is {one}"),
            (many, None) => {
                let newest = many.last().expect("a mod without obstacles has versions");
                format!("the newest version is {newest}")
            }
        }
    }
}
