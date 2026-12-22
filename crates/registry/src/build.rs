//! From the repository to the files of the website.

use crate::repository::Allowance;
use crate::{Examined, Examiner, Repository, SubmittedVersion, VERSION_FOLDER, refused};
use patchbay_core::diagnostic::{Diagnostic, Severity, codes};
use patchbay_core::files::{self, WorkFolder};
use patchbay_core::registry::{
    AdvisoryList, FORMAT, ModVersions, Publisher, Release, Root, SecretKey, Timestamp, Trust,
};
use patchbay_core::{ModId, Requirement, Task, Version};
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// What clients read first, and the only thing that is signed.
const ROOT: &str = "root.json";

/// A website without a signature. Clients do not accept it before [`sign`].
#[derive(Debug)]
pub struct Built {
    /// `<site>/v1`
    pub folder: PathBuf,
    pub versions: usize,
    /// Versions that do not work with a build, and withdrawn ones that are not listed any more.
    pub remarks: Vec<Diagnostic>,
    /// Why some versions are missing that should be there. The website is good without them, and
    /// whoever has them installed keeps them.
    pub left_out: Vec<Diagnostic>,
}

/// Checks everything and writes `<site>/v1`. An earlier website there is replaced once the new one
/// is complete.
///
/// A version with a problem is left out: neither a mod nor the server it lies on may keep the
/// others, and above all the advisories, from reaching the players.
pub fn build(
    repository: &Repository,
    examiner: &Examiner,
    site: &Path,
    now: Timestamp,
    task: Task,
) -> Result<Built, Vec<Diagnostic>> {
    build_within(Allowance::default(), repository, examiner, site, now, task)
}

/// `allowance` is what the downloads for each author may take.
pub(crate) fn build_within(
    allowance: Allowance,
    repository: &Repository,
    examiner: &Examiner,
    site: &Path,
    now: Timestamp,
    task: Task,
) -> Result<Built, Vec<Diagnostic>> {
    let one = |problem| vec![problem];
    let target = site.join(VERSION_FOLDER);
    if target.exists() && !target.join("registry.json").is_file() {
        let problem = format!(
            "{} exists, but is not a website of a registry",
            target.display()
        );
        return Err(one(refused(problem).help("choose another folder")));
    }
    files::create_folder(site).map_err(one)?;
    let work = WorkFolder::new(site).map_err(one)?;
    let settings = repository.settings();
    let publisher = Publisher::create(work.path(), &settings.name, settings.api_url.clone(), now)
        .map_err(one)?;
    for build in repository.games().map_err(one)? {
        let (info, index) = repository.game(&build).map_err(one)?;
        publisher
            .add_game(&build, &info.steam_build, &info.version, &index)
            .map_err(one)?;
    }
    let advisories = repository.advisories().map_err(one)?;
    for advisory in &advisories.advisories {
        publisher.revoke(advisory.clone()).map_err(one)?;
    }

    let reviewed = repository.reviewed().map_err(one)?;
    let submissions = repository.submissions().map_err(one)?;
    let mut built = Built {
        folder: target,
        versions: 0,
        remarks: Vec::new(),
        left_out: Vec::new(),
    };
    let packages = fetch(
        allowance,
        repository,
        &submissions,
        &advisories,
        &mut built,
        task,
    )?;
    let find = |id: &ModId, requirement: &Requirement| {
        let fits = |s: &&SubmittedVersion| s.fits(id, requirement) && s.is_offered(&advisories);
        let mut newest_first = submissions.iter().rev().filter(fits);
        Ok(newest_first.find_map(|s| packages.get(&(&s.id, &s.version)).cloned()))
    };
    for submitted in &submissions {
        let Some(package) = packages.get(&(&submitted.id, &submitted.version)) else {
            continue;
        };
        let examined = examiner.examine(package, &find, task).and_then(|examined| {
            check_identity(submitted, &examined.package.manifest.manifest).map_err(one)?;
            Ok(examined)
        });
        match examined {
            Ok(mut examined) => {
                built.remarks.append(&mut examined.remarks);
                let trust = match reviewed.contains(&submitted.submission.sha256) {
                    true => Trust::Reviewed,
                    false => Trust::Checked,
                };
                publish(
                    &publisher,
                    work.path(),
                    package,
                    submitted,
                    examined,
                    trust,
                    task,
                )?;
                built.versions += 1;
            }
            Err(problems) => built.leave_out(submitted, &advisories, problems)?,
        }
    }

    let target = &built.folder;
    if target.exists() {
        std::fs::remove_dir_all(target)
            .map_err(|error| one(files::access_error("replace", target, &error)))?;
    }
    work.move_to(target).map_err(one)?;
    Ok(built)
}

type Packages<'a> = BTreeMap<(&'a ModId, &'a Version), PathBuf>;

