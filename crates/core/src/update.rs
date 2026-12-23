//! A newer Patchbay in the place of the one that runs.
//!
//! GitHub says which release is the newest, and how large its file is and what SHA-256 it has.
//! [`find`] asks for that, and [`Program::replace`] downloads the file, checks it and lets it take
//! the place of this program.

#[cfg(windows)]
mod program;
#[cfg(all(test, windows))]
mod tests;

#[cfg(windows)]
pub use program::{Program, say_ready};

use crate::diagnostic::Diagnostic;
use crate::files;
use crate::registry::{Fetch, HttpSource, Source};
use crate::task::Task;
use crate::version::{Version, parse_version};
use serde::Deserialize;

const REPOSITORY: &str = "TwoPlayz/Patchbay-Launcher";
/// The one file of a release that players need. The first release did not have it.
const FILE: &str = "Patchbay.exe";
const MAX_ANSWER: u64 = 4 << 20;
/// Several times as large as a release is.
const MAX_PROGRAM: u64 = 512 << 20;

/// A release that is newer than this program and can take its place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    /// What is new, in Markdown.
    pub notes: String,
    pub address: String,
    pub size: u64,
    pub sha256: String,
}

impl Release {
    /// Where people can download it themselves.
    pub fn page(&self) -> String {
        format!(
            "https://github.com/{REPOSITORY}/releases/tag/v{}",
            self.version
        )
    }

    /// Nothing if it is not newer, or if anything is missing that makes the download safe.
    fn read(answer: &[u8], current: &Version) -> Option<Self> {
        let answer: Answer = serde_json::from_slice(answer).ok()?;
        let version = parse_version(answer.tag_name.strip_prefix('v')?).ok()?;
        let is_finished = !answer.draft && !answer.prerelease && version.pre.is_empty();
        if !is_finished || version <= *current {
            return None;
        }
        let file = answer.assets.into_iter().find(|file| file.name == FILE)?;
        let digest = file.digest?;
        let sha256 = digest.strip_prefix("sha256:")?;
        let is_usable = files::is_sha256(sha256)
            && (1..=MAX_PROGRAM).contains(&file.size)
            && is_download(&file.browser_download_url);
        is_usable.then(|| Self {
            version,
            notes: answer.body.unwrap_or_default(),
            address: file.browser_download_url,
            size: file.size,
            sha256: sha256.to_owned(),
        })
    }
}

/// The part of GitHub's answer that matters.
#[derive(Deserialize)]
struct Answer {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    body: Option<String>,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    /// `sha256:` and the hash. GitHub computes it.
    digest: Option<String>,
    browser_download_url: String,
}

/// Where releases come from. Nothing about the player is in a request, only the version of Patchbay.
pub fn github() -> Result<HttpSource, Diagnostic> {
    HttpSource::only("https://api.github.com", is_github)
}

/// GitHub's own hosts. The files of a release are on one below `githubusercontent.com`, whose name has
/// changed before. The pages of users have another ending.
fn is_github(host: &str) -> bool {
    let is_below = |end: &str| host.strip_suffix(end).is_some_and(|name| !name.is_empty());
    host == "github.com" || is_below(".github.com") || is_below(".githubusercontent.com")
}

fn is_download(address: &str) -> bool {
    let rest = address.strip_prefix("https://github.com/");
    rest.is_some_and(|rest| rest.contains("/releases/download/"))
}

/// The newest release if it is newer than `current`. An error only means that nobody answered.
pub fn find(
    source: &dyn Source,
    current: &Version,
    task: Task,
) -> Result<Option<Release>, Diagnostic> {
    let fetch = Fetch {
        location: &format!("repos/{REPOSITORY}/releases/latest"),
        etag: None,
        limit: MAX_ANSWER,
        what: "Looking for a newer Patchbay",
    };
    let mut answer = Vec::new();
    source.get(&fetch, &mut answer, task)?;
    Ok(Release::read(&answer, current))
}
