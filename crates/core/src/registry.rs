//! The registry: static files on any web host, or in a local folder.
//!
//! One signature protects everything. `root.json` lists the SHA-256 of every other document,
//! `root.json.sig` is an Ed25519 signature over exactly its bytes, and documents in turn contain the
//! hashes of packages, icons, readmes and game indexes. A server, a proxy or a cache can therefore
//! withhold data, but not change it. The serial number and the expiry date in `root.json` limit how
//! long withholding goes unnoticed.
//!
//! [`Client`] reads a registry, [`Publisher`] maintains one.

mod client;
mod keys;
mod publish;
mod source;

pub use client::{Catalog, Client};
pub use keys::{PublicKey, SecretKey};
pub use publish::{Publisher, Release};
pub use source::{Fetch, FolderSource, HttpSource, Reply, Source, open_source};

use crate::manifest::{Manifest, ModId, Side};
use crate::version::{Requirement, Version};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Version of all documents. A client refuses other numbers.
pub const FORMAT: u32 = 1;

pub(crate) mod names {
    pub const ROOT: &str = "root.json";
    pub const SIGNATURE: &str = "root.json.sig";
    pub const REGISTRY: &str = "registry.json";
    pub const MODS: &str = "mods.json";
    pub const GAMES: &str = "games.json";
    pub const ADVISORIES: &str = "advisories.json";

    pub fn versions(id: &crate::ModId) -> String {
        format!("mods/{id}.json")
    }

    pub fn index(build: &str) -> String {
        format!("games/{build}.pbapi")
    }

    pub fn file(sha256: &str) -> String {
        format!("files/{sha256}.patchbay")
    }

    pub fn icon(sha256: &str) -> String {
        format!("icons/{sha256}.png")
    }

    pub fn readme(sha256: &str) -> String {
        format!("readmes/{sha256}.md")
    }
}

/// `registry.json`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistryInfo {
    pub format: u32,
    pub name: String,
    /// For uploads and download counts, if the registry has such a service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_url: Option<String>,
    pub generated: Timestamp,
}

/// `root.json`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Root {
    pub format: u32,
    /// Grows with every signature. A client never accepts a lower one than it has seen.
    pub serial: u64,
    pub generated: Timestamp,
    pub expires: Timestamp,
    /// Every signed document by its path: `mods.json`, `mods/ann.skins.json`, ...
    pub files: BTreeMap<String, FileRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRef {
    pub sha256: String,
    pub size: u64,
}

/// `mods.json`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModList {
    pub format: u32,
    pub mods: Vec<ModSummary>,
}

/// What a list of mods shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModSummary {
    pub id: ModId,
    pub name: String,
    pub description: String,
    pub authors: Vec<String>,
    pub tags: Vec<String>,
    /// Of the latest version.
    pub side: Side,
    pub latest: Version,
    /// SHA-256 of the image, for [`Catalog::icon`].
    pub icon: String,
    /// Of the latest version.
    pub trust: Trust,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub downloads: Option<u64>,
    pub updated: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Trust {
    /// Not from a registry.
    Local,
    /// Passed the automatic checks only.
    Checked,
    /// A person read this version.
    Reviewed,
}

/// `mods/<id>.json`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModVersions {
    pub format: u32,
    pub id: ModId,
    /// In the order they were published.
    pub versions: Vec<VersionEntry>,
}

/// One published version. Only `yanked` and `trust` ever change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionEntry {
    pub manifest: Manifest,
    /// Of the package file.
    pub sha256: String,
    pub size: u64,
    /// Relative to the registry, or a complete https address.
    pub url: String,
    /// SHA-256 of the image.
    pub icon: String,
    /// SHA-256 of the text.
    pub readme: String,
    pub published: Timestamp,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub yanked: bool,
    pub trust: Trust,
    /// Always empty. A version for which a registry says that it needs more than the game is not
    /// offered.
    #[serde(default)]
    pub abilities: Vec<String>,
    /// Results of the check at the time of publishing, by game build id. `games.json` has newer
    /// ones, see [`Games::compatibility`].
    #[serde(default)]
    pub games: BTreeMap<String, Compatibility>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum Compatibility {
    Works,
    Broken { reason: String },
}

/// `games.json`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Games {
    pub format: u32,
    /// By build id, see [`crate::steam::BuildHashes::id`].
    pub builds: BTreeMap<String, GameBuild>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameBuild {
    /// The number Steam shows.
    pub steam_build: String,
    /// The version the game shows.
    pub version: String,
    /// SHA-256 of `games/<build id>.pbapi`.
    pub index: String,
    /// By `<mod id>@<version>`. Mods that are not listed were not checked.
    #[serde(default)]
    pub mods: BTreeMap<String, Compatibility>,
}

/// `advisories.json`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdvisoryList {
    pub format: u32,
    pub advisories: Vec<Advisory>,
}

/// Versions that are no longer started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Advisory {
    pub id: ModId,
    pub versions: Requirement,
    /// Shown to the player.
    pub reason: String,
    pub severity: Danger,
    pub published: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Danger {
    /// Loses data, crashes, breaks the rules of fair play.
    Moderate,
    /// Can be abused by others.
    High,
    /// Harmful on purpose.
    Critical,
}

impl AdvisoryList {
    /// The worst entry about this version.
    pub fn find(&self, id: &ModId, version: &Version) -> Option<&Advisory> {
        self.advisories
            .iter()
            .filter(|advisory| advisory.id == *id && advisory.versions.matches(version))
            .max_by_key(|advisory| advisory.severity)
    }
}

/// A moment in UTC, written as `2026-12-21T15:00:00Z`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Timestamp(u64);

impl Timestamp {
    pub fn now() -> Self {
        SystemTime::now().into()
    }

    pub fn plus(self, duration: Duration) -> Self {
        Self(self.0 + duration.as_secs())
    }
}

impl From<SystemTime> for Timestamp {
    fn from(time: SystemTime) -> Self {
        Self(
            time.duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
        )
    }
}

impl From<Timestamp> for SystemTime {
    fn from(time: Timestamp) -> Self {
        UNIX_EPOCH + Duration::from_secs(time.0)
    }
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        humantime::format_rfc3339_seconds((*self).into()).fmt(f)
    }
}

impl FromStr for Timestamp {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        humantime::parse_rfc3339(text)
            .map(Self::from)
            .map_err(|_| format!("`{text}` is not a time like 2026-12-21T15:00:00Z"))
    }
}

impl Serialize for Timestamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Timestamp {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests;
