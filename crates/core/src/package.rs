//! `.patchbay` files: creating, opening and unpacking them.
//!
//! A package comes from a stranger until every rule here has been checked, so nothing of it is
//! written to disk before that. Its identity is the SHA-256 of the whole file; unpacked packages
//! live in a cache folder of that name and are shared by all instances.

mod rules;
mod zip;

pub use rules::{check_path, is_managed_dll, is_reserved};

use crate::diagnostic::{Diagnostic, codes};
use crate::files::{self, WorkFolder, access_error};
use crate::manifest::{self, Manifest, ManifestFile};
use crate::task::Task;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Limit for the package file and for everything in it.
pub const MAX_UNPACKED: u64 = 512 << 20;
pub const MAX_FILES: usize = 10_000;
pub const EXTENSION: &str = "patchbay";

const MANIFEST_JSON: &str = "manifest.json";
const FORMAT: u32 = 1;

/// `manifest.json`: the manifest in canonical form and the hash of every other file.
#[derive(Serialize, Deserialize)]
struct Contents {
    format: u32,
    manifest: Manifest,
    files: BTreeMap<String, String>,
}

impl Contents {
    fn to_json(&self) -> String {
        serde_json::to_string(self).expect("a manifest is always valid JSON")
    }
}

/// The files that will become a package.
pub struct PackageSource {
    pub manifest: ManifestFile,
    /// Path in the package to the file on disk.
    files: BTreeMap<String, PathBuf>,
}

impl PackageSource {
    /// Takes `patchbay.toml` and everything else in a folder, except names that start with a dot.
    pub fn from_folder(folder: &Path) -> Result<Self, Vec<Diagnostic>> {
        let mut source = Self::new(ManifestFile::read(folder)?);
        source
            .add_folder("", folder)
            .map_err(|problem| vec![problem])?;
        Ok(source)
    }

    /// Starts with nothing but the manifest. Add the files it names, and content.
    pub fn new(manifest: ManifestFile) -> Self {
        Self {
            manifest,
            files: BTreeMap::new(),
        }
    }

    /// `path` is where the file will be in the package.
    pub fn add_file(&mut self, path: impl Into<String>, file: impl Into<PathBuf>) {
        let path = path.into();
        if path != manifest::FILE_NAME && path != MANIFEST_JSON {
            self.files.insert(path, file.into());
        }
    }

    /// Adds a folder with all its files. `prefix` is empty or ends with `/`.
    pub fn add_folder(&mut self, prefix: &str, folder: &Path) -> Result<(), Diagnostic> {
        for (path, file) in files::walk(folder)? {
            if !path.split('/').any(|part| part.starts_with('.')) {
                self.add_file(format!("{prefix}{path}"), file);
            }
        }
        Ok(())
    }

