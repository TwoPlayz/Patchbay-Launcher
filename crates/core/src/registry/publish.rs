//! Maintaining a registry: a folder of files that is uploaded as it is.
//!
//! Changes edit the documents in the folder. Nothing is valid for clients until [`Publisher::sign`]
//! has written a new `root.json`.

use super::*;
use crate::diagnostic::{Diagnostic, codes};
use crate::files;
use crate::package::Package;
use crate::task::Task;
use serde::de::DeserializeOwned;
use std::path::{Path, PathBuf};

pub struct Publisher {
    folder: PathBuf,
}

/// What the registry says about a new version, in addition to its manifest.
#[derive(Debug, Clone)]
pub struct Release {
    pub trust: Trust,
    /// Results of the check by game build id.
    pub games: BTreeMap<String, Compatibility>,
    pub published: Timestamp,
}

impl Publisher {
    /// Starts an empty registry in a folder, normally called `v1`.
    pub fn create(
        folder: &Path,
        name: &str,
        api_url: Option<String>,
        now: Timestamp,
    ) -> Result<Self, Diagnostic> {
        let publisher = Self {
            folder: folder.to_owned(),
        };
        if folder.join(names::REGISTRY).exists() {
            return Err(refuse(format!(
                "{} is a registry already",
                folder.display()
            )));
        }
        let info = RegistryInfo {
            format: FORMAT,
            name: name.to_owned(),
            api_url,
            generated: now,
        };
        publisher.write(names::REGISTRY, &info)?;
        publisher.write(
            names::GAMES,
            &Games {
                format: FORMAT,
                builds: BTreeMap::new(),
            },
        )?;
        let advisories = AdvisoryList {
            format: FORMAT,
            advisories: Vec::new(),
        };
        publisher.write(names::ADVISORIES, &advisories)?;
        files::create_folder(&folder.join("mods"))?;
        Ok(publisher)
    }

    pub fn open(folder: &Path) -> Result<Self, Diagnostic> {
        let publisher = Self {
            folder: folder.to_owned(),
        };
        publisher.read::<RegistryInfo>(names::REGISTRY)?;
        Ok(publisher)
    }

    /// Adds a package. Publishing the same file again changes nothing.
    pub fn publish(
        &self,
        package: &Path,
        release: Release,
        task: Task,
    ) -> Result<VersionEntry, Vec<Diagnostic>> {
        let opened = Package::open(package, task)?;
        self.add(package, &opened, release)
            .map_err(|problem| vec![problem])
    }

    fn add(
        &self,
        path: &Path,
        package: &Package,
        release: Release,
    ) -> Result<VersionEntry, Diagnostic> {
        let manifest = &package.manifest.manifest;
        let location = names::versions(&manifest.id);
        let mut list = if self.folder.join(&location).exists() {
            self.read::<ModVersions>(&location)?
        } else {
            ModVersions {
                format: FORMAT,
                id: manifest.id.clone(),
                versions: Vec::new(),
            }
        };
        let existing = list
            .versions
            .iter()
            .find(|v| v.manifest.version == manifest.version);
        match existing {
            Some(entry) if entry.sha256 == package.sha256 => return Ok(entry.clone()),
            Some(_) => {
                return Err(refuse(format!(
                    "{} {} is published already, with other contents",
                    manifest.id, manifest.version
                ))
                .help("raise the version number"));
            }
            None => {}
        }

        let (icon, readme) = (
            package.read(&manifest.icon)?,
            package.read(&manifest.readme)?,
        );
        let entry = VersionEntry {
            manifest: manifest.clone(),
            sha256: package.sha256.clone(),
            size: package.size,
            url: names::file(&package.sha256),
            icon: files::sha256(&icon),
            readme: files::sha256(&readme),
            published: release.published,
            yanked: false,
            trust: release.trust,
            abilities: Vec::new(),
            games: release.games,
        };
        self.write_bytes(&names::icon(&entry.icon), &icon)?;
        self.write_bytes(&names::readme(&entry.readme), &readme)?;
        self.write_bytes(&entry.url, &files::read(path)?)?;
        list.versions.push(entry.clone());
        self.write(&location, &list)?;
        Ok(entry)
    }

    /// A yanked version is not chosen for new installations. Existing ones keep it.
    pub fn yank(&self, id: &ModId, version: &Version, yanked: bool) -> Result<(), Diagnostic> {
        self.edit_version(id, version, |entry| entry.yanked = yanked)
    }

    pub fn set_trust(&self, id: &ModId, version: &Version, trust: Trust) -> Result<(), Diagnostic> {
        self.edit_version(id, version, |entry| entry.trust = trust)
    }

    fn edit_version(
        &self,
        id: &ModId,
        version: &Version,
        edit: impl FnOnce(&mut VersionEntry),
    ) -> Result<(), Diagnostic> {
        let location = names::versions(id);
        let missing = || {
            Diagnostic::new(
                &codes::MOD_NOT_FOUND,
                format!("the registry has no {id} {version}"),
            )
        };
        if !self.folder.join(&location).exists() {
            return Err(missing());
        }
        let mut list: ModVersions = self.read(&location)?;
        let entry = list
            .versions
            .iter_mut()
            .find(|entry| entry.manifest.version == *version);
        edit(entry.ok_or_else(missing)?);
        self.write(&location, &list)
    }

