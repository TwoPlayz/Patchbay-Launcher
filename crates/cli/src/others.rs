//! Mods on this computer that another one builds on. It may use their DLLs, so its check needs them.

use crate::context::Context;
use crate::output::Outcome;
use patchbay_check::Mod;
use patchbay_core::instance::Instances;
use patchbay_core::package::Unpacked;
use patchbay_core::{Manifest, ManifestFile, ModId, Version};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// An installed mod, in whatever instance.
pub struct Other {
    pub id: ModId,
    version: Version,
    sha256: String,
    /// Its source, if it is not from the registry.
    pub local: Option<PathBuf>,
}

/// Every installed mod in its newest version, or the newest one `manifest` accepts. Also those it
/// does not name, because the check can tell then that this was forgotten.
pub fn find(context: &Context, manifest: &Manifest) -> Outcome<Vec<Other>> {
    let instances = Instances::new(&context.home);
    let mut found: BTreeMap<ModId, Other> = BTreeMap::new();
    // One that cannot be read is no reason to refuse a mod.
    for instance in instances
        .list()?
        .iter()
        .filter_map(|name| instances.open(name).ok())
    {
        for locked in instance.installed() {
            let (id, version) = (&locked.id, &locked.version);
            let named = manifest
                .dependencies
                .get(id)
                .or_else(|| manifest.optional.get(id));
            let is_newest = found.get(id).is_none_or(|known| known.version < *version);
            if is_newest && named.is_none_or(|named| named.matches(version)) {
                let local = instance
                    .wanted()
                    .get(id)
                    .and_then(|wanted| wanted.local.clone());
                let (version, sha256) = (version.clone(), locked.sha256.clone());
                found.insert(
                    id.clone(),
                    Other {
                        id: id.clone(),
                        version,
                        sha256,
                        local,
                    },
                );
            }
        }
    }
    Ok(found.into_values().collect())
}

impl Other {
    /// `None` if its files are missing or damaged.
    pub fn read(&self, context: &Context) -> Option<Mod> {
        let folder = Unpacked::open(&context.home.cache(), &self.sha256)
            .ok()??
            .folder;
        Mod::from_folder(ManifestFile::read(&folder).ok()?, &folder).ok()
    }
}
