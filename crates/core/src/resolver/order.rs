//! The order in which mods are loaded.

use crate::diagnostic::{Diagnostic, codes};
use crate::manifest::{Manifest, ModId};
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub struct Ordered {
    pub mods: Vec<OrderedMod>,
    /// Remarks about the order, never errors.
    pub notes: Vec<Diagnostic>,
}

#[derive(Debug, Clone)]
pub struct OrderedMod {
    pub manifest: Manifest,
    /// The mods it may use. All of them come earlier in the list.
    pub uses: Vec<ModId>,
}

/// Every mod after everything it uses. Mods without relation are in alphabetical order, so the
/// same mods always get the same order.
pub fn load_order(manifests: Vec<Manifest>) -> Result<Ordered, Diagnostic> {
    let mut open: BTreeMap<ModId, Manifest> = manifests
        .into_iter()
        .map(|manifest| (manifest.id.clone(), manifest))
        .collect();
    let mut ordered = Ordered {
        mods: Vec::new(),
        notes: Vec::new(),
    };
    while !open.is_empty() {
        let waits_for_needed =
            |manifest: &Manifest| manifest.dependencies.keys().any(|id| open.contains_key(id));
        let waits_for_optional =
            |manifest: &Manifest| manifest.optional.keys().any(|id| open.contains_key(id));
        let ready = open
            .values()
            .find(|manifest| !waits_for_needed(manifest) && !waits_for_optional(manifest));
        // In a circle of optional uses somebody has to go first and do without the others.
        let next = ready.or_else(|| open.values().find(|manifest| !waits_for_needed(manifest)));
        let Some(id) = next.map(|manifest| manifest.id.clone()) else {
            return Err(describe_cycle(&open));
        };
        let manifest = open.remove(&id).expect("it was found in this map");
        for other in manifest.optional.keys().filter_map(|id| open.get(id)) {
            ordered.notes.push(Diagnostic::new(
                &codes::LOAD_ORDER,
                format!(
                    "{} is loaded before {} and cannot use it, because each would like to use the \
                     other",
                    manifest.name, other.name
                ),
            ));
        }
        let loaded = |id: &&ModId| ordered.mods.iter().any(|other| other.manifest.id == **id);
        let uses = manifest.dependencies.keys().chain(manifest.optional.keys());
        let uses = uses.filter(loaded).cloned().collect();
        ordered.mods.push(OrderedMod { manifest, uses });
    }
    Ok(ordered)
}

/// Every mod left waits for another one that is left, so following them ends in a circle.
fn describe_cycle(open: &BTreeMap<ModId, Manifest>) -> Diagnostic {
    let mut path: Vec<&Manifest> = Vec::new();
    let mut current = open.values().next().expect("called with at least one mod");
    let start = loop {
        if let Some(start) = path.iter().position(|manifest| manifest.id == current.id) {
            break start;
        }
        path.push(current);
        let next = current.dependencies.keys().find_map(|id| open.get(id));
        current = next.expect("a mod without open dependency would have been loaded");
    };
    let mut names: Vec<&str> = path[start..].iter().map(|m| m.name.as_str()).collect();
    names.push(names[0]);
    Diagnostic::new(
        &codes::DEPENDENCY_CYCLE,
        format!(
            "these mods need each other in a circle: {}",
            names.join(" → ")
        ),
    )
    .help("the authors have to solve this; until then, remove one of the mods")
}