    /// Checks everything and writes the package. The same files always give the same bytes.
    pub fn write(&self, output: &Path, task: Task) -> Result<Package, Vec<Diagnostic>> {
        let one = |problem| vec![problem];
        let mut sizes = Vec::new();
        for (path, file) in &self.files {
            let size = file
                .metadata()
                .map_err(|error| one(access_error("read", file, &error)))?;
            sizes.push((path.as_str(), size.len()));
        }
        let mut problems = rules::check_list(sizes.iter().copied());
        let names = self.files.keys().map(String::as_str);
        problems.extend(rules::check_named_files(&self.manifest, names));
        if !problems.is_empty() {
            return Err(problems);
        }

        let folder = output.parent().filter(|path| !path.as_os_str().is_empty());
        let folder = folder.unwrap_or(Path::new("."));
        let work = WorkFolder::new(folder).map_err(one)?;
        let partial = work.path().join("package");
        let fail = |error| one(access_error("write", &partial, &error));
        let file = File::create(&partial).map_err(fail)?;
        let mut zip = zip::Writer::new(BufWriter::new(file));
        let mut hashes = BTreeMap::new();
        let toml = self.manifest.source.text.as_deref().unwrap_or_default();
        hashes.insert(
            manifest::FILE_NAME.to_owned(),
            files::sha256(toml.as_bytes()),
        );
        zip.add(manifest::FILE_NAME, toml.as_bytes())
            .map_err(fail)?;
        for (index, (path, file)) in self.files.iter().enumerate() {
            let step = task.step("Packing", index as u64, Some(self.files.len() as u64));
            step.map_err(one)?;
            let content = files::read(file).map_err(one)?;
            problems.extend(rules::check_file(&self.manifest, path, &content));
            hashes.insert(path.clone(), files::sha256(&content));
            zip.add(path, &content).map_err(fail)?;
        }
        if !problems.is_empty() {
            return Err(problems);
        }
        let contents = Contents {
            format: FORMAT,
            manifest: self.manifest.manifest.clone(),
            files: hashes,
        };
        zip.add(MANIFEST_JSON, contents.to_json().as_bytes())
            .map_err(fail)?;
        zip.finish().and_then(|mut out| out.flush()).map_err(fail)?;

        // Read it back with the same eyes as the player's computer before calling it a package.
        Package::open(&partial, task)?;
        std::fs::rename(&partial, output)
            .map_err(|error| one(access_error("write", output, &error)))?;
        Package::open(output, task)
    }
}

/// What nobody puts into a package by mistake, as ends of the sentence "the file ...". Works for files that
/// break the rules, too, as long as their list can be read.
pub fn signs_of_harm(path: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let Ok(mut file) = open_exclusively(path) else {
        return found;
    };
    let Ok(entries) = zip::read_entries(&mut file, MAX_FILES) else {
        return found;
    };
    let total: u64 = entries.iter().map(|entry| entry.size).sum();
    for entry in &entries {
        if rules::climbs_out(&entry.name) {
            found.push(format!(
                "tries to write outside of its folder with `{}`",
                entry.name
            ));
        }
        let hides = |file: &mut File| {
            let content = zip::read_file(file, entry);
            content.is_ok_and(|content| rules::is_hidden_program(&entry.name, &content))
        };
        if total <= MAX_UNPACKED && hides(&mut file) {
            found.push(format!("hides a program as `{}`", entry.name));
        }
    }
    found
}

/// An opened package that has passed every check. Its file stays open, so that what was checked is
/// what gets unpacked.
pub struct Package {
    pub manifest: ManifestFile,
    /// Path to SHA-256 of every file except `manifest.json`.
    pub files: BTreeMap<String, String>,
    pub sha256: String,
    /// Size of the package file.
    pub size: u64,
    pub unpacked_size: u64,
    archive: Mutex<Archive>,
}

struct Archive {
    file: File,
    entries: Vec<zip::Entry>,
}

