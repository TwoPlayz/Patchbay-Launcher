//! Commands for people who run a registry.

use crate::args::Registry;
use crate::context::{Context, absolute};
use crate::output::{Failure, Outcome, show_problems, typed, with_progress};
use patchbay_core::diagnostic::{Diagnostic, codes};
use patchbay_core::package::EXTENSION;
use patchbay_core::registry::{Advisory, PublicKey, SecretKey, Timestamp};
use patchbay_core::{ModId, Requirement, files};
use patchbay_registry::{
    self as registry, Examiner, GameInfo, Repository, Server, Submitter, VERSION_FOLDER,
};
use std::path::{Path, PathBuf};

/// For workflows, where a file would be left lying around. Not named like the variable with the public
/// key, which is compiled into releases.
const KEY_VARIABLE: &str = "PATCHBAY_REGISTRY_SECRET_KEY";

pub fn run(context: &Context, command: Registry) -> Outcome {
    let open = |folder: &Path| -> Outcome<Repository> {
        let downloads = context.home.folder().join("downloads");
        Ok(Repository::open(&absolute(folder)?, &downloads)?)
    };
    match command {
        Registry::Use { location, key } => choose(context, &location, &key),
        Registry::Init {
            folder,
            name,
            owner,
        } => {
            let folder = absolute(&folder)?;
            Repository::create(&folder, &name, &owner)?;
            println!("Created {}\n\nNext:", folder.display());
            println!("  cd {}", typed(&folder));
            println!("  patchbay registry game");
            println!("  patchbay registry keygen <a file outside of this folder>");
            println!("Write your GitHub account into registry.toml, under [maintainers].");
            println!("README.md says what to set up on GitHub.");
            Ok(())
        }
        Registry::Keygen { file } => {
            let public = registry::create_key(&file)?;
            println!("SECRET key:  {}", file.display());
            println!(
                "  Whoever has this file can publish mods to everybody who uses the registry."
            );
            println!(
                "  Never commit or send it. Keep a copy offline: without it, all users have to"
            );
            println!("  be told a new public key.");
            println!("Public key:  {public}\n  This one is for everybody.");
            Ok(())
        }
        Registry::Add {
            file,
            url,
            registry,
        } => add(context, &open(&registry.folder)?, &file, url),
        Registry::Yank {
            id,
            version,
            undo,
            registry,
        } => {
            open(&registry.folder)?.yank(&id, &version, !undo)?;
            println!(
                "{id} {version} is {}.",
                if undo { "offered again" } else { "withdrawn" }
            );
            println!("This counts after the next `patchbay registry build`.");
            Ok(())
        }
        Registry::Advisory {
            id,
            versions,
            severity,
            reason,
            registry,
        } => {
            let published = Timestamp::now();
            let severity = severity.into();
            let advisory = Advisory {
                id,
                versions,
                reason,
                severity,
                published,
            };
            warn_about(&open(&registry.folder)?, &advisory)
        }
        Registry::Game { registry } => add_game(context, &open(&registry.folder)?),
        Registry::Build {
            output,
            key,
            registry,
        } => build(
            context,
            &open(&registry.folder)?,
            &absolute(&output)?,
            key.as_deref(),
        ),
        Registry::Sign {
            site,
            key,
            registry,
        } => {
            let repository = open(&registry.folder)?;
            let key = find_key(key.as_deref())?.ok_or_else(|| {
                Failure::Message(format!(
                    "name the secret key with --key, or put it into {KEY_VARIABLE}"
                ))
            })?;
            sign(&repository, &absolute(&site)?.join(VERSION_FOLDER), &key)
        }
        Registry::Verify { location, key } => verify(&location, key),
        Registry::Serve { site, port } => serve(&absolute(&site)?, port),
        Registry::Check {
            base,
            proposed,
            submitter,
            submitter_id,
        } => {
            let submitter = Submitter {
                name: submitter,
                id: submitter_id,
            };
            check(context, &open(&base)?, &open(&proposed)?, &submitter)
        }
        Registry::Inspect {
            file,
            submitter,
            submitter_id,
            output,
            registry,
        } => {
            let submitter = Submitter {
                name: submitter,
                id: submitter_id,
            };
            let repository = open(&registry.folder)?;
            inspect(context, &repository, &submitter, &file, &output)
        }
    }
}

