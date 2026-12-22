//! Reading a whole registry like a player's computer would, to find what is missing or wrong.

use patchbay_core::Task;
use patchbay_core::diagnostic::Diagnostic;
use patchbay_core::files::WorkFolder;
use patchbay_core::package::Unpacked;
use patchbay_core::registry::{Client, PublicKey, Timestamp, open_source};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verified {
    pub name: String,
    pub serial: u64,
    pub expires: Timestamp,
    pub mods: usize,
    pub versions: usize,
    pub games: usize,
}

/// `location` is an address or the full path of the folder with `root.json`. Every package is
/// downloaded and unpacked once.
pub fn verify(
    location: &str,
    key: PublicKey,
    now: Timestamp,
    task: Task,
) -> Result<Verified, Vec<Diagnostic>> {
    let one = |problem| vec![problem];
    let work = WorkFolder::new(&std::env::temp_dir()).map_err(one)?;
    let source = open_source(location).map_err(one)?;
    let client = Client::new(source, vec![key], work.path().join("registry"));
    let catalog = client.refresh(now, task).map_err(one)?;

    let mut problems = Vec::new();
    let info = catalog.info(task).map_err(one)?;
    let games = catalog.games(task).map_err(one)?;
    for build in games.builds.keys() {
        problems.extend(catalog.index(build, task).err());
    }
    // The signed list names every document, also of mods that are not offered any more.
    let ids: BTreeSet<_> = catalog
        .root()
        .files
        .keys()
        .filter_map(|path| {
            path.strip_prefix("mods/")?
                .strip_suffix(".json")?
                .parse()
                .ok()
        })
        .collect();
    let mut versions = 0;
    let cache = work.path().join("cache");
    for id in &ids {
        let list = catalog
            .versions(id, task)
            .map_err(one)?
            .map(|list| list.versions);
        for entry in list.unwrap_or_default() {
            versions += 1;
            problems.extend(catalog.icon(&entry.icon, task).err());
            problems.extend(catalog.readme(&entry.readme, task).err());
            let unpacked = catalog.install(&entry, &cache, task).and_then(|unpacked| {
                unpacked.verify(task)?;
                Unpacked::remove(&cache, &entry.sha256)
            });
            problems.extend(unpacked.err());
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(Verified {
        name: info.name,
        serial: catalog.root().serial,
        expires: catalog.root().expires,
        mods: ids.len(),
        versions,
        games: games.builds.len(),
    })
}