impl Package {
    pub fn open(path: &Path, task: Task) -> Result<Self, Vec<Diagnostic>> {
        let one = |problem| vec![problem];
        let damaged = |problem: String| {
            one(Diagnostic::new(
                &codes::PACKAGE_DAMAGED,
                format!("{} is not a usable package: {problem}", path.display()),
            ))
        };
        let mut file =
            open_exclusively(path).map_err(|error| one(access_error("open", path, &error)))?;
        let size = file
            .metadata()
            .map_err(|error| damaged(error.to_string()))?
            .len();
        if size > MAX_UNPACKED {
            return Err(one(Diagnostic::new(
                &codes::PACKAGE_TOO_LARGE,
                format!("{} has {} MiB", path.display(), size >> 20),
            )));
        }
        let mut hash = <sha2::Sha256 as sha2::Digest>::new();
        let fail = |error| access_error("read", path, &error);
        let what = "Checking the package";
        files::copy(
            &mut file,
            &mut hash,
            |done| task.step(what, done, Some(size)),
            fail,
        )
        .map_err(one)?;
        let sha256 = files::hex(&sha2::Digest::finalize(hash));

        let entries =
            zip::read_entries(&mut file, MAX_FILES).map_err(|error| damaged(error.to_string()))?;
        let mut problems = rules::check_list(entries.iter().map(|e| (e.name.as_str(), e.size)));
        for entry in entries.iter().filter(|entry| entry.special) {
            problems.push(Diagnostic::new(
                &codes::PACKAGE_LINK,
                format!("`{}` is a link or folder instead of a file", entry.name),
            ));
        }
        if !problems.is_empty() {
            return Err(problems);
        }

        let mut read = |name: &str| {
            let entry = entries.iter().find(|entry| entry.name == name);
            let entry = entry.ok_or_else(|| damaged(format!("it contains no {name}")))?;
            zip::read_file(&mut file, entry).map_err(|error| damaged(error.to_string()))
        };
        let toml = String::from_utf8(read(manifest::FILE_NAME)?)
            .map_err(|_| damaged(format!("{} is not UTF-8 text", manifest::FILE_NAME)))?;
        let manifest = ManifestFile::parse(&toml, manifest::FILE_NAME)?;
        let mut problems =
            rules::check_named_files(&manifest, entries.iter().map(|entry| entry.name.as_str()));
        let (mut hashes, mut unpacked_size) = (BTreeMap::new(), 0);
        for entry in &entries {
            task.check().map_err(one)?;
            unpacked_size += entry.size;
            if entry.name != MANIFEST_JSON {
                let content = read(&entry.name)?;
                problems.extend(rules::check_file(&manifest, &entry.name, &content));
                hashes.insert(entry.name.clone(), files::sha256(&content));
            }
        }
        if !problems.is_empty() {
            return Err(problems);
        }
        // There is only one valid text, so there is no need to compare piece by piece.
        let contents = Contents {
            format: FORMAT,
            manifest: manifest.manifest.clone(),
            files: hashes,
        };
        if read(MANIFEST_JSON)? != contents.to_json().as_bytes() {
            return Err(one(Diagnostic::new(
                &codes::PACKAGE_CONTENTS,
                format!("{} was changed after it was packed", path.display()),
            )
            .help("download it again, or pack the mod again")));
        }
        Ok(Self {
            manifest,
            files: contents.files,
            sha256,
            size,
            unpacked_size,
            archive: Mutex::new(Archive { file, entries }),
        })
    }

    /// Contents of one file.
    pub fn read(&self, path: &str) -> Result<Vec<u8>, Diagnostic> {
        let mut archive = self
            .archive
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Archive { file, entries } = &mut *archive;
        let entry = entries
            .iter()
            .find(|entry| entry.name == path)
            .ok_or_else(|| {
                Diagnostic::new(
                    &codes::PACKAGE_MISSING_FILE,
                    format!("the package contains no file `{path}`"),
                )
            })?;
        zip::read_file(file, entry).map_err(|error| {
            Diagnostic::new(
                &codes::PACKAGE_DAMAGED,
                format!("cannot unpack `{path}`: {error}"),
            )
        })
    }

    /// Unpacks into `<cache>\<sha256>`, or returns what is there already.
    pub fn unpack(&self, cache: &Path, task: Task) -> Result<Unpacked, Diagnostic> {
        if let Some(unpacked) = Unpacked::open(cache, &self.sha256)? {
            return Ok(unpacked);
        }
        let work = WorkFolder::new(cache)?;
        let names = self.files.keys().map(String::as_str).chain([MANIFEST_JSON]);
        for (index, name) in names.enumerate() {
            let total = self.files.len() as u64 + 1;
            task.step("Unpacking", index as u64, Some(total))?;
            let target = work.path().join(name);
            if let Some(folder) = target.parent() {
                files::create_folder(folder)?;
            }
            // `create_new` turns any two names that still collide into an error.
            File::create_new(&target)
                .and_then(|mut file| {
                    file.write_all(&self.read(name).map_err(std::io::Error::other)?)
                })
                .map_err(|error| access_error("write", &target, &error))?;
        }
        work.move_to(&cache.join(&self.sha256))?;
        Unpacked::open(cache, &self.sha256)?.ok_or_else(|| {
            Diagnostic::new(
                &codes::MOD_DAMAGED,
                "the unpacked mod disappeared immediately",
            )
            .help("check whether a virus scanner removed it")
        })
    }
}

