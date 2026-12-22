//! What a pull request changes, and whether its author may do that.
//!
//! It answers the questions a machine can answer. Whether a mod is any good, or friendly, is up to
//! people; see `REVIEWING.md` in the registry.

use crate::build::check_identity;
use crate::repository::{Accounts, Allowance, check_spelling, parse_location, read_toml};
use crate::{Examiner, Repository, Submission, SubmittedVersion, refused};
use patchbay_core::diagnostic::{Diagnostic, codes};
use patchbay_core::registry::Timestamp;
use patchbay_core::{Manifest, ModId, Requirement, Task, files, internet};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::time::Duration;

/// Clocks differ a little, and so do time zones people forget about.
const CLOCK_TOLERANCE: Duration = Duration::from_secs(24 * 60 * 60);

/// By the first part of a mod's id.
pub(crate) type Authors = BTreeMap<String, Accounts>;

/// The GitHub account that opened a pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Submitter {
    pub name: String,
    pub id: u64,
}

impl Submitter {
    pub(crate) fn is_among(&self, accounts: &Accounts) -> bool {
        accounts.values().any(|id| *id == self.id)
    }

    /// The line for a new author in `authors.toml`.
    fn line(&self, author: &str) -> String {
        format!("{author} = {{ {} = {} }}", self.name, self.id)
    }
}

/// A pull request that follows the rules.
#[derive(Debug, Default)]
pub struct Review {
    /// What it does, as sentences for the maintainers.
    pub summary: Vec<String>,
    pub remarks: Vec<Diagnostic>,
}

/// Compares the repository as it is with the proposed one.
pub fn review(
    base: &Repository,
    proposed: &Repository,
    submitter: &Submitter,
    examiner: &Examiner,
    now: Timestamp,
    task: Task,
) -> Result<Review, Vec<Diagnostic>> {
    let one = |problem| vec![problem];
    let mut review = Review::default();
    let mut problems = Vec::new();

    // As it is, not as proposed: nobody makes himself a maintainer.
    let is_maintainer = submitter.is_among(&base.settings().maintainers);
    let known = base.authors().map_err(one)?;
    let authors = proposed.authors().map_err(one)?;
    let taken: BTreeSet<String> = base
        .submissions()
        .map_err(one)?
        .iter()
        .map(|submitted| submitted.id.author().to_owned())
        .collect();
    problems.extend(if is_maintainer {
        describe_authors(&known, &authors, &mut review);
        Vec::new()
    } else {
        check_authors(&known, &authors, &taken, submitter, &mut review)
    });
    let owns = |id: &ModId| {
        // Adding oneself to a known author has to be approved before it counts.
        let accounts = known.get(id.author()).or_else(|| authors.get(id.author()));
        is_maintainer || accounts.is_some_and(|accounts| submitter.is_among(accounts))
    };

    for path in changed_files(base.folder(), proposed.folder()).map_err(one)? {
        if let Err(problem) = check_spelling(&path) {
            problems.push(problem);
            continue;
        }
        if path == "authors.toml" {
            continue;
        }
        let Some((id, version)) = parse_location(&path) else {
            if path.starts_with("mods/") {
                problems.push(refused(format!(
                    "{path} is not named like mods/zoe.glow/1.0.0.toml"
                )));
            } else {
                review.summary.push(format!(
                    "{path} changes, which a maintainer has to approve."
                ));
            }
            continue;
        };
        if !owns(&id) {
            let author = id.author();
            let help = if authors.contains_key(author) {
                format!("only the people listed for `{author}` in authors.toml may submit its mods")
            } else if taken.contains(author) {
                format!("only a maintainer can add `{author}` to authors.toml again")
            } else {
                format!("add a line `{}` to authors.toml", submitter.line(author))
            };
            problems.push(refused(format!("{} may not submit {id}", submitter.name)).help(help));
            continue;
        }
        let read = |repository: &Repository| -> Result<Option<Submission>, Diagnostic> {
            let file = repository.folder().join(&path);
            file.is_file().then(|| read_toml(&file)).transpose()
        };
        let result = match (read(base), read(proposed)) {
            (Err(problem), _) | (_, Err(problem)) => Err(one(problem)),
            (Ok(before), Ok(Some(submission))) => {
                let submitted = SubmittedVersion {
                    id,
                    version,
                    submission,
                };
                match before {
                    Some(before) => check_change(&submitted, &before, &mut review).map_err(one),
                    None => {
                        let new = New {
                            repository: proposed,
                            authors: &authors,
                            examiner,
                            now,
                        };
                        new.check(&submitted, &mut review, task)
                    }
                }
            }
            (Ok(_), Ok(None)) if is_maintainer => {
                review.summary.push(format!("{id} {version} is deleted."));
                Ok(())
            }
            (Ok(_), Ok(None)) => Err(one(refused(format!("{path} was deleted"))
                .help("published versions stay; set `yanked = true` in the file to withdraw it"))),
        };
        problems.extend(result.err().unwrap_or_default());
    }
    if problems.is_empty() {
        Ok(review)
    } else {
        Err(problems)
    }
}

