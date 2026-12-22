//! What the website says about a file that somebody wants to publish.
//!
//! The same checks as for a pull request, but for one file, and with an answer in every case. The website
//! publishes nothing without it, and the pull request it makes is checked again like all others.

use crate::review::{Authors, borrowed_names, plain};
use crate::{Examined, Examiner, Repository, Submitter, refused};
use patchbay_check::Mod;
use patchbay_core::diagnostic::{Diagnostic, codes};
use patchbay_core::package::{self, Package};
use patchbay_core::registry::Danger;
use patchbay_core::{Manifest, ModId, Requirement, Task, files, internet};
use serde::Serialize;
use std::path::Path;

/// Enough to see what a mod is about. The whole readme is in the package.
const MAX_README: usize = 64 << 10;
const MAX_PROBLEMS: usize = 50;
/// Names that sound as if somebody else had made or approved a mod.
const OFFICIAL: &[&str] = &["official", "patchbay", "redoctane", "stagetour"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// It can be published.
    Passed,
    /// It breaks a rule, which happens to everybody.
    NeedsFix,
    /// It has something in it that no honest mod has.
    Malicious,
}

#[derive(Debug, Serialize)]
pub struct Inspection {
    format: u32,
    pub verdict: Verdict,
    pub sha256: String,
    pub size: u64,
    /// `None` if the file is no usable package.
    #[serde(rename = "mod")]
    pub shown: Option<Shown>,
    /// Whether `authors.toml` needs a line for this account.
    pub new_author: bool,
    /// What a maintainer should look at before it is published.
    pub attention: Vec<String>,
    pub problems: Vec<Problem>,
}

/// What players will see.
#[derive(Debug, Serialize)]
pub struct Shown {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub authors: Vec<String>,
    pub side: &'static str,
    pub tags: Vec<String>,
    pub hosts: Vec<String>,
    pub website: Option<String>,
    pub readme: String,
    /// A PNG in base64.
    pub icon: String,
}

#[derive(Debug, Serialize)]
pub struct Problem {
    pub code: &'static str,
    pub severity: &'static str,
    pub title: &'static str,
    pub message: String,
    pub notes: Vec<String>,
    pub help: Vec<String>,
}

impl Shown {
    fn of(package: &Package) -> Result<Self, Diagnostic> {
        let manifest = package.manifest.manifest.clone();
        let mut readme = String::from_utf8_lossy(&package.read(&manifest.readme)?).into_owned();
        if readme.len() > MAX_README {
            let mut end = MAX_README;
            while !readme.is_char_boundary(end) {
                end -= 1;
            }
            readme.truncate(end);
        }
        Ok(Self {
            icon: base64(&package.read(&manifest.icon)?),
            readme,
            hosts: manifest.hosts().to_vec(),
            id: manifest.id.to_string(),
            name: manifest.name,
            version: manifest.version.to_string(),
            description: manifest.description,
            authors: manifest.authors,
            side: manifest.side.name(),
            tags: manifest.tags,
            website: manifest.website,
        })
    }
}

impl Problem {
    /// `file` is the place on the computer that checks, which means nothing to the author.
    fn of(problem: &Diagnostic, file: &Path) -> Self {
        let file = file.display().to_string();
        let plain = |text: &String| text.replace(&file, "the file");
        // Only the name of the source file: the rest of the path is about the author's computer.
        let place = problem
            .labels
            .iter()
            .find(|label| label.primary)
            .map(|label| {
                let name = label
                    .file
                    .name
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or_default();
                format!("it is in {name}, line {}", label.span.start.line)
            });
        Self {
            code: problem.code.id,
            severity: problem.severity.name(),
            title: problem.code.title,
            message: plain(&problem.message),
            notes: place
                .into_iter()
                .chain(problem.notes.iter().map(plain))
                .collect(),
            help: problem.help.iter().map(plain).collect(),
        }
    }
}