/// Shows little, because everybody can read the logs of a public workflow.
fn inspect(
    context: &Context,
    repository: &Repository,
    submitter: &Submitter,
    file: &Path,
    output: &Path,
) -> Outcome {
    let examiner = examiner(context, repository)?;
    let file = absolute(file)?;
    let inspection =
        with_progress(|task| registry::inspect(repository, submitter, &examiner, &file, task))?;
    let json = serde_json::to_vec(&inspection).expect("it is plain data");
    files::write_atomic(&absolute(output)?, &json)?;
    println!("Verdict: {:?}", inspection.verdict);
    Ok(())
}

fn examiner(context: &Context, repository: &Repository) -> Outcome<Examiner> {
    Ok(with_progress(|task| {
        task.step("Preparing the checks", 0, None)?;
        let components = context.components().map_err(|failure| match failure {
            Failure::Problems(mut problems) if !problems.is_empty() => problems.remove(0),
            _ => Diagnostic::new(
                &codes::COMPONENTS_MISSING,
                "Patchbay's own files are missing",
            ),
        })?;
        Examiner::new(repository, components)
    })?)
}

fn choose(context: &Context, location: &str, keys: &[PublicKey]) -> Outcome {
    let location = as_location(location)?;
    let mut settings = context.settings.clone();
    settings.registry = Some(location.clone());
    settings.registry_keys = keys.iter().map(ToString::to_string).collect();
    // Asked before it is saved, so that a typing mistake does not lock out a working registry.
    let catalog = context
        .catalog_of(&settings, true)?
        .expect("one was chosen");
    let info = with_progress(|task| catalog.info(task))?;
    let mods = with_progress(|task| catalog.mods(task))?;
    settings.save(&context.home)?;
    println!(
        "Mods are installed from \"{}\" now. Mods there: {}",
        info.name,
        mods.len()
    );
    Ok(())
}

/// An address stays as it is. A folder is written as a full path, and may be the one around `v1`.
fn as_location(text: &str) -> Outcome<String> {
    if text.contains("://") {
        return Ok(text.to_owned());
    }
    let folder = absolute(Path::new(text))?;
    let inner = folder.join(VERSION_FOLDER);
    Ok(if inner.is_dir() { inner } else { folder }
        .display()
        .to_string())
}

fn add(context: &Context, repository: &Repository, file: &Path, url: Option<String>) -> Outcome {
    let examiner = examiner(context, repository)?;
    let is_package = file
        .extension()
        .is_some_and(|extension| extension == EXTENSION);
    let submission: Option<registry::Submission> = if is_package {
        None
    } else {
        Some(registry::read_toml(file)?)
    };
    if submission.is_some() && url.is_some() {
        return Err(Failure::Usage(
            "--url is for packages; a .toml file contains it already".into(),
        ));
    }
    let package = match &submission {
        Some(submission) => with_progress(|task| repository.download(submission, task))?,
        None => file.to_owned(),
    };
    let examined = with_progress(|task| {
        let find = |id: &ModId, versions: &Requirement| repository.find(id, versions, task);
        examiner.examine(&package, &find, task)
    })?;
    let examined = examined.check_works()?;
    show_problems(&examined.remarks);
    // The file must be free, because adding it reads it again.
    drop(examined);
    let added = with_progress(|task| match submission {
        Some(submission) => repository.add_submission(submission, task),
        None => repository.add(file, url, Timestamp::now(), task),
    })?;
    println!("Added {} {}", added.id, added.version);
    println!("sha256 {}", added.submission.sha256);
    let author = added.id.author();
    if !repository.authors()?.contains_key(author) {
        println!("\nauthors.toml has no line for `{author}` yet. It says who may send updates:");
        println!("  {author} = {{ <name on GitHub> = <number of the account> }}");
    }
    Ok(())
}

