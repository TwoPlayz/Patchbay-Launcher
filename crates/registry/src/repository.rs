//! The files of the Git repository.
//!
//! ```text
//! registry.toml                 name and settings
//! mods/<id>/<version>.toml      one version: where the package is, and its hash
//! packages/<sha256>.patchbay    packages the registry hosts itself
//! authors.toml                  who may submit mods under which author name
//! reviewed.toml                 packages a person has read
//! advisories/*.toml             versions that must not be started
//! games/<build id>/             index of a game build, and what Steam calls it
//! ```

use crate::refused;
use patchbay_core::diagnostic::{Diagnostic, SourceFile, codes};
use patchbay_core::files;
use patchbay_core::package::{EXTENSION, MAX_UNPACKED, Package};
use patchbay_core::registry::{
    Advisory, AdvisoryList, FORMAT, Fetch, HttpSource, Source, Timestamp,
};
use patchbay_core::steam::is_build_id;
use patchbay_core::version::parse_version;
use patchbay_core::{Manifest, ModId, Progress, Requirement, Task, Version};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Where a new registry starts. `{{name}}` and `{{owner}}` are filled in.
const TEMPLATE: &[(&str, &str)] = &[
    (
        "registry.toml",
        include_str!("../../../registry-template/registry.toml"),
    ),
    (
        "authors.toml",
        include_str!("../../../registry-template/authors.toml"),
    ),
    (
        "reviewed.toml",
        include_str!("../../../registry-template/reviewed.toml"),
    ),
    (
        "README.md",
        include_str!("../../../registry-template/README.md"),
    ),
    (
        "REVIEWING.md",
        include_str!("../../../registry-template/REVIEWING.md"),
    ),
    (
        "SECURITY.md",
        include_str!("../../../registry-template/SECURITY.md"),
    ),
    (
        ".gitignore",
        include_str!("../../../registry-template/.gitignore"),
    ),
    (
        ".gitattributes",
        include_str!("../../../registry-template/.gitattributes"),
    ),
    (
        ".github/CODEOWNERS",
        include_str!("../../../registry-template/.github/CODEOWNERS"),
    ),
    (
        ".github/patchbay-release.json",
        include_str!("../../../registry-template/.github/patchbay-release.json"),
    ),
    (
        ".github/get-patchbay.ps1",
        include_str!("../../../registry-template/.github/get-patchbay.ps1"),
    ),
    (
        ".github/pull_request_template.md",
        include_str!("../../../registry-template/.github/pull_request_template.md"),
    ),
    (
        ".github/workflows/check.yml",
        include_str!("../../../registry-template/.github/workflows/check.yml"),
    ),
    (
        ".github/workflows/files.yml",
        include_str!("../../../registry-template/.github/workflows/files.yml"),
    ),
    (
        ".github/workflows/publish.yml",
        include_str!("../../../registry-template/.github/workflows/publish.yml"),
    ),
];

/// Files and folders with a meaning.
const NAMES: [&str; 7] = [
    "mods",
    "packages",
    "advisories",
    "games",
    "authors.toml",
    "reviewed.toml",
    "registry.toml",
];

/// GitHub names and the numbers of the accounts. Only the number decides: a name that was given up
/// goes to whoever takes it next.
pub type Accounts = BTreeMap<String, u64>;

/// `registry.toml`
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub name: String,
    /// Address of a service that counts downloads, if there is one.
    pub api_url: Option<String>,
    /// Clients refuse a state that was not signed again for this long, so that nobody can keep
    /// showing them an old one.
    pub valid_days: u32,
    /// Who may also change the mods of others.
    #[serde(default)]
    pub maintainers: Accounts,
}

/// `mods/<id>/<version>.toml`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Submission {
    /// Without it, the package is in the folder `packages`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub sha256: String,
    pub published: Timestamp,
    /// Not chosen for new installations any more.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub yanked: bool,
}

/// A submission and the version its path stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubmittedVersion {
    pub id: ModId,
    pub version: Version,
    pub submission: Submission,
}

