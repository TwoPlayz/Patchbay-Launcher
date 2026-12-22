//! Reading a registry without trusting whoever delivers it.

use super::*;
use crate::diagnostic::{Diagnostic, codes};
use crate::files::{self, WorkFolder, access_error};
use crate::package::{MAX_UNPACKED, Package, Unpacked};
use crate::task::Task;
use serde::de::DeserializeOwned;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const MAX_ROOT: u64 = 16 << 20;
const MAX_DOCUMENT: u64 = 64 << 20;
const MAX_ICON: u64 = 512 << 10;
const MAX_README: u64 = 1 << 20;
const MAX_INDEX: u64 = 128 << 20;
/// Cached documents nobody has asked for in this time are deleted.
const KEEP_UNUSED: Duration = Duration::from_secs(60 * 24 * 60 * 60);

/// Access to one registry. Cheap to clone.
#[derive(Clone)]
pub struct Client {
    inner: Arc<Inner>,
}

struct Inner {
    source: Box<dyn Source>,
    keys: Vec<PublicKey>,
    /// What was received and verified before.
    folder: PathBuf,
}

/// What we remember of the last verified root.
#[derive(Serialize, Deserialize)]
struct Memory {
    serial: u64,
    sha256: String,
    etag: Option<String>,
}

impl Client {
    /// `keys` are the public keys to accept, usually one; during a change of keys two. `folder`
    /// holds the cache of this registry and must not be shared with another one.
    pub fn new(source: Box<dyn Source>, keys: Vec<PublicKey>, folder: impl Into<PathBuf>) -> Self {
        Self {
            inner: Arc::new(Inner {
                source,
                keys,
                folder: folder.into(),
            }),
        }
    }

    /// Gets the current state of the registry. If nothing changed this is one small request.
    pub fn refresh(&self, now: Timestamp, task: Task) -> Result<Catalog, Diagnostic> {
        let memory = self.memory()?;
        let cached = self.cached_root(memory.as_ref());
        let etag = memory
            .as_ref()
            .filter(|_| cached.is_some())
            .and_then(|m| m.etag.as_deref());

        let (content, signature, etag) = match self.fetch_root(etag, task)? {
            None => return self.catalog(cached.expect("asked with its ETag"), now, true),
            Some(fetched) if self.is_signed(&fetched.0, &fetched.1) => fetched,
            // The two files may belong to different versions while the registry is being updated.
            Some(_) => match self.fetch_root(None, task)? {
                Some(fetched) if self.is_signed(&fetched.0, &fetched.1) => fetched,
                _ => {
                    return Err(Diagnostic::new(
                        &codes::REGISTRY_SIGNATURE,
                        "the signature of the registry is wrong",
                    )
                    .help("nothing was used; try again later or from another network"));
                }
            },
        };
        let root = parse_root(&content)?;
        let sha256 = files::sha256(&content);
        if let Some(memory) = memory {
            let same_but_different = root.serial == memory.serial && sha256 != memory.sha256;
            if root.serial < memory.serial || same_but_different {
                return Err(Diagnostic::new(
                    &codes::REGISTRY_ROLLBACK,
                    format!(
                        "the registry shows state {}, but this computer already knows state {}",
                        root.serial, memory.serial
                    ),
                )
                .help("try again later"));
            }
        }
        let serial = root.serial;
        let catalog = self.catalog(root, now, true)?;
        // What every plan and every start needs, so that both work offline afterwards.
        catalog.mods(task)?;
        catalog.games(task)?;
        catalog.advisories(task)?;

        // The memory is written last: if we are interrupted, the next refresh starts over.
        let folder = &self.inner.folder;
        files::write_atomic(&folder.join(names::ROOT), &content)?;
        files::write_atomic(&folder.join(names::SIGNATURE), signature.as_bytes())?;
        let memory = Memory {
            serial,
            sha256,
            etag,
        };
        let memory = serde_json::to_vec(&memory).expect("plain data");
        files::write_atomic(&folder.join("memory.json"), &memory)?;
        self.delete_unused();
        Ok(catalog)
    }

