//! `patchbay.toml`: who a mod is, what it needs and what it can do.

mod read;

use crate::diagnostic::{Diagnostic, SourceFile, codes};
use crate::internet;
use crate::package::check_path;
use crate::steam::is_build_id;
use crate::version::{Requirement, Version};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::ops::Range;
use std::path::Path;
use std::str::FromStr;
use std::sync::Arc;

pub const FILE_NAME: &str = "patchbay.toml";

/// Players filter the store by these.
pub const TAGS: &[&str] = &[
    "audio", "charts", "content", "controls", "fix", "gameplay", "library", "practice", "stage",
    "tools", "ui", "visual",
];

/// `author.name`, unique in the registry and permanent.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct ModId(String);

impl ModId {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn author(&self) -> &str {
        self.0.split_once('.').expect("checked when created").0
    }
}

impl FromStr for ModId {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let side = |part: &str| {
            (2..=32).contains(&part.len())
                && part.starts_with(|c: char| c.is_ascii_lowercase())
                && part
                    .bytes()
                    .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_'))
        };
        match text.split_once('.') {
            Some((author, name)) if side(author) && side(name) => Ok(Self(text.to_owned())),
            _ => Err(format!(
                "`{text}` is not a mod id; an id is `author.name`, both 2 to 32 lower-case \
                 letters, digits or `_`, starting with a letter"
            )),
        }
    }
}

impl fmt::Display for ModId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for ModId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(D::Error::custom)
    }
}

/// Who has to have a mod when friends play together.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    /// Only the player who wants it. It works in every party.
    #[default]
    Client,
    /// Everybody: it changes what is played. In a party without it, it is switched off.
    Lobby,
}

impl Side {
    pub const ALL: [Self; 2] = [Self::Client, Self::Lobby];

    pub fn name(self) -> &'static str {
        match self {
            Self::Client => "client",
            Self::Lobby => "lobby",
        }
    }

    /// One sentence for the player.
    pub fn description(self) -> &'static str {
        match self {
            Self::Client => "Only you need it",
            Self::Lobby => "Everyone in the party needs it",
        }
    }
}

impl FromStr for Side {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|side| side.name() == text)
            .ok_or_else(|| format!("`{text}` is not a side; a mod is `client` or `lobby`"))
    }
}