impl SubmittedVersion {
    /// Whether new players can get it.
    pub(crate) fn is_offered(&self, advisories: &AdvisoryList) -> bool {
        !self.submission.yanked && advisories.find(&self.id, &self.version).is_none()
    }

    /// Whether a mod that needs `id` in these versions could get this one.
    pub(crate) fn fits(&self, id: &ModId, requirement: &Requirement) -> bool {
        self.id == *id
            && requirement.matches(&self.version)
            && (self.version.pre.is_empty() || requirement.asks_for_prerelease(&self.version))
    }
}

/// What downloads may take. Used for several of them, it is the limit for all together.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Allowance {
    pub time: Duration,
    pub bytes: u64,
}

impl Default for Allowance {
    fn default() -> Self {
        Self {
            time: Duration::from_secs(5 * 60),
            bytes: 4 << 30,
        }
    }
}

/// `games/<build id>/game.toml`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameInfo {
    /// Steam's number of the build.
    pub steam_build: String,
    /// What the game calls itself.
    pub version: String,
}

pub struct Repository {
    folder: PathBuf,
    downloads: PathBuf,
    settings: Settings,
}

impl Repository {
    /// Starts a registry in a new or empty folder. `owner` is the GitHub name of its maintainer.
    pub fn create(folder: &Path, name: &str, owner: &str) -> Result<(), Diagnostic> {
        if folder.is_dir() && fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_some())
        {
            return Err(refused(format!("{} is not empty", folder.display())));
        }
        let is_plain = |text: &str| {
            !text.trim().is_empty()
                && !text.contains(|c: char| c.is_control() || "\"\\".contains(c))
        };
        if !is_plain(name) || !is_plain(owner) {
            return Err(refused(
                "names must not be empty or contain quotation marks, backslashes and line breaks",
            ));
        }
        for (path, text) in TEMPLATE {
            let text = text.replace("{{name}}", name).replace("{{owner}}", owner);
            files::write_atomic(&folder.join(path), text.as_bytes())?;
        }
        Ok(())
    }

    /// `downloads` is for packages that are elsewhere. It must not be in the repository, because
    /// what lies there is trusted to come from us, and a pull request can bring any file.
    pub fn open(folder: &Path, downloads: &Path) -> Result<Self, Diagnostic> {
        let path = folder.join("registry.toml");
        if !path.is_file() {
            return Err(refused(format!("{} is not a registry", folder.display()))
                .help("start one with `patchbay registry init <folder>`"));
        }
        let (folder, downloads) = (folder.to_owned(), downloads.to_owned());
        Ok(Self {
            folder,
            downloads,
            settings: read_toml(&path)?,
        })
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub(crate) fn submission_file(id: &ModId, version: &Version) -> String {
        format!("mods/{id}/{version}.toml")
    }

    /// All versions, sorted by id and version.
    pub fn submissions(&self) -> Result<Vec<SubmittedVersion>, Diagnostic> {
        for path in list(&self.folder)? {
            check_spelling(&name(&path))?;
        }
        let mut found = Vec::new();
        for mod_folder in list(&self.folder.join("mods"))? {
            for file in list(&mod_folder)? {
                let path = format!("mods/{}/{}", name(&mod_folder), name(&file));
                let (id, version) = parse_location(&path).ok_or_else(|| {
                    refused(format!("{path} is not named like mods/zoe.glow/1.0.0.toml"))
                })?;
                found.push(SubmittedVersion {
                    id,
                    version,
                    submission: read_toml(&file)?,
                });
            }
        }
        found.sort_by(|a, b| (&a.id, &a.version).cmp(&(&b.id, &b.version)));
        Ok(found)
    }

    /// Adds a package. With `url` the registry only links to it, otherwise it keeps a copy.
    pub fn add(
        &self,
        file: &Path,
        url: Option<String>,
        now: Timestamp,
        task: Task,
    ) -> Result<SubmittedVersion, Vec<Diagnostic>> {
        let package = Package::open(file, task)?;
        let submission = Submission {
            url,
            sha256: package.sha256.clone(),
            published: now,
            yanked: false,
        };
        let submitted = self.insert(&package.manifest.manifest, submission)?;
        if submitted.submission.url.is_none() {
            files::read(file)
                .and_then(|content| files::write_atomic(&self.hosted(&package.sha256), &content))
                .map_err(|problem| vec![problem])?;
        }
        Ok(submitted)
    }

    /// The package of what somebody sent as a file.
    pub fn download(&self, submission: &Submission, task: Task) -> Result<PathBuf, Diagnostic> {
        self.package(
            submission,
            "Downloading the package",
            &mut Allowance::default(),
            task,
        )
    }

    /// Adds what somebody sent as a file. Its package has to be where the file says.
    pub fn add_submission(
        &self,
        submission: Submission,
        task: Task,
    ) -> Result<SubmittedVersion, Vec<Diagnostic>> {
        let file = self
            .download(&submission, task)
            .map_err(|problem| vec![problem])?;
        self.insert(&Package::open(&file, task)?.manifest.manifest, submission)
    }

    fn insert(
        &self,
        manifest: &Manifest,
        submission: Submission,
    ) -> Result<SubmittedVersion, Vec<Diagnostic>> {
        let (id, version) = (manifest.id.clone(), manifest.version.clone());
        let location = self.folder.join(Self::submission_file(&id, &version));
        if location.exists() {
            return Err(vec![
                refused(format!("{id} {version} is there already"))
                    .help("published versions never change; raise the version number"),
            ]);
        }
        write_toml(&location, &submission).map_err(|problem| vec![problem])?;
        Ok(SubmittedVersion {
            id,
            version,
            submission,
        })
    }

    pub fn yank(&self, id: &ModId, version: &Version, yanked: bool) -> Result<(), Diagnostic> {
        let path = self.folder.join(Self::submission_file(id, version));
        if !path.is_file() {
            return Err(Diagnostic::new(
                &codes::MOD_NOT_FOUND,
                format!("the registry has no {id} {version}"),
            ));
        }
        let submission: Submission = read_toml(&path)?;
        write_toml(
            &path,
            &Submission {
                yanked,
                ..submission
            },
        )
    }

    fn hosted(&self, sha256: &str) -> PathBuf {
        self.folder
            .join("packages")
            .join(format!("{sha256}.{EXTENSION}"))
    }

    /// The package of a submission, downloaded if necessary. Its hash is right, nothing else is
    /// known about it.
    pub(crate) fn package(
        &self,
        submission: &Submission,
        what: &str,
        allowance: &mut Allowance,
        task: Task,
    ) -> Result<PathBuf, Diagnostic> {
        let Submission { url, sha256, .. } = submission;
        if !files::is_sha256(sha256) {
            return Err(refused(format!("`{sha256}` is not a SHA-256 hash")));
        }
        let Some(url) = url else {
            let path = self.hosted(sha256);
            check_hash(&path, &path.display().to_string(), sha256, task)?;
            return Ok(path);
        };
        // Also if the file is here already: players need an address that works.
        HttpSource::new(url)?;
        let path = self.downloads.join(format!("{sha256}.{EXTENSION}"));
        if path.is_file() && check_hash(&path, url, sha256, task).is_ok() {
            return Ok(path);
        }
        if allowance.time.is_zero() || allowance.bytes == 0 {
            let problem = format!("{url} was not tried: the author's other packages took too long");
            return Err(Diagnostic::new(&codes::REGISTRY_UNREACHABLE, problem));
        }
        // From the folder it lies in: a source for http on this computer stays inside its base.
        let source = HttpSource::new(url.rsplit_once('/').map_or(url, |(folder, _)| folder))?;
        files::create_folder(&self.downloads)?;
        let partial = path.with_extension("partial");
        let fail = |error| files::access_error("write", &partial, &error);
        let limit = allowance.bytes.min(MAX_UNPACKED);
        let fetch = Fetch {
            location: url,
            etag: None,
            limit,
            what,
        };
        let download = |task: Task| {
            let mut out = File::create(&partial).map_err(fail)?;
            source.get(&fetch, &mut out, task)?;
            check_hash(&partial, url, sha256, task)
        };
        let start = Instant::now();
        let result = within(allowance.time, url, task, |task| match download(task) {
            // Connections break now and then.
            Err(problem) if problem.code == &codes::REGISTRY_UNREACHABLE => download(task),
            result => result,
        });
        let size = fs::metadata(&partial).map_or(0, |data| data.len());
        allowance.time = allowance.time.saturating_sub(start.elapsed());
        allowance.bytes = allowance.bytes.saturating_sub(size);
        if let Err(problem) = result {
            let _ = fs::remove_file(&partial);
            return Err(problem);
        }
        fs::rename(&partial, &path).map_err(fail)?;
        Ok(path)
    }

    /// The package a mod gets that needs `id` in these versions, or `None` if there is none.
    pub fn find(
        &self,
        id: &ModId,
        requirement: &Requirement,
        task: Task,
    ) -> Result<Option<PathBuf>, Diagnostic> {
        let advisories = self.advisories()?;
        let mut newest_first = self.submissions()?.into_iter().rev();
        let found = newest_first.find(|s| s.fits(id, requirement) && s.is_offered(&advisories));
        let Some(SubmittedVersion {
            version,
            submission,
            ..
        }) = found
        else {
            return Ok(None);
        };
        let what = format!("Downloading {id} {version}");
        self.package(&submission, &what, &mut Allowance::default(), task)
            .map(Some)
    }

    /// Hashes of the packages a person has read.
    pub fn reviewed(&self) -> Result<BTreeSet<String>, Diagnostic> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Reviewed {
            sha256: BTreeSet<String>,
        }
        read_toml::<Reviewed>(&self.folder.join("reviewed.toml")).map(|reviewed| reviewed.sha256)
    }

    /// First part of a mod's id → who may submit such mods.
    pub fn authors(&self) -> Result<BTreeMap<String, Accounts>, Diagnostic> {
        read_toml(&self.folder.join("authors.toml"))
    }

    pub fn advisories(&self) -> Result<AdvisoryList, Diagnostic> {
        let files = list(&self.folder.join("advisories"))?;
        let advisories = files
            .iter()
            .map(|path| read_toml(path))
            .collect::<Result<_, _>>()?;
        Ok(AdvisoryList {
            format: FORMAT,
            advisories,
        })
    }

    /// Returns the new file.
    pub fn add_advisory(&self, advisory: &Advisory) -> Result<PathBuf, Diagnostic> {
        let day = advisory.published.to_string();
        let day = day.split('T').next().unwrap_or_default();
        let path = (1..)
            .map(|number| format!("{day}-{}-{number}.toml", advisory.id))
            .map(|name| self.folder.join("advisories").join(name))
            .find(|path| !path.exists())
            .expect("there is always another number");
        write_toml(&path, advisory)?;
        Ok(path)
    }

    /// Ids of the known game builds.
    pub fn games(&self) -> Result<Vec<String>, Diagnostic> {
        let builds: Vec<_> = list(&self.folder.join("games"))?
            .iter()
            .map(|path| name(path))
            .collect();
        match builds.iter().find(|build| !is_build_id(build)) {
            Some(wrong) => Err(refused(format!(
                "games/{wrong} is not named after a build of the game"
            ))),
            None => Ok(builds),
        }
    }

    pub fn game(&self, build: &str) -> Result<(GameInfo, Vec<u8>), Diagnostic> {
        let folder = self.folder.join("games").join(build);
        Ok((
            read_toml(&folder.join("game.toml"))?,
            files::read(&folder.join("index.pbapi"))?,
        ))
    }

    /// `index` is a `.pbapi` file: names and signatures, never code of the game.
    pub fn add_game(&self, info: &GameInfo, index: &[u8]) -> Result<String, Diagnostic> {
        let build = crate::examine::read_index(index)?.build.id();
        let folder = self.folder.join("games").join(&build);
        files::write_atomic(&folder.join("index.pbapi"), index)?;
        write_toml(&folder.join("game.toml"), info)?;
        Ok(build)
    }
}