/// Keeps other programs from changing the file while it is open.
fn open_exclusively(path: &Path) -> std::io::Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        const FILE_SHARE_DELETE: u32 = 4;
        options.share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE);
    }
    options.open(path)
}

/// A package in the cache.
#[derive(Debug, Clone)]
pub struct Unpacked {
    pub folder: PathBuf,
    /// Of the package it came from.
    pub sha256: String,
    pub manifest: Manifest,
    /// Path to SHA-256 of every file except `manifest.json`.
    pub files: BTreeMap<String, String>,
}

impl Unpacked {
    /// `None` if this package is not in the cache.
    pub fn open(cache: &Path, sha256: &str) -> Result<Option<Self>, Diagnostic> {
        let folder = cache.join(sha256);
        if !files::is_sha256(sha256) || !folder.is_dir() {
            return Ok(None);
        }
        let list = folder.join(MANIFEST_JSON);
        let contents = std::fs::read(&list)
            .ok()
            .and_then(|text| serde_json::from_slice::<Contents>(&text).ok())
            .filter(|contents| contents.format == FORMAT && contents.manifest.check().is_ok())
            .ok_or_else(|| {
                Diagnostic::new(
                    &codes::MOD_DAMAGED,
                    format!("{} is damaged", list.display()),
                )
            })?;
        let Contents {
            manifest, files, ..
        } = contents;
        Ok(Some(Self {
            folder,
            sha256: sha256.to_owned(),
            manifest,
            files,
        }))
    }

    /// Everything in the cache that can be read.
    pub fn all(cache: &Path) -> Vec<Self> {
        let Ok(entries) = std::fs::read_dir(cache) else {
            return Vec::new();
        };
        let names = entries
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok());
        names
            .filter_map(|name| Self::open(cache, &name).ok().flatten())
            .collect()
    }

    /// Compares every file with its hash. Finds damage and accidental changes; it is no protection
    /// against another program of the same user, which could change the list as well.
    pub fn verify(&self, task: Task) -> Result<(), Diagnostic> {
        let name = &self.manifest.name;
        let damaged = |problem: String| {
            Diagnostic::new(
                &codes::MOD_DAMAGED,
                format!(
                    "the files of {name} {} were changed: {problem}",
                    self.manifest.version
                ),
            )
            .help("repair the instance to install the mod again")
        };
        let found: BTreeSet<String> = files::walk(&self.folder)?
            .into_iter()
            .map(|(path, _)| path)
            .collect();
        if let Some(extra) = found
            .iter()
            .find(|path| !self.files.contains_key(*path) && *path != MANIFEST_JSON)
        {
            return Err(damaged(format!("`{extra}` does not belong to it")));
        }
        for (index, (path, expected)) in self.files.iter().enumerate() {
            let what = format!("Checking {name}");
            task.step(&what, index as u64, Some(self.files.len() as u64))?;
            if !found.contains(path) {
                return Err(damaged(format!("`{path}` is missing")));
            }
            let file = self.folder.join(path);
            if files::sha256_file(&file, &what, Task::quiet())? != *expected {
                return Err(damaged(format!("`{path}` has other contents")));
            }
        }
        Ok(())
    }

    /// Deletes it from the cache, for example to install it again.
    pub fn remove(cache: &Path, sha256: &str) -> Result<(), Diagnostic> {
        let folder = cache.join(sha256);
        if !files::is_sha256(sha256) || !folder.exists() {
            return Ok(());
        }
        std::fs::remove_dir_all(&folder).map_err(|error| access_error("delete", &folder, &error))
    }
}

#[cfg(test)]
mod tests;
