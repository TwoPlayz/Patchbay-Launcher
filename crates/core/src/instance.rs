//! Instances: named sets of mods with their own settings and saves.
//!
//! `instance.toml` says what the player wants, `patchbay.lock` which exact files that led to. Every
//! change is planned first ([`Instance::plan`]), can be shown, and is then applied as a whole.

mod plan;
mod share;

pub use plan::{Change, Context, Planned, Step, StepKind};
pub use share::{Shared, SharedMod};

use crate::diagnostic::{Diagnostic, codes};
use crate::files::{self, WorkFolder, access_error};
use crate::home::Home;
use crate::launch::Session;
use crate::manifest::{Manifest, ModId};
use crate::package::{Unpacked, is_reserved};
use crate::registry::Trust;
use crate::version::{Requirement, Version};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

const FORMAT: u32 = 1;
const FILE: &str = "instance.toml";
const LOCK: &str = "patchbay.lock";
const DATA: &str = "data";
/// Name of the launch files that start index mode instead of an instance.
pub(crate) const INDEX_NAME: &str = "patchbay-index";

/// Lower-case letters, digits, `-` and `_`: the name is part of file names and of the game's
/// command line. `version.dll` checks the same rule.
pub fn check_name(name: &str) -> Result<(), Diagnostic> {
    let valid = (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_'));
    if !valid {
        Err(Diagnostic::new(
            &codes::INSTANCE_NAME,
            format!("`{name}` cannot be the name of an instance"),
        )
        .help("use 1 to 64 lower-case letters, digits, `-` and `_`"))
    } else if is_reserved(name) || name == INDEX_NAME {
        Err(Diagnostic::new(
            &codes::INSTANCE_NAME,
            format!("the name `{name}` is reserved"),
        )
        .help("choose another name"))
    } else {
        Ok(())
    }
}

/// `instance.toml`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct InstanceFile {
    format: u32,
    #[serde(default)]
    mods: BTreeMap<ModId, Wanted>,
}

/// A mod the player added, in contrast to those that came along because another one needs them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wanted {
    /// Versions the player accepts, normally `*`.
    pub version: Requirement,
    pub enabled: bool,
    /// Folder or `.patchbay` file on this computer to use instead of the registry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local: Option<PathBuf>,
}

/// `patchbay.lock`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LockFile {
    format: u32,
    /// In load order, disabled ones at the end.
    #[serde(default, rename = "mod")]
    mods: Vec<LockedMod>,
}

/// An installed mod in its exact version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LockedMod {
    pub id: ModId,
    pub version: Version,
    /// Of the package. Also the name of its folder in the cache.
    pub sha256: String,
    pub trust: Trust,
    /// Whether it is loaded. Disabled mods stay installed.
    pub enabled: bool,
}

/// All instances of a home folder.
pub struct Instances<'a> {
    home: &'a Home,
}

impl<'a> Instances<'a> {
    pub fn new(home: &'a Home) -> Self {
        Self { home }
    }