    /// The state of the last refresh, without using the network. `None` if there was none. It may
    /// be out of date, see [`Catalog::is_expired`].
    pub fn cached(&self, now: Timestamp) -> Option<Catalog> {
        let root = self.cached_root(self.memory().ok()?.as_ref())?;
        self.catalog(root, now, false).ok()
    }

    fn catalog(
        &self,
        root: Root,
        now: Timestamp,
        must_be_fresh: bool,
    ) -> Result<Catalog, Diagnostic> {
        let expired = now >= root.expires;
        if expired && must_be_fresh {
            return Err(Diagnostic::new(
                &codes::REGISTRY_EXPIRED,
                format!(
                    "the registry's data was valid until {}, now it is {now}",
                    root.expires
                ),
            )
            .help("check the date and time of this computer, or try again later"));
        }
        Ok(Catalog {
            client: self.clone(),
            root: Arc::new(root),
            expired,
        })
    }

    fn is_signed(&self, content: &[u8], signature: &str) -> bool {
        self.inner
            .keys
            .iter()
            .any(|key| key.verifies(content, signature))
    }

    /// Fails if it is there but cannot be read: without it, an old state of the registry would pass
    /// for a new one.
    fn memory(&self) -> Result<Option<Memory>, Diagnostic> {
        let text = files::read_if_there(&self.inner.folder.join("memory.json"))?;
        Ok(text.and_then(|text| serde_json::from_slice(&text).ok()))
    }

    /// The stored root if it is complete and its signature is still accepted.
    fn cached_root(&self, memory: Option<&Memory>) -> Option<Root> {
        let read = |name| {
            files::read_if_there(&self.inner.folder.join(name))
                .ok()
                .flatten()
        };
        let content = read(names::ROOT)?;
        let signature = String::from_utf8(read(names::SIGNATURE)?).ok()?;
        let intact = files::sha256(&content) == memory?.sha256;
        (intact && self.is_signed(&content, &signature)).then(|| parse_root(&content).ok())?
    }

    /// `None` means "not modified". Otherwise content, signature and ETag, not verified yet.
    #[allow(clippy::type_complexity)]
    fn fetch_root(
        &self,
        etag: Option<&str>,
        task: Task,
    ) -> Result<Option<(Vec<u8>, String, Option<String>)>, Diagnostic> {
        let what = "Refreshing the list of mods";
        let fetch = Fetch {
            location: names::ROOT,
            etag,
            limit: MAX_ROOT,
            what,
        };
        let (content, reply) = self.fetch(&fetch, task)?;
        let Reply::Found { etag } = reply else {
            return Ok(None);
        };
        let fetch = Fetch {
            location: names::SIGNATURE,
            etag: None,
            limit: 1024,
            what,
        };
        let (signature, _) = self.fetch(&fetch, task)?;
        Ok(Some((
            content,
            String::from_utf8_lossy(&signature).into_owned(),
            etag,
        )))
    }

    fn fetch(&self, fetch: &Fetch, task: Task) -> Result<(Vec<u8>, Reply), Diagnostic> {
        try_again(task, || {
            let mut content = Vec::new();
            let reply = self.inner.source.get(fetch, &mut content, task)?;
            Ok((content, reply))
        })
    }

    /// Content with a known hash, from the cache or the source. Cached content is verified too,
    /// so a damaged cache repairs itself.
    fn content(
        &self,
        location: &str,
        sha256: &str,
        limit: u64,
        what: &str,
        task: Task,
    ) -> Result<Vec<u8>, Diagnostic> {
        if !files::is_sha256(sha256) {
            return Err(malformed(location, "a hash in it is invalid"));
        }
        let path = self.inner.folder.join("content").join(sha256);
        if let Ok(content) = std::fs::read(&path)
            && files::sha256(&content) == sha256
        {
            // Remember the use for `delete_unused`; failing to do so only costs a download.
            let _ = File::options()
                .append(true)
                .open(&path)
                .and_then(|file| file.set_modified(SystemTime::now()));
            return Ok(content);
        }
        let (content, _) = self.fetch(
            &Fetch {
                location,
                etag: None,
                limit,
                what,
            },
            task,
        )?;
        if files::sha256(&content) != sha256 {
            return Err(wrong_hash(location));
        }
        files::write_atomic(&path, &content)?;
        Ok(content)
    }