/// Authors may add themselves under a new name. Everything else is for maintainers.
fn check_authors(
    before: &Authors,
    after: &Authors,
    taken: &BTreeSet<String>,
    submitter: &Submitter,
    review: &mut Review,
) -> Vec<Diagnostic> {
    let mut problems = Vec::new();
    for (author, accounts) in after {
        let is_alone = accounts.len() == 1
            && accounts
                .keys()
                .all(|name| name.eq_ignore_ascii_case(&submitter.name))
            && submitter.is_among(accounts);
        match before.get(author) {
            Some(known) if known == accounts => {}
            Some(_) => review.summary.push(format!(
                "Who may submit mods of `{author}` changes, which a maintainer has to approve."
            )),
            // Whoever gets this name could send updates to the players of these mods.
            None if taken.contains(author) => problems.push(
                refused(format!("the registry has mods of `{author}` already"))
                    .help("choose another name; only a maintainer can add this one again"),
            ),
            None if is_alone => {
                review
                    .summary
                    .push(format!("{} becomes the author `{author}`.", submitter.name));
            }
            None => problems.push(
                refused(format!(
                    "`{author}` in authors.toml is not {} alone",
                    submitter.name
                ))
                .help(format!("write `{}`", submitter.line(author))),
            ),
        }
    }
    for author in before.keys().filter(|author| !after.contains_key(*author)) {
        problems.push(refused(format!("`{author}` disappeared from authors.toml")));
    }
    problems
}

fn describe_authors(before: &Authors, after: &Authors, review: &mut Review) {
    let changed = before
        .keys()
        .chain(after.keys())
        .collect::<BTreeSet<_>>()
        .into_iter();
    for author in changed.filter(|author| before.get(*author) != after.get(*author)) {
        let names = |accounts: &Accounts| accounts.keys().cloned().collect::<Vec<_>>().join(", ");
        review.summary.push(match after.get(author).map(names) {
            None => format!("`{author}` disappears from authors.toml."),
            Some(names) if names.is_empty() => format!("Nobody may submit mods of `{author}`."),
            Some(names) => format!("Mods of `{author}` may be submitted by {names}."),
        });
    }
}

/// Not even maintainers change what was published: somebody may have it already.
fn check_change(
    submitted: &SubmittedVersion,
    before: &Submission,
    review: &mut Review,
) -> Result<(), Diagnostic> {
    let SubmittedVersion {
        id,
        version,
        submission,
    } = submitted;
    if (Submission {
        yanked: before.yanked,
        ..submission.clone()
    }) != *before
    {
        return Err(
            refused(format!("{id} {version} is published and must not change"))
                .help("submit a new version instead; only `yanked` may be changed later"),
        );
    }
    let does = if submission.yanked {
        "is withdrawn"
    } else {
        "is offered again"
    };
    review.summary.push(format!("{id} {version} {does}."));
    Ok(())
}

/// What a new version is compared with.
struct New<'a> {
    repository: &'a Repository,
    authors: &'a Authors,
    examiner: &'a Examiner,
    now: Timestamp,
}