fn warn_about(repository: &Repository, advisory: &Advisory) -> Outcome {
    let Advisory { id, versions, .. } = advisory;
    let covered: Vec<String> = repository
        .submissions()?
        .iter()
        .filter(|submitted| submitted.id == *id && versions.matches(&submitted.version))
        .map(|submitted| submitted.version.to_string())
        .collect();
    let path = repository.add_advisory(advisory)?;
    println!("Wrote {}", path.display());
    if covered.is_empty() {
        eprintln!("warning: the registry has no version of {id} that is {versions}");
        return Ok(());
    }
    println!("Versions of {id} it is about: {}", covered.join(", "));
    println!("After the next `patchbay registry build`, they are not started any more.");
    Ok(())
}

fn add_game(context: &Context, repository: &Repository) -> Outcome {
    let installed = context.find_game()?;
    // Reading it first says what to do if it is not there or belongs to another build.
    context.read_index(&installed.build)?;
    let index = files::read(&context.home.game_index(&installed.build))?;
    let steam_build = installed.game.steam_build;
    let info = GameInfo {
        version: format!("Steam build {steam_build}"),
        steam_build,
    };
    let build = repository.add_game(&info, &index)?;
    println!("Added build {build} of the game: names and signatures, no code.");
    Ok(())
}

fn build(context: &Context, repository: &Repository, site: &Path, key: Option<&Path>) -> Outcome {
    let key = find_key(key)?;
    let examiner = examiner(context, repository)?;
    let built =
        with_progress(|task| registry::build(repository, &examiner, site, Timestamp::now(), task))?;
    show_problems(&built.remarks);
    println!(
        "Built {}\nVersions of mods: {}",
        built.folder.display(),
        built.versions
    );
    match key {
        Some(key) => sign(repository, &built.folder, &key)?,
        None => println!("It is not signed yet. Do that with `patchbay registry sign`."),
    }
    if built.left_out.is_empty() {
        return Ok(());
    }
    show_problems(&built.left_out);
    Err(Failure::Message(
        "the website is complete except for the versions above".to_owned(),
    ))
}

fn sign(repository: &Repository, folder: &Path, key: &SecretKey) -> Outcome {
    let days = repository.settings().valid_days;
    let root = registry::sign(folder, key, Timestamp::now(), days)?;
    println!(
        "Signed state {}, valid until {}.",
        root.serial, root.expires
    );
    println!("Public key: {}", key.public());
    Ok(())
}

fn find_key(file: Option<&Path>) -> Outcome<Option<SecretKey>> {
    if let Some(file) = file {
        return Ok(Some(registry::read_key(file)?));
    }
    match std::env::var(KEY_VARIABLE) {
        // Workflows set it to nothing if the secret does not exist.
        Ok(text) if !text.trim().is_empty() => Ok(Some(registry::parse_key(&text)?)),
        _ => Ok(None),
    }
}

fn verify(location: &str, key: PublicKey) -> Outcome {
    let location = as_location(location)?;
    let verified = with_progress(|task| registry::verify(&location, key, Timestamp::now(), task))?;
    println!(
        "\"{}\" is complete. Mods: {}, versions: {}, builds of the game: {}",
        verified.name, verified.mods, verified.versions, verified.games
    );
    println!(
        "State {}, valid until {}.",
        verified.serial, verified.expires
    );
    Ok(())
}

fn serve(site: &Path, port: u16) -> Outcome {
    if !site.join(VERSION_FOLDER).is_dir() {
        return Err(Failure::Message(format!(
            "{} contains no website. Make one with `patchbay registry build`",
            site.display()
        )));
    }
    let server = Server::bind(PathBuf::from(site), port)?;
    println!(
        "{}\nOnly this computer can reach it. Ctrl+C ends it.",
        server.url()
    );
    server.run();
    Ok(())
}

fn check(
    context: &Context,
    base: &Repository,
    proposed: &Repository,
    submitter: &Submitter,
) -> Outcome {
    // The builds of the game come from the registry as it is, not from the pull request.
    let examiner = examiner(context, base)?;
    let now = Timestamp::now();
    let review =
        with_progress(|task| registry::review(base, proposed, submitter, &examiner, now, task))?;
    show_problems(&review.remarks);
    for line in &review.summary {
        println!("- {line}");
    }
    println!("The checks found no error. REVIEWING.md says what a person has to look at.");
    Ok(())
}