/// `mods/zoe.glow/1.0.0.toml`
pub(crate) fn parse_location(path: &str) -> Option<(ModId, Version)> {
    let (id, file) = path.strip_prefix("mods/")?.split_once('/')?;
    Some((
        id.parse().ok()?,
        parse_version(file.strip_suffix(".toml")?).ok()?,
    ))
}

/// Windows takes `MODS` for `mods`, Git does not. Nobody may get around the rules for one by using
/// the other.
pub(crate) fn check_spelling(path: &str) -> Result<(), Diagnostic> {
    let first = path.split('/').next().unwrap_or(path);
    match NAMES.iter().find(|name| name.eq_ignore_ascii_case(first)) {
        Some(name) if *name != first => {
            Err(refused(format!("`{first}` has to be written `{name}`")))
        }
        _ => Ok(()),
    }
}

fn check_hash(path: &Path, from: &str, expected: &str, task: Task) -> Result<(), Diagnostic> {
    let actual = files::sha256_file(path, "Checking the package", task)?;
    if actual == *expected {
        return Ok(());
    }
    let problem = format!("{from} has the hash {actual}, but {expected} was submitted");
    Err(Diagnostic::new(&codes::REGISTRY_HASH, problem))
}

/// Stops work that takes too long. A server that sends a byte now and then could keep us busy for
/// days otherwise.
fn within<T>(
    limit: Duration,
    url: &str,
    task: Task,
    work: impl FnOnce(Task) -> Result<T, Diagnostic>,
) -> Result<T, Diagnostic> {
    let (start, stop) = (Instant::now(), AtomicBool::new(false));
    let is_late = || start.elapsed() >= limit;
    let progress = |now: Progress| {
        if is_late() || task.step(now.what, now.done, now.total).is_err() {
            stop.store(true, Ordering::Relaxed);
        }
    };
    match work(Task::new(&progress, &stop)) {
        Err(problem) if problem.code == &codes::CANCELLED && is_late() => {
            task.check()?;
            let problem = format!("cannot download {url}: it takes too long");
            Err(Diagnostic::new(&codes::REGISTRY_UNREACHABLE, problem))
        }
        result => result,
    }
}

fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// Sorted. A folder that is not there is empty: Git does not keep empty folders.
fn list(folder: &Path) -> Result<Vec<PathBuf>, Diagnostic> {
    if !folder.exists() {
        return Ok(Vec::new());
    }
    let mut paths = fs::read_dir(folder)
        .and_then(|entries| {
            entries
                .map(|entry| Ok(entry?.path()))
                .collect::<Result<Vec<_>, _>>()
        })
        .map_err(|error| files::access_error("read", folder, &error))?;
    paths.sort();
    Ok(paths)
}

/// A mistake is shown at its place in the file.
pub fn read_toml<T: DeserializeOwned>(path: &Path) -> Result<T, Diagnostic> {
    let text = String::from_utf8_lossy(&files::read(path)?).into_owned();
    toml::from_str(&text).map_err(|error| {
        let file = SourceFile::new(path.display().to_string(), text.clone());
        let problem = Diagnostic::new(&codes::REGISTRY_FORMAT, error.message().to_owned());
        match error.span() {
            Some(span) => problem.at(&file, file.span(span)),
            None => problem.note(format!("in {}", path.display())),
        }
    })
}

fn write_toml(path: &Path, value: &impl Serialize) -> Result<(), Diagnostic> {
    let text = toml::to_string(value).expect("plain tables are valid TOML");
    files::write_atomic(path, text.as_bytes())
}