impl fmt::Display for Side {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The checked contents of `patchbay.toml`. The order of the fields is the canonical JSON form,
/// which is hashed, so it must not change.
///
/// Values read from JSON have valid ids, versions and requirements; call [`Manifest::check`] for
/// the remaining rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub id: ModId,
    pub name: String,
    pub version: Version,
    pub description: String,
    pub authors: Vec<String>,
    pub license: Option<String>,
    pub website: Option<String>,
    pub tags: Vec<String>,
    pub side: Side,
    /// Path in the package.
    pub icon: String,
    pub readme: String,
    /// Absent for mods that only contain content.
    pub code: Option<ManifestCode>,
    pub dependencies: BTreeMap<ModId, Requirement>,
    pub optional: BTreeMap<ModId, Requirement>,
    pub conflicts: BTreeMap<ModId, Conflict>,
    pub game: ManifestGame,
    /// Absent for mods that do not use the internet. Left out then, so that the hashes of older
    /// packages stay the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub internet: Option<ManifestInternet>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestCode {
    pub main: String,
    pub libraries: Vec<String>,
    /// Always empty. It is here because packages have it, and their hashes must stay the same.
    pub abilities: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conflict {
    pub version: Requirement,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestGame {
    /// Version of the mod API.
    pub patchbay: Requirement,
    /// Builds of the game the author tested, see [`crate::steam::BuildHashes::id`]. Information
    /// only.
    pub builds: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestInternet {
    /// The sites it connects to, see [`internet::check_host`].
    pub hosts: Vec<String>,
}

impl Manifest {
    /// Shortcut for [`ManifestFile::parse`] when positions are not needed later.
    pub fn parse(text: &str) -> Result<Self, Vec<Diagnostic>> {
        ManifestFile::parse(text, FILE_NAME).map(|file| file.manifest)
    }

    /// The canonical form: the same manifest always gives the same bytes.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("a manifest is always valid JSON")
    }

    /// Every DLL the mod brings, the main one first.
    pub fn dlls(&self) -> impl Iterator<Item = &str> {
        self.code
            .iter()
            .flat_map(|code| std::iter::once(&code.main).chain(&code.libraries))
            .map(String::as_str)
    }

    /// The sites it connects to.
    pub fn hosts(&self) -> &[String] {
        self.internet
            .as_ref()
            .map_or(&[], |internet| &internet.hosts)
    }

    /// The rules that types do not express already.
    pub fn check(&self) -> Result<(), Vec<Diagnostic>> {
        let mut found = Vec::new();
        self.find_problems(&mut |_, problem| found.push(problem));
        if found.is_empty() { Ok(()) } else { Err(found) }
    }

    fn find_problems(&self, report: &mut dyn FnMut(Place, Diagnostic)) {
        let mut text = |place: Place, what: &str, value: &str, limit: usize| {
            let length = value.chars().count();
            let problem = if value.trim().is_empty() {
                format!("{what} is empty")
            } else if length > limit {
                format!("{what} has {length} characters, at most {limit} are possible")
            } else if value.trim() != value {
                format!("{what} starts or ends with a space")
            } else if value.chars().any(is_confusing) {
                format!("{what} contains line breaks or invisible characters")
            } else {
                return;
            };
            report(place, Diagnostic::new(&codes::TEXT_LENGTH, problem));
        };
        text(Place::key("mod", "name"), "the name", &self.name, 64);
        text(
            Place::key("mod", "description"),
            "the description",
            &self.description,
            200,
        );
        for (index, author) in self.authors.iter().enumerate() {
            text(
                Place::item("mod", "authors", index),
                "the author's name",
                author,
                64,
            );
        }
        for (id, conflict) in &self.conflicts {
            if let Some(reason) = &conflict.reason {
                text(
                    Place::key("conflicts", id.as_str()),
                    "the reason",
                    reason,
                    200,
                );
            }
        }
        if self.authors.is_empty() || self.authors.len() > 16 {
            report(
                Place::key("mod", "authors"),
                Diagnostic::new(&codes::TEXT_LENGTH, "a mod has 1 to 16 authors"),
            );
        }
        if let Some(license) = self.license.as_deref().filter(|text| !is_spdx(text)) {
            report(
                Place::key("mod", "license"),
                Diagnostic::new(
                    &codes::LICENSE,
                    format!("`{license}` is not an SPDX licence expression"),
                )
                .help("use a short identifier such as `MIT`, or leave the key out"),
            );
        }
        if let Some(website) = self
            .website
            .as_deref()
            .filter(|text| !is_https_address(text))
        {
            report(
                Place::key("mod", "website"),
                Diagnostic::new(
                    &codes::WEBSITE,
                    format!("`{website}` is not a complete https address"),
                ),
            );
        }
        for (index, tag) in self.tags.iter().enumerate() {
            let place = Place::item("mod", "tags", index);
            if !TAGS.contains(&tag.as_str()) {
                let problem =
                    Diagnostic::new(&codes::TAG, format!("`{tag}` is not one of the tags"))
                        .suggest(tag, TAGS.iter().copied())
                        .note(format!("the tags are {}", TAGS.join(", ")));
                report(place, problem);
            } else if self.tags[..index].contains(tag) {
                report(
                    place,
                    Diagnostic::new(&codes::TAG, format!("`{tag}` is listed twice")),
                );
            }
        }
        if self.tags.len() > 5 {
            let problem = Diagnostic::new(&codes::TAG, "a mod can have at most 5 tags");
            report(Place::key("mod", "tags"), problem);
        }
        if self
            .code
            .as_ref()
            .is_some_and(|code| !code.abilities.is_empty())
        {
            report(
                Place::item("code", "abilities", 0),
                Diagnostic::new(&codes::ABILITIES, "a mod cannot ask for more than the game")
                    .help("remove `abilities`; `patchbay build` says what to use instead"),
            );
        }
        self.find_host_problems(report);
        self.find_path_problems(report);
        self.find_relation_problems(report);
        for (index, build) in self.game.builds.iter().enumerate() {
            if !is_build_id(build) {
                report(
                    Place::item("game", "builds", index),
                    Diagnostic::new(
                        &codes::BUILD_ID,
                        format!("`{build}` is not the id of a game build"),
                    ),
                );
            }
        }
    }

    fn find_host_problems(&self, report: &mut dyn FnMut(Place, Diagnostic)) {
        let Some(ManifestInternet { hosts }) = &self.internet else {
            return;
        };
        for (index, host) in hosts.iter().enumerate() {
            let problem = match internet::check_host(host) {
                Err(problem) => {
                    Diagnostic::new(&codes::HOST, problem).help("for example \"api.twitch.tv\"")
                }
                Ok(()) if hosts[..index].contains(host) => {
                    Diagnostic::new(&codes::HOST, format!("`{host}` is listed twice"))
                }
                Ok(()) => continue,
            };
            report(Place::item("internet", "hosts", index), problem);
        }
        let problem = if hosts.is_empty() {
            Diagnostic::new(&codes::HOST, "the list of sites is empty")
                .help("remove [internet] if the mod does not use the internet")
        } else if hosts.len() > internet::MAX_HOSTS {
            let most = internet::MAX_HOSTS;
            Diagnostic::new(
                &codes::HOST,
                format!("a mod can connect to at most {most} sites"),
            )
        } else {
            return;
        };
        report(Place::key("internet", "hosts"), problem);
    }

    fn find_path_problems(&self, report: &mut dyn FnMut(Place, Diagnostic)) {
        let mut path = |place: Place, value: &str, extension: &str| {
            let problem = match check_path(value) {
                Err(problem) => problem,
                Ok(()) if !value.to_ascii_lowercase().ends_with(extension) => {
                    format!("`{value}` does not end in `{extension}`")
                }
                Ok(()) => return,
            };
            report(place, Diagnostic::new(&codes::FILE_PATH, problem));
        };
        path(Place::key("mod", "icon"), &self.icon, ".png");
        path(Place::key("mod", "readme"), &self.readme, ".md");
        let Some(code) = &self.code else { return };
        path(Place::key("code", "main"), &code.main, ".dll");
        for (index, library) in code.libraries.iter().enumerate() {
            path(Place::item("code", "libraries", index), library, ".dll");
        }

        // Assemblies are found by file name, so two of them cannot share one.
        let file_name = |path: &str| path.rsplit('/').next().unwrap_or(path).to_lowercase();
        let mut seen: Vec<String> = Vec::new();
        for (index, dll) in self.dlls().enumerate() {
            let place = match index {
                0 => Place::key("code", "main"),
                _ => Place::item("code", "libraries", index - 1),
            };
            let name = file_name(dll);
            let problem = if RESERVED_DLLS.contains(&name.as_str()) {
                format!("`{dll}` has the name of a part of Patchbay or the game")
            } else if seen.contains(&name) {
                format!("two DLLs are called `{name}`")
            } else {
                seen.push(name);
                continue;
            };
            report(place, Diagnostic::new(&codes::FILE_PATH, problem));
        }
    }

    fn find_relation_problems(&self, report: &mut dyn FnMut(Place, Diagnostic)) {
        let relations = (self.dependencies.keys().map(|id| ("dependencies", id)))
            .chain(self.optional.keys().map(|id| ("optional", id)))
            .chain(self.conflicts.keys().map(|id| ("conflicts", id)));
        let mut seen: BTreeMap<&ModId, &str> = BTreeMap::new();
        for (section, id) in relations {
            let problem = if *id == self.id {
                "the mod lists itself".to_owned()
            } else if let Some(other) = seen.insert(id, section) {
                format!("`{id}` is listed in both [{other}] and [{section}]")
            } else {
                continue;
            };
            report(
                Place::key(section, id.as_str()),
                Diagnostic::new(&codes::SELF_REFERENCE, problem),
            );
        }
    }
}

const RESERVED_DLLS: &[&str] = &[
    "assembly-csharp.dll",
    "gameassembly.dll",
    "patchbay.dll",
    "patchbay.game.dll",
    "patchbay.runtime.dll",
    "stagetour.dll",
    "unityplayer.dll",
    "version.dll",
];

/// Line breaks, control characters, and marks that make text read differently from what it is.
pub fn is_confusing(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

/// Whether a page can be shown to players as it is and be opened in the browser.
pub fn is_https_address(text: &str) -> bool {
    let Some(rest) = text.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let allowed = |c: char| c.is_ascii_graphic() && !matches!(c, '"' | '<' | '>' | '\\' | '`');
    text.len() <= 300
        && text.chars().all(allowed)
        && host.contains('.')
        && !host.starts_with('.')
        // `https://good.example@bad.example` leads to the second.
        && !host.contains('@')
}

/// Checks the shape of the expression; the list of licences grows too often to embed it.
fn is_spdx(text: &str) -> bool {
    let spaced = text.replace('(', " ( ").replace(')', " ) ");
    let (mut depth, mut expects_name) = (0, true);
    for word in spaced.split_whitespace() {
        match word {
            "(" if expects_name => depth += 1,
            ")" if !expects_name && depth > 0 => depth -= 1,
            "AND" | "OR" | "WITH" if !expects_name => expects_name = true,
            "AND" | "OR" | "WITH" | "(" | ")" => return false,
            name => {
                let valid = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'+');
                if !expects_name || !name.bytes().all(valid) {
                    return false;
                }
                expects_name = false;
            }
        }
    }
    depth == 0 && !expects_name && text.len() <= 100
}

/// A value in the manifest: section, key, and position if the value is a list.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Place(String, String, Option<usize>);

impl Place {
    fn key(section: &str, key: &str) -> Self {
        Self(section.to_owned(), key.to_owned(), None)
    }

    fn item(section: &str, key: &str, index: usize) -> Self {
        Self(section.to_owned(), key.to_owned(), Some(index))
    }
}

/// A manifest that still knows where each value was written.
#[derive(Debug, Clone)]
pub struct ManifestFile {
    pub manifest: Manifest,
    pub source: Arc<SourceFile>,
    places: HashMap<Place, Range<usize>>,
}

impl ManifestFile {
    /// Reports every problem it can find, not just the first. `name` appears in messages.
    pub fn parse(text: &str, name: &str) -> Result<Self, Vec<Diagnostic>> {
        read::parse(text, name)
    }

    /// Reads `patchbay.toml` from a mod's folder.
    pub fn read(folder: &Path) -> Result<Self, Vec<Diagnostic>> {
        let path = folder.join(FILE_NAME);
        if !path.is_file() {
            return Err(vec![
                Diagnostic::new(
                    &codes::MANIFEST_NOT_FOUND,
                    format!("there is no {FILE_NAME} in {}", folder.display()),
                )
                .help("check the folder, or create a mod with `patchbay new`"),
            ]);
        }
        let bytes = crate::files::read(&path).map_err(|problem| vec![problem])?;
        let text = String::from_utf8(bytes).map_err(|_| {
            vec![Diagnostic::new(
                &codes::MANIFEST_SYNTAX,
                format!("{} is not UTF-8 text", path.display()),
            )]
        })?;
        Self::parse(&text, &path.to_string_lossy())
    }

    /// Points a diagnostic at a value, for example `("code", "abilities", Some(0))`. Without such
    /// a value the diagnostic stays as it is.
    pub fn locate(
        &self,
        diagnostic: Diagnostic,
        section: &str,
        key: &str,
        index: Option<usize>,
    ) -> Diagnostic {
        match self
            .places
            .get(&Place(section.to_owned(), key.to_owned(), index))
        {
            Some(bytes) => diagnostic.at(&self.source, self.source.span(bytes.clone())),
            None => diagnostic,
        }
    }
}