    /// Names in alphabetical order.
    pub fn list(&self) -> Result<Vec<String>, Diagnostic> {
        let folder = self.home.instances();
        if !folder.exists() {
            return Ok(Vec::new());
        }
        let entries = fs::read_dir(&folder).map_err(|e| access_error("list", &folder, &e))?;
        let mut names: Vec<String> = entries
            .flatten()
            .filter(|entry| entry.path().join(FILE).is_file())
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| check_name(name).is_ok())
            .collect();
        names.sort();
        Ok(names)
    }

    pub fn create(&self, name: &str) -> Result<Instance, Diagnostic> {
        let instance = self.draft(name)?;
        instance.save()?;
        Ok(instance)
    }

    /// An empty instance that only exists once a change planned for it is applied, so that nothing
    /// is left if the player says no.
    pub fn draft(&self, name: &str) -> Result<Instance, Diagnostic> {
        self.check_free(name)?;
        Ok(Instance {
            name: name.to_owned(),
            folder: self.home.instances().join(name),
            wanted: BTreeMap::new(),
            locked: Vec::new(),
        })
    }

    pub fn open(&self, name: &str) -> Result<Instance, Diagnostic> {
        Instance::read(self.existing(name)?, name)
    }

    pub fn rename(&self, from: &str, to: &str) -> Result<Instance, Diagnostic> {
        let old = self.existing(from)?;
        self.check_free(to)?;
        self.check_closed(from)?;
        let new = self.home.instances().join(to);
        fs::rename(&old, &new).map_err(|error| access_error("rename", &old, &error))?;
        self.delete_launch_files(from);
        self.open(to)
    }

    /// Copies mods, settings and saves.
    pub fn duplicate(&self, from: &str, to: &str) -> Result<Instance, Diagnostic> {
        let old = self.existing(from)?;
        self.check_free(to)?;
        let work = WorkFolder::new(&self.home.instances())?;
        for (path, source) in files::walk(&old)? {
            let target = work.path().join(path);
            files::create_folder(target.parent().unwrap_or(work.path()))?;
            fs::copy(&source, &target).map_err(|error| access_error("copy", &source, &error))?;
        }
        work.move_to(&self.home.instances().join(to))?;
        self.open(to)
    }

    /// Deletes the instance for good, including the settings and saves of its mods. Ask first.
    pub fn delete(&self, name: &str) -> Result<(), Diagnostic> {
        let folder = self.existing(name)?;
        self.check_closed(name)?;
        fs::remove_dir_all(&folder).map_err(|error| access_error("delete", &folder, &error))?;
        self.delete_launch_files(name);
        Ok(())
    }

    /// The unpacked mods some instance uses.
    fn used(&self) -> Result<BTreeSet<String>, Diagnostic> {
        let mut used = BTreeSet::new();
        for name in self.list()? {
            // An instance we cannot read might need anything, so its error stops the cleaning.
            used.extend(
                self.open(&name)?
                    .locked
                    .into_iter()
                    .map(|locked| locked.sha256),
            );
        }
        Ok(used)
    }

    /// Deletes other versions of the mods whose files a change has brought, unless an instance uses
    /// them. Mods that were only removed stay, so that they can be added again without a download.
    pub fn clean_replaced(&self, planned: &Planned) -> Result<(), Diagnostic> {
        let new = planned.steps.iter().filter(|step| step.kind.brings_files());
        let new: BTreeSet<&ModId> = new.map(|step| &step.id).collect();
        if new.is_empty() {
            return Ok(());
        }
        let (used, cache) = (self.used()?, self.home.cache());
        for unpacked in Unpacked::all(&cache) {
            if new.contains(&unpacked.manifest.id) && !used.contains(&unpacked.sha256) {
                Unpacked::remove(&cache, &unpacked.sha256)?;
            }
        }
        Ok(())
    }

    /// Deletes unpacked mods that no instance uses any more. Returns how many.
    pub fn clean_cache(&self) -> Result<usize, Diagnostic> {
        let used = self.used()?;
        let cache = self.home.cache();
        let Ok(entries) = fs::read_dir(&cache) else {
            return Ok(0);
        };
        let mut deleted = 0;
        for name in entries
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
        {
            if files::is_sha256(&name) && !used.contains(&name) {
                Unpacked::remove(&cache, &name)?;
                deleted += 1;
            }
        }
        Ok(deleted)
    }

    fn existing(&self, name: &str) -> Result<PathBuf, Diagnostic> {
        check_name(name)?;
        let folder = self.home.instances().join(name);
        if folder.join(FILE).is_file() {
            return Ok(folder);
        }
        let known = self.list().unwrap_or_default();
        Err(Diagnostic::new(
            &codes::INSTANCE_MISSING,
            format!("there is no instance `{name}`"),
        )
        .suggest(name, known.iter().map(String::as_str)))
    }

    /// The game would go on with half an instance and write its settings into nothing.
    fn check_closed(&self, name: &str) -> Result<(), Diagnostic> {
        if Session::running(self.home, name).is_some() {
            let message = format!("the game is running with `{name}`");
            return Err(Diagnostic::new(&codes::GAME_RUNNING, message).help("close the game first"));
        }
        Ok(())
    }

    fn check_free(&self, name: &str) -> Result<(), Diagnostic> {
        check_name(name)?;
        if self.home.instances().join(name).exists() {
            return Err(Diagnostic::new(
                &codes::INSTANCE_EXISTS,
                format!("there is an instance `{name}` already"),
            )
            .help("choose another name"));
        }
        Ok(())
    }

    /// They are written again at the next start; leftovers would start a missing instance.
    fn delete_launch_files(&self, name: &str) {
        let home = self.home;
        let files = [home.launch_file(name), home.plan(name), home.session(name)];
        for path in files
            .into_iter()
            .chain([home.request(name), home.answer(name)])
        {
            let _ = fs::remove_file(path);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance {
    pub name: String,
    folder: PathBuf,
    wanted: BTreeMap<ModId, Wanted>,
    locked: Vec<LockedMod>,
}

impl Instance {
    fn read(folder: PathBuf, name: &str) -> Result<Self, Diagnostic> {
        let file: InstanceFile = read_toml(&folder.join(FILE))?;
        let lock = folder.join(LOCK);
        let locked = if lock.exists() {
            read_toml::<LockFile>(&lock)?.mods
        } else {
            Vec::new()
        };
        Ok(Self {
            name: name.to_owned(),
            folder,
            wanted: file.mods,
            locked,
        })
    }

    fn save(&self) -> Result<(), Diagnostic> {
        let file = InstanceFile {
            format: FORMAT,
            mods: self.wanted.clone(),
        };
        let lock = LockFile {
            format: FORMAT,
            mods: self.locked.clone(),
        };
        // The lock comes last: if we are interrupted in between, it does not fit, which is noticed
        // before the start and can be repaired.
        files::write_atomic(&self.folder.join(FILE), to_toml(&file).as_bytes())?;
        files::write_atomic(&self.folder.join(LOCK), to_toml(&lock).as_bytes())
    }

    /// Writes this state again, after a change of it turned out to be wrong.
    pub fn restore(&self) -> Result<(), Diagnostic> {
        self.save()
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Settings and saves, one folder per mod.
    pub fn data(&self) -> PathBuf {
        self.folder.join(DATA)
    }

    /// The mods the player added.
    pub fn wanted(&self) -> &BTreeMap<ModId, Wanted> {
        &self.wanted
    }

    /// Everything installed, in load order, disabled mods last.
    pub fn installed(&self) -> &[LockedMod] {
        &self.locked
    }

    /// Whether any mod is on, or should be: one that is missing has to be repaired and not passed over.
    pub fn has_mods_on(&self) -> bool {
        self.wanted.values().any(|entry| entry.enabled)
            || self.locked.iter().any(|locked| locked.enabled)
    }

    pub fn find(&self, id: &ModId) -> Option<&LockedMod> {
        self.locked.iter().find(|locked| locked.id == *id)
    }

    /// The manifest of an installed mod, or `None` if its files are gone.
    pub fn manifest(&self, id: &ModId, home: &Home) -> Result<Option<Manifest>, Diagnostic> {
        let Some(locked) = self.find(id) else {
            return Ok(None);
        };
        Ok(Unpacked::open(&home.cache(), &locked.sha256)?.map(|unpacked| unpacked.manifest))
    }
}

/// Both files have a format number, which is checked before anything else.
fn read_toml<T: DeserializeOwned>(path: &Path) -> Result<T, Diagnostic> {
    #[derive(Deserialize)]
    struct Header {
        format: u32,
    }
    let damaged = |problem: &str| {
        Diagnostic::new(
            &codes::INSTANCE_FILE,
            format!(
                "{} cannot be understood: {}",
                path.display(),
                problem.trim_end()
            ),
        )
    };
    let text = String::from_utf8(files::read(path)?).map_err(|_| damaged("it is not text"))?;
    let header: Header = toml::from_str(&text).map_err(|error| damaged(error.message()))?;
    if header.format != FORMAT {
        return Err(
            damaged(&format!("it has format {}, not {FORMAT}", header.format))
                .help("update Patchbay"),
        );
    }
    toml::from_str(&text).map_err(|error| damaged(error.message()))
}

fn to_toml(value: &impl Serialize) -> String {
    toml::to_string_pretty(value).expect("instance files contain only tables, texts and numbers")
}

#[cfg(test)]
mod tests;