    /// Versions covered by the advisory are no longer started anywhere.
    pub fn revoke(&self, advisory: Advisory) -> Result<(), Diagnostic> {
        let mut list: AdvisoryList = self.read(names::ADVISORIES)?;
        list.advisories.push(advisory);
        self.write(names::ADVISORIES, &list)
    }

    /// Adds a build of the game with its index, a `.pbapi` file.
    pub fn add_game(
        &self,
        build: &str,
        steam_build: &str,
        version: &str,
        index: &[u8],
    ) -> Result<(), Diagnostic> {
        let mut games: Games = self.read(names::GAMES)?;
        self.write_bytes(&names::index(build), index)?;
        let mods = games
            .builds
            .remove(build)
            .map(|game| game.mods)
            .unwrap_or_default();
        let game = GameBuild {
            steam_build: steam_build.to_owned(),
            version: version.to_owned(),
            index: files::sha256(index),
            mods,
        };
        games.builds.insert(build.to_owned(), game);
        self.write(names::GAMES, &games)
    }

    /// Records a check of a published version against a build of the game.
    pub fn set_compatibility(
        &self,
        build: &str,
        id: &ModId,
        version: &Version,
        result: Compatibility,
    ) -> Result<(), Diagnostic> {
        let mut games: Games = self.read(names::GAMES)?;
        let game = games
            .builds
            .get_mut(build)
            .ok_or_else(|| refuse(format!("the registry has no game build {build}")))?;
        game.mods.insert(format!("{id}@{version}"), result);
        self.write(names::GAMES, &games)
    }

    /// Every mod with all versions, sorted by id.
    pub fn mods(&self) -> Result<Vec<ModVersions>, Diagnostic> {
        files::walk(&self.folder.join("mods"))?
            .into_iter()
            .filter(|(path, _)| path.ends_with(".json"))
            .map(|(path, _)| self.read(&format!("mods/{path}")))
            .collect()
    }

    /// Writes the list of mods and a new signed `root.json`. Sign again before `valid_for` is
    /// over, even without changes: clients refuse expired data.
    pub fn sign(
        &self,
        key: &SecretKey,
        now: Timestamp,
        valid_for: Duration,
    ) -> Result<Root, Diagnostic> {
        let mods = self.mods()?;
        let advisories: AdvisoryList = self.read(names::ADVISORIES)?;
        let summaries = mods
            .iter()
            .filter_map(|list| summarise(list, &advisories))
            .collect();
        self.write(
            names::MODS,
            &ModList {
                format: FORMAT,
                mods: summaries,
            },
        )?;

        let documents = [
            names::REGISTRY,
            names::MODS,
            names::GAMES,
            names::ADVISORIES,
        ];
        let documents = documents.into_iter().map(str::to_owned);
        let mut listed = BTreeMap::new();
        for location in documents.chain(mods.iter().map(|list| names::versions(&list.id))) {
            let content = files::read(&self.folder.join(&location))?;
            let file = FileRef {
                sha256: files::sha256(&content),
                size: content.len() as u64,
            };
            listed.insert(location, file);
        }
        let serial = if self.folder.join(names::ROOT).exists() {
            self.read::<Root>(names::ROOT)?.serial + 1
        } else {
            1
        };
        let root = Root {
            format: FORMAT,
            serial,
            generated: now,
            expires: now.plus(valid_for),
            files: listed,
        };
        let content = to_json(&root);
        self.write_bytes(names::ROOT, &content)?;
        self.write_bytes(names::SIGNATURE, key.sign(&content).as_bytes())?;
        Ok(root)
    }

    fn read<T: DeserializeOwned>(&self, location: &str) -> Result<T, Diagnostic> {
        let path = self.folder.join(location);
        serde_json::from_slice(&files::read(&path)?).map_err(|error| {
            Diagnostic::new(
                &codes::REGISTRY_FORMAT,
                format!("{} cannot be understood: {error}", path.display()),
            )
        })
    }

    fn write(&self, location: &str, value: &impl Serialize) -> Result<(), Diagnostic> {
        self.write_bytes(location, &to_json(value))
    }

    fn write_bytes(&self, location: &str, content: &[u8]) -> Result<(), Diagnostic> {
        files::write_atomic(&self.folder.join(location), content)
    }
}

/// Indented, which gives readable differences in version control.
fn to_json(value: &impl Serialize) -> Vec<u8> {
    serde_json::to_vec_pretty(value).expect("documents are valid JSON")
}

fn refuse(problem: String) -> Diagnostic {
    Diagnostic::new(&codes::REGISTRY_REFUSED, problem)
}

/// The entry for the list of mods, or `None` if no version is offered any more.
fn summarise(list: &ModVersions, advisories: &AdvisoryList) -> Option<ModSummary> {
    let latest = list
        .versions
        .iter()
        .filter(|entry| !entry.yanked)
        .filter(|entry| advisories.find(&list.id, &entry.manifest.version).is_none())
        // A pre-release is only shown if there is nothing else.
        .max_by_key(|entry| {
            let version = &entry.manifest.version;
            (version.pre.is_empty(), version.clone())
        })?;
    let manifest = &latest.manifest;
    Some(ModSummary {
        id: list.id.clone(),
        name: manifest.name.clone(),
        description: manifest.description.clone(),
        authors: manifest.authors.clone(),
        tags: manifest.tags.clone(),
        side: manifest.side,
        latest: manifest.version.clone(),
        icon: latest.icon.clone(),
        trust: latest.trust,
        downloads: None,
        updated: list.versions.iter().map(|entry| entry.published).max()?,
    })
}