    fn delete_unused(&self) {
        let Ok(entries) = std::fs::read_dir(self.inner.folder.join("content")) else {
            return;
        };
        for entry in entries.flatten() {
            let age = entry.metadata().and_then(|data| data.modified()).ok();
            let age = age.and_then(|time| time.elapsed().ok());
            if age.is_some_and(|age| age > KEEP_UNUSED) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

/// Connections break now and then, and all we do is read, so asking again is harmless.
fn try_again<T>(
    task: Task,
    mut attempt: impl FnMut() -> Result<T, Diagnostic>,
) -> Result<T, Diagnostic> {
    for pause in [100, 500] {
        match attempt() {
            Err(problem) if problem.code == &codes::REGISTRY_UNREACHABLE => {
                task.check()?;
                std::thread::sleep(Duration::from_millis(pause));
            }
            result => return result,
        }
    }
    attempt()
}

fn wrong_hash(location: &str) -> Diagnostic {
    Diagnostic::new(
        &codes::REGISTRY_HASH,
        format!("{location} does not have the contents the registry signed"),
    )
    .help("refresh the list of mods and try again; the registry may have been updated just now")
}

fn malformed(location: &str, problem: &str) -> Diagnostic {
    Diagnostic::new(
        &codes::REGISTRY_FORMAT,
        format!("{location} cannot be understood: {problem}"),
    )
    .help("update Patchbay")
}

fn parse<T: DeserializeOwned>(location: &str, content: &[u8]) -> Result<T, Diagnostic> {
    // Look at the version first: newer data should say "update", not "missing field".
    #[derive(Deserialize)]
    struct Header {
        format: u32,
    }
    let fail = |error: serde_json::Error| malformed(location, &error.to_string());
    let header: Header = serde_json::from_slice(content).map_err(fail)?;
    if header.format != FORMAT {
        let problem = format!("it has format {}, not {FORMAT}", header.format);
        return Err(malformed(location, &problem));
    }
    serde_json::from_slice(content).map_err(fail)
}

fn parse_root(content: &[u8]) -> Result<Root, Diagnostic> {
    parse(names::ROOT, content)
}

/// One verified state of the registry. Documents are loaded when needed and checked against the
/// signed hashes; what was loaded once is available offline.
#[derive(Clone)]
pub struct Catalog {
    client: Client,
    root: Arc<Root>,
    expired: bool,
}

impl Catalog {
    pub fn root(&self) -> &Root {
        &self.root
    }

    /// Whether newer data must exist. Only possible for [`Client::cached`].
    pub fn is_expired(&self) -> bool {
        self.expired
    }

    pub fn info(&self, task: Task) -> Result<RegistryInfo, Diagnostic> {
        self.document(names::REGISTRY, task)
    }

    /// Everything for the list of mods.
    pub fn mods(&self, task: Task) -> Result<Vec<ModSummary>, Diagnostic> {
        self.document::<ModList>(names::MODS, task)
            .map(|list| list.mods)
    }

    pub fn games(&self, task: Task) -> Result<Games, Diagnostic> {
        self.document(names::GAMES, task)
    }

    pub fn advisories(&self, task: Task) -> Result<AdvisoryList, Diagnostic> {
        self.document(names::ADVISORIES, task)
    }

    /// All versions of a mod this Patchbay understands, or `None` if the mod is unknown.
    pub fn versions(&self, id: &ModId, task: Task) -> Result<Option<ModVersions>, Diagnostic> {
        #[derive(Deserialize)]
        struct Raw {
            id: ModId,
            versions: Vec<serde_json::Value>,
        }
        let location = names::versions(id);
        if !self.root.files.contains_key(&location) {
            return Ok(None);
        }
        let raw: Raw = self.document(&location, task)?;
        if raw.id != *id {
            return Err(malformed(&location, "it describes another mod"));
        }
        // A future manifest may contain things we cannot read. That version is not for us then,
        // but the older ones still are.
        let understood = |value| serde_json::from_value::<VersionEntry>(value).ok();
        let valid = |entry: &VersionEntry| {
            entry.manifest.id == *id
                && entry.manifest.check().is_ok()
                && entry.abilities.is_empty()
                && [&entry.sha256, &entry.icon, &entry.readme]
                    .iter()
                    .all(|h| files::is_sha256(h))
        };
        let versions = raw
            .versions
            .into_iter()
            .filter_map(understood)
            .filter(valid)
            .collect();
        Ok(Some(ModVersions {
            format: FORMAT,
            id: raw.id,
            versions,
        }))
    }

    /// The PNG with this hash, from a [`ModSummary`] or [`VersionEntry`].
    pub fn icon(&self, sha256: &str, task: Task) -> Result<Vec<u8>, Diagnostic> {
        self.client.content(
            &names::icon(sha256),
            sha256,
            MAX_ICON,
            "Loading images",
            task,
        )
    }

    /// Markdown written by the mod's author; treat it as untrusted text.
    pub fn readme(&self, sha256: &str, task: Task) -> Result<String, Diagnostic> {
        let location = names::readme(sha256);
        let what = "Loading the description";
        let content = self
            .client
            .content(&location, sha256, MAX_README, what, task)?;
        String::from_utf8(content).map_err(|_| malformed(&location, "it is not UTF-8 text"))
    }

    /// The `.pbapi` file of a game build, or `None` if the registry does not have it.
    pub fn index(&self, build: &str, task: Task) -> Result<Option<Vec<u8>>, Diagnostic> {
        let games = self.games(task)?;
        let Some(game) = games.builds.get(build) else {
            return Ok(None);
        };
        let what = "Downloading the game index";
        self.client
            .content(&names::index(build), &game.index, MAX_INDEX, what, task)
            .map(Some)
    }

    /// Downloads a version, checks it completely and unpacks it into the cache. Returns at once if
    /// it is there already.
    pub fn install(
        &self,
        entry: &VersionEntry,
        cache: &Path,
        task: Task,
    ) -> Result<Unpacked, Diagnostic> {
        if let Some(unpacked) = Unpacked::open(cache, &entry.sha256)? {
            return Ok(unpacked);
        }
        let Manifest { name, version, .. } = &entry.manifest;
        let work = WorkFolder::new(&self.client.inner.folder)?;
        let path = work.path().join("package");
        let fetch = Fetch {
            location: &entry.url,
            etag: None,
            limit: entry.size.min(MAX_UNPACKED),
            what: &format!("Downloading {name} {version}"),
        };
        try_again(task, || {
            let mut file =
                File::create(&path).map_err(|error| access_error("write", &path, &error))?;
            self.client.inner.source.get(&fetch, &mut file, task)
        })?;
        // Compare the hash before looking inside.
        if files::sha256_file(&path, "Checking the download", task)? != entry.sha256 {
            return Err(wrong_hash(&entry.url));
        }
        let package = Package::open(&path, task).map_err(|mut problems| problems.remove(0))?;
        if package.manifest.manifest != entry.manifest {
            return Err(Diagnostic::new(
                &codes::PACKAGE_CONTENTS,
                format!(
                    "the package of {name} {version} describes itself differently than the registry"
                ),
            )
            .help("tell the maintainers of the registry"));
        }
        package.unpack(cache, task)
    }

    fn document<T: DeserializeOwned>(&self, location: &str, task: Task) -> Result<T, Diagnostic> {
        let file = self
            .root
            .files
            .get(location)
            .ok_or_else(|| malformed(names::ROOT, &format!("it does not list {location}")))?;
        let limit = file.size.min(MAX_DOCUMENT);
        let what = "Refreshing the list of mods";
        parse(
            location,
            &self
                .client
                .content(location, &file.sha256, limit, what, task)?,
        )
    }
}

impl Games {
    /// What is known about a version on a game build; `None` if nobody checked it.
    pub fn compatibility<'a>(
        &'a self,
        entry: &'a VersionEntry,
        build: &str,
    ) -> Option<&'a Compatibility> {
        let Manifest { id, version, .. } = &entry.manifest;
        self.checked(id, version, build)
            .or_else(|| entry.games.get(build))
    }

    /// The result recorded with the build. Newer than the one in a [`VersionEntry`].
    pub fn checked(&self, id: &ModId, version: &Version, build: &str) -> Option<&Compatibility> {
        self.builds.get(build)?.mods.get(&format!("{id}@{version}"))
    }
}