/// Decides about one file. An error means that the check itself could not be made, which is not the
/// fault of the mod.
pub fn inspect(
    repository: &Repository,
    submitter: &Submitter,
    examiner: &Examiner,
    file: &Path,
    task: Task,
) -> Result<Inspection, Diagnostic> {
    let mut inspection = Inspection {
        format: 1,
        verdict: Verdict::Passed,
        sha256: files::sha256_file(file, "Reading the file", task)?,
        size: std::fs::metadata(file)
            .map_err(|error| files::access_error("read", file, &error))?
            .len(),
        shown: None,
        new_author: false,
        attention: Vec::new(),
        problems: Vec::new(),
    };
    let submissions = repository.submissions()?;
    let advisories = repository.advisories()?;
    let same_file = submissions
        .iter()
        .filter(|known| known.submission.sha256 == inspection.sha256);
    let is_harmful = same_file
        .filter_map(|known| advisories.find(&known.id, &known.version))
        .any(|advisory| advisory.severity == Danger::Critical);
    if is_harmful {
        let harm = ["was removed from the list because it does harm on purpose".to_owned()];
        return Ok(inspection.refuse(&[], "the file", &harm, file));
    }
    let package = match Package::open(file, task) {
        Ok(package) => package,
        Err(problems) => {
            let problems = not_ours(problems)?;
            let harm = package::signs_of_harm(file);
            return Ok(inspection.refuse(&problems, "the file", &harm, file));
        }
    };
    let manifest = &package.manifest.manifest;
    inspection.shown = Some(Shown::of(&package)?);

    let authors = repository.authors()?;
    let mut problems = Vec::new();
    let author = manifest.id.author();
    let is_taken = submissions.iter().any(|known| known.id.author() == author);
    match authors.get(author) {
        Some(accounts) if submitter.is_among(accounts) => {}
        None if !is_taken => inspection.new_author = true,
        _ => problems.push(
            refused(format!("mods of `{author}` belong to somebody else")).help(
                "choose another first part for the id in patchbay.toml, such as your own name",
            ),
        ),
    }
    let is_known = |known: &&crate::SubmittedVersion| {
        known.id == manifest.id && known.version == manifest.version
    };
    if submissions.iter().any(|known| is_known(&known)) {
        problems.push(
            refused(format!(
                "{} {} is there already",
                manifest.id, manifest.version
            ))
            .help("published versions never change; raise the version number"),
        );
    }
    if let Some(advisory) = advisories.find(&manifest.id, &manifest.version) {
        let (id, version) = (&manifest.id, &manifest.version);
        problems.push(
            refused(format!(
                "{id} {version} may not be played: {}",
                advisory.reason
            ))
            .help("solve this, then raise the version number"),
        );
    }

    let find = |id: &ModId, requirement: &Requirement| repository.find(id, requirement, task);
    let examined = examiner
        .examine(file, &find, task)
        .and_then(Examined::check_works);
    match examined {
        Ok(examined) if problems.is_empty() => {
            let remarks = examined.remarks.iter().take(MAX_PROBLEMS);
            inspection.problems = remarks.map(|remark| Problem::of(remark, file)).collect();
            inspection.attention = look_at(
                &authors,
                &submissions,
                manifest,
                submitter,
                inspection.new_author,
            );
            Ok(inspection)
        }
        Ok(_) => Ok(inspection.refuse(&problems, "the mod", &[], file)),
        Err(found) => {
            problems.extend(not_ours(found)?);
            let harm = Mod::from_package(&package)
                .map(|subject| patchbay_check::signs_of_harm(&subject, &problems))
                .unwrap_or_default();
            Ok(inspection.refuse(&problems, "the mod", &harm, file))
        }
    }
}

impl Inspection {
    fn refuse(mut self, problems: &[Diagnostic], who: &str, harm: &[String], file: &Path) -> Self {
        self.verdict = if harm.is_empty() {
            Verdict::NeedsFix
        } else {
            Verdict::Malicious
        };
        let harm: Vec<_> = harm
            .iter()
            .map(|what| refused(format!("{who} {what}")))
            .collect();
        let all = harm.iter().chain(problems).take(MAX_PROBLEMS);
        self.problems = all.map(|problem| Problem::of(problem, file)).collect();
        self
    }
}

/// Lets problems of the mod through. A download that failed or a full disk is a problem of the check.
fn not_ours(problems: Vec<Diagnostic>) -> Result<Vec<Diagnostic>, Diagnostic> {
    let is_ours = |problem: &Diagnostic| {
        let id = problem.code.id;
        (id.starts_with("PB51") && problem.code != &codes::REGISTRY_REFUSED)
            || id.starts_with("PB6")
    };
    match problems.iter().find(|problem| is_ours(problem)) {
        Some(problem) => Err(problem.clone()),
        None => Ok(problems),
    }
}

/// Nothing here is forbidden, but a person should have seen it.
fn look_at(
    authors: &Authors,
    submissions: &[crate::SubmittedVersion],
    manifest: &Manifest,
    submitter: &Submitter,
    is_new: bool,
) -> Vec<String> {
    let mut found: Vec<String> = internet::describe(manifest.hosts()).into_iter().collect();
    found.extend(
        borrowed_names(authors, manifest)
            .into_iter()
            .map(|shown| shown.to_string()),
    );
    let own = manifest.id.author();
    if is_new {
        let others = authors
            .iter()
            .filter(|(_, accounts)| submitter.is_among(accounts));
        found.extend(others.map(|(other, _)| {
            format!(
                "This account is already the author `{other}` and takes a second name, `{own}`."
            )
        }));
        let shown = std::iter::once(own).chain(manifest.authors.iter().map(String::as_str));
        let mut names = shown.chain([manifest.name.as_str()]).map(plain);
        if let Some(name) = names.find(|name| OFFICIAL.iter().any(|known| name.contains(known))) {
            found.push(format!("The name \"{name}\" sounds official."));
        }
    }
    let (name, last) = (plain(&manifest.name), last_part(&manifest.id));
    let mut same: Vec<_> = submissions
        .iter()
        .map(|known| &known.id)
        .filter(|id| id.author() != own && (plain(last_part(id)) == name || last_part(id) == last))
        .collect();
    same.dedup();
    found.extend(
        same.iter()
            .map(|id| format!("There is already a mod with this name: {id}.")),
    );
    found
}

fn last_part(id: &ModId) -> &str {
    id.as_str().rsplit('.').next().unwrap_or_default()
}

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for part in bytes.chunks(3) {
        let at = |index: usize| u32::from(part.get(index).copied().unwrap_or_default());
        let bits = at(0) << 16 | at(1) << 8 | at(2);
        for digit in 0..4 {
            let value = bits >> (18 - 6 * digit) & 63;
            let is_there = digit <= part.len();
            text.push(if is_there {
                DIGITS[value as usize] as char
            } else {
                '='
            });
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::base64;

    #[test]
    fn base64_as_everybody_writes_it() {
        for (bytes, text) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
        ] {
            assert_eq!(base64(bytes.as_bytes()), text);
        }
        assert_eq!(base64(&[0xfb, 0xff, 0xbf]), "+/+/");
    }
}