/// All packages, before the first one is examined: mods use the DLLs of others.
fn fetch<'a>(
    allowance: Allowance,
    repository: &Repository,
    submissions: &'a [SubmittedVersion],
    advisories: &AdvisoryList,
    built: &mut Built,
    task: Task,
) -> Result<Packages<'a>, Vec<Diagnostic>> {
    let mut packages = BTreeMap::new();
    let mut left: BTreeMap<&str, Allowance> = BTreeMap::new();
    // If the time for an author is over, the old versions are the ones to miss.
    let mut newest_first: Vec<_> = submissions.iter().collect();
    newest_first.sort_by_key(|submitted| Reverse(submitted.submission.published));
    for submitted in newest_first {
        let SubmittedVersion {
            id,
            version,
            submission,
        } = submitted;
        // Nobody gets it any more, so it does not matter whether its server still has it.
        if submission.url.is_some() && !submitted.is_offered(advisories) {
            let problem = refused(format!(
                "{id} {version} is withdrawn and not listed any more"
            ));
            built.remarks.push(problem.severity(Severity::Note));
            continue;
        }
        let left = left.entry(id.author()).or_insert(allowance);
        let what = format!("Downloading {id} {version}");
        match repository.package(submission, &what, left, task) {
            Ok(path) => drop(packages.insert((id, version), path)),
            Err(problem) => built.leave_out(submitted, advisories, vec![problem])?,
        }
    }
    Ok(packages)
}

impl Built {
    /// Only fails if the work was cancelled.
    fn leave_out(
        &mut self,
        submitted: &SubmittedVersion,
        advisories: &AdvisoryList,
        problems: Vec<Diagnostic>,
    ) -> Result<(), Vec<Diagnostic>> {
        if problems
            .iter()
            .any(|problem| problem.code == &codes::CANCELLED)
        {
            return Err(problems);
        }
        let SubmittedVersion { id, version, .. } = submitted;
        let problems = problems.into_iter();
        let problems = problems.map(|p| p.note(format!("so {id} {version} is left out")));
        if submitted.is_offered(advisories) {
            let help = format!(
                "if it cannot be repaired, withdraw it with `patchbay registry yank {id} {version}`"
            );
            self.left_out
                .extend(problems.map(|problem| problem.help(&*help)));
        } else {
            self.remarks
                .extend(problems.map(|problem| problem.severity(Severity::Note)));
        }
        Ok(())
    }
}

fn publish(
    publisher: &Publisher,
    folder: &Path,
    package: &Path,
    submitted: &SubmittedVersion,
    examined: Examined,
    trust: Trust,
    task: Task,
) -> Result<(), Vec<Diagnostic>> {
    let one = |problem| vec![problem];
    let SubmittedVersion {
        id,
        version,
        submission,
    } = submitted;
    let release = Release {
        trust,
        games: examined.games.clone(),
        published: submission.published,
    };
    let entry = publisher.publish(package, release, task)?;
    if let Some(url) = &submission.url {
        link(folder, &entry.url, &format!("mods/{id}.json"), url).map_err(one)?;
    }
    if submission.yanked {
        publisher.yank(id, version, true).map_err(one)?;
    }
    // Once more in one place: before a start, clients only look there.
    for (build, result) in examined.games {
        publisher
            .set_compatibility(&build, id, version, result)
            .map_err(one)?;
    }
    Ok(())
}

/// The path of a submission is what people read in a pull request, so it must tell the truth.
pub(crate) fn check_identity(
    submitted: &SubmittedVersion,
    manifest: &patchbay_core::Manifest,
) -> Result<(), Diagnostic> {
    let SubmittedVersion { id, version, .. } = submitted;
    if manifest.id == *id && manifest.version == *version {
        return Ok(());
    }
    Err(refused(format!(
        "{} leads to a package of {} {}",
        Repository::submission_file(id, version),
        manifest.id,
        manifest.version
    )))
}

/// Replaces the copy the publisher made with the author's address.
fn link(folder: &Path, copy: &str, list: &str, url: &str) -> Result<(), Diagnostic> {
    let path = folder.join(list);
    let mut versions: ModVersions = serde_json::from_slice(&files::read(&path)?)
        .map_err(|error| refused(format!("{list} cannot be read: {error}")))?;
    for entry in versions
        .versions
        .iter_mut()
        .filter(|entry| entry.url == copy)
    {
        entry.url = url.to_owned();
    }
    let text = serde_json::to_vec_pretty(&versions).expect("it was JSON before");
    files::write_atomic(&path, &text)?;
    let copy = folder.join(copy);
    std::fs::remove_file(&copy).map_err(|error| files::access_error("delete", &copy, &error))
}

/// Signs a built website, `<site>/v1`. Do this again before `valid_days` are over.
pub fn sign(
    folder: &Path,
    key: &SecretKey,
    now: Timestamp,
    valid_days: u32,
) -> Result<Root, Diagnostic> {
    let publisher = Publisher::open(folder)?;
    // Clients refuse a state with a smaller number than they have seen. The website is built from
    // nothing every time, so the number comes from the clock instead of from the previous state.
    let seconds = SystemTime::from(now)
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let path = folder.join(ROOT);
    let previous = files::read_if_there(&path)?
        .and_then(|content| serde_json::from_slice::<Root>(&content).ok())
        .map_or(0, |root| root.serial);
    let before = Root {
        format: FORMAT,
        serial: previous.max(seconds.saturating_sub(1)),
        generated: now,
        expires: now,
        files: BTreeMap::new(),
    };
    let text = serde_json::to_vec(&before).expect("plain data");
    files::write_atomic(&path, &text)?;
    publisher.sign(
        key,
        now,
        Duration::from_secs(u64::from(valid_days) * 24 * 60 * 60),
    )
}