impl New<'_> {
    fn check(
        &self,
        submitted: &SubmittedVersion,
        review: &mut Review,
        task: Task,
    ) -> Result<(), Vec<Diagnostic>> {
        let one = |problem| vec![problem];
        let SubmittedVersion {
            id,
            version,
            submission,
        } = submitted;
        if submission.published > self.now.plus(CLOCK_TOLERANCE) {
            let problem = format!(
                "{id} {version} says it was published {}",
                submission.published
            );
            let help = format!("write today's date: {}", self.now);
            return Err(one(refused(problem).help(help)));
        }
        if submission
            .url
            .as_ref()
            .is_some_and(|url| !url.starts_with("https://"))
        {
            let problem = format!("the address of {id} {version} does not start with https://");
            return Err(one(refused(problem)));
        }
        let what = format!("Downloading {id} {version}");
        let path = self
            .repository
            .package(submission, &what, &mut Allowance::default(), task)
            .map_err(one)?;
        let find =
            |id: &ModId, requirement: &Requirement| self.repository.find(id, requirement, task);
        let examined = self.examiner.examine(&path, &find, task)?;
        let manifest = &examined.package.manifest.manifest;
        check_identity(submitted, manifest).map_err(one)?;
        let examined = examined.check_works()?;
        let manifest = &examined.package.manifest.manifest;
        review.summary.push(format!(
            "New: {} ({id}) {version}, a {} mod by {}: \"{}\".",
            manifest.name,
            manifest.side,
            manifest.authors.join(", "),
            manifest.description
        ));
        review.summary.extend(internet::describe(manifest.hosts()));
        let borrowed = borrowed_names(self.authors, manifest).into_iter();
        review
            .summary
            .extend(borrowed.map(|line| format!("ATTENTION: {line}")));
        review.remarks.extend(examined.remarks);
        Ok(())
    }
}

/// Only letters and digits, in lower case: what makes two names look alike.
pub(crate) fn plain(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Players see the names in the manifest, not the id. Anybody can write anything there.
pub(crate) fn borrowed_names(authors: &Authors, manifest: &Manifest) -> Vec<String> {
    let own = authors.get(manifest.id.author());
    let is_same = |accounts: &Accounts| {
        own.is_some_and(|own| {
            accounts
                .values()
                .any(|id| own.values().any(|own| own == id))
        })
    };
    let others = authors
        .iter()
        .filter(|(author, accounts)| author.as_str() != manifest.id.author() && !is_same(accounts));
    let mut found = Vec::new();
    for (author, accounts) in others {
        let names = || accounts.keys().chain([author]).map(|name| plain(name));
        for shown in manifest
            .authors
            .iter()
            .filter(|shown| names().any(|n| n == plain(shown)))
        {
            found.push(format!(
                "players see \"{shown}\" as its author, but in authors.toml `{author}` is somebody else."
            ));
        }
    }
    found
}

/// Paths with `/` of files that are new, different or gone. Git's own folder is left out.
fn changed_files(base: &Path, proposed: &Path) -> Result<BTreeSet<String>, Diagnostic> {
    let (before, after) = (hashes(base)?, hashes(proposed)?);
    let paths = before.keys().chain(after.keys());
    Ok(paths
        .filter(|path| before.get(*path) != after.get(*path))
        .cloned()
        .collect())
}

fn hashes(folder: &Path) -> Result<BTreeMap<String, String>, Diagnostic> {
    fn walk(
        folder: &Path,
        prefix: &str,
        found: &mut BTreeMap<String, String>,
    ) -> Result<(), Diagnostic> {
        let fail = |error: std::io::Error| files::access_error("read", folder, &error);
        for entry in fs::read_dir(folder).map_err(fail)? {
            let entry = entry.map_err(fail)?;
            let path = format!("{prefix}{}", entry.file_name().to_string_lossy());
            if path == ".git" {
                continue;
            }
            // Of the link itself, not of what it leads to: that could be any file of this computer.
            let kind = entry.file_type().map_err(fail)?;
            if kind.is_dir() {
                walk(&entry.path(), &format!("{path}/"), found)?;
            } else if kind.is_file() {
                let sha256 = files::sha256_file(&entry.path(), "Comparing files", Task::quiet())?;
                found.insert(path, sha256);
            } else {
                return Err(Diagnostic::new(
                    &codes::PACKAGE_LINK,
                    format!("{path} is a link"),
                ));
            }
        }
        Ok(())
    }
    let mut found = BTreeMap::new();
    walk(folder, "", &mut found)?;
    Ok(found)
}
