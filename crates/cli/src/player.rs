//! Commands for playing without the launcher.

use crate::args;
use crate::context::{Context, Installed, VERSION, absolute};
use crate::dotnet;
use crate::output::{Failure, Outcome, confirm, show_problems, with_progress};
use crate::project::{examine, read_mod};
use patchbay_check::{check_plan, refusal};
use patchbay_core::diagnostic::{Diagnostic, Severity, codes};
use patchbay_core::install;
use patchbay_core::instance::{self, Change, Instance, Instances, Planned, Step, StepKind};
use patchbay_core::launch::{self, Environment, Phase, Prepared};
use patchbay_core::package::EXTENSION;
use patchbay_core::registry::Catalog;
use patchbay_core::steam::{self, Steam};
use patchbay_core::version::parse_version;
use patchbay_core::{Manifest, ModId, Requirement, Task, internet, manifest, sandbox};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const FIRST_INSTANCE: &str = "main";
const SETUP: &str = "run `patchbay setup`";
/// Steam may have to start and update itself first.
const START_LIMIT: Duration = Duration::from_secs(180);

pub fn setup(context: &Context) -> Outcome {
    let installed = context.find_game()?;
    println!("Game:      {}", installed.game.folder.display());
    println!(
        "Build:     {} (Steam: {})",
        installed.build, installed.game.steam_build
    );
    let components = context.components()?;
    show_problems(&install::find_other_loaders(&installed.game.folder));
    install::install(&installed.game.folder, &components.proxy(), &context.home)?;
    println!("Installed: version.dll and patchbay.ini in the folder of the game");
    if context.check_bindings(&installed.build).is_err() {
        println!("Looking at the game. It may be started for a moment.");
        with_progress(|task| context.create_bindings(&installed, components, task))?;
    }
    println!("Ready:     {}", context.home.folder().display());
    Ok(())
}

/// The mods and settings stay, so that installing Patchbay again brings everything back.
pub fn uninstall(context: &Context) -> Outcome {
    let installed = context.find_game()?;
    install::uninstall(&installed.game.folder)?;
    println!("The game is as Steam installed it.");
    println!(
        "Your mods, their settings and saves are still in {}",
        context.home.folder().display()
    );
    println!("Delete that folder if you do not want them any more.");
    Ok(())
}

pub fn install(context: &Context, mods: &[String], change: &args::Change) -> Outcome {
    let changes = mods
        .iter()
        .map(|text| wanted(text))
        .collect::<Outcome<Vec<_>>>()?;
    let from_registry = changes
        .iter()
        .any(|change| matches!(change, Change::Add { .. }));
    let catalog = context.catalog(true)?;
    if from_registry && catalog.is_none() {
        return Err(
            Diagnostic::new(&codes::REGISTRY_ADDRESS, "no registry was chosen")
                .help("choose one with `patchbay registry use <address> --key <key>`")
                .into(),
        );
    }
    apply(context, &changes, catalog.as_ref(), change)
}

/// `zoe.glow`, `zoe.glow@1.2.0`, or a path.
fn wanted(text: &str) -> Outcome<Change> {
    let path = Path::new(text);
    let is_file = path
        .extension()
        .is_some_and(|extension| extension == EXTENSION);
    if is_file || path.join(manifest::FILE_NAME).is_file() || text.contains(['/', '\\']) {
        return Ok(Change::AddLocal(absolute(path)?));
    }
    let (id, version) = text
        .split_once('@')
        .map_or((text, None), |(id, version)| (id, Some(version)));
    let wrong = |error: String| Failure::Usage(format!("`{text}`: {error}"));
    let version = match version {
        None => Requirement::any(),
        Some(version) => match parse_version(version) {
            Ok(version) => Requirement::exact(&version),
            Err(_) => version.parse().map_err(wrong)?,
        },
    };
    let id: ModId = id.parse().map_err(wrong)?;
    Ok(Change::Add { id, version })
}

pub fn remove(context: &Context, ids: &[ModId], change: &args::Change) -> Outcome {
    apply_to_each(context, ids, change, Change::Remove)
}

pub fn enable(context: &Context, ids: &[ModId], change: &args::Change) -> Outcome {
    apply_to_each(context, ids, change, Change::Enable)
}

pub fn disable(context: &Context, ids: &[ModId], change: &args::Change) -> Outcome {
    apply_to_each(context, ids, change, Change::Disable)
}

fn apply_to_each(
    context: &Context,
    ids: &[ModId],
    change: &args::Change,
    make: impl Fn(ModId) -> Change,
) -> Outcome {
    let changes: Vec<_> = ids.iter().cloned().map(make).collect();
    // What is installed already is enough for these, so they work without a network.
    apply(context, &changes, context.catalog(false)?.as_ref(), change)
}

pub fn update(context: &Context, ids: &[ModId], change: &args::Change) -> Outcome {
    let catalog = context.catalog(true)?;
    let changes = match ids {
        [] => updates(context, change, catalog.as_ref())?,
        ids => ids.iter().cloned().map(Change::Update).collect(),
    };
    apply(context, &changes, catalog.as_ref(), change)
}

/// Everything that can be updated. After an update of the game there is always a mod without a
/// version for it, and sometimes one was withdrawn. They must not keep the others from being updated.
fn updates(
    context: &Context,
    change: &args::Change,
    catalog: Option<&Catalog>,
) -> Outcome<Vec<Change>> {
    let instance = open_instance(context, change.instance.instance.as_deref())?;
    let everything = vec![Change::UpdateAll];
    match plan(context, &instance, &everything, catalog) {
        Ok(_) => return Ok(everything),
        Err(failure) => {
            // Then it is not about newer versions: something in there cannot stay.
            if plan(context, &instance, &[], catalog).is_err() {
                return Err(failure);
            }
        }
    }
    let withdrawn = catalog
        .map(|catalog| catalog.advisories(Task::quiet()))
        .transpose()?;
    let mut changes = Vec::new();
    for locked in instance.installed() {
        changes.push(Change::Update(locked.id.clone()));
        if let Err(failure) = plan(context, &instance, &changes, catalog) {
            let Failure::Problems(problems) = failure else {
                return Err(failure);
            };
            changes.pop();
            // Every plan names these.
            if withdrawn
                .as_ref()
                .is_some_and(|w| w.find(&locked.id, &locked.version).is_some())
            {
                continue;
            }
            let stays = format!("{} stays at {}", locked.id, locked.version);
            let as_warning =
                |problem: Diagnostic| problem.severity(Severity::Warning).note(stays.clone());
            show_problems(&problems.into_iter().map(as_warning).collect::<Vec<_>>());
        }
    }
    Ok(changes)
}

/// Shows what will happen, asks if programs of others are involved, and does it.
fn apply(
    context: &Context,
    changes: &[Change],
    catalog: Option<&Catalog>,
    change: &args::Change,
) -> Outcome {
    let instance = open_instance(context, change.instance.instance.as_deref())?;
    let planned = plan(context, &instance, changes, catalog)?;
    if planned.is_empty() {
        show_problems(&planned.notes);
        println!("There is nothing to do.");
        return Ok(());
    }
    for change in changes {
        if let Change::AddLocal(path) = change {
            look_into(context, path)?;
        }
    }
    println!("In the instance `{}`:", instance.name);
    for step in &planned.steps {
        println!("{}", describe(step));
    }
    show_problems(&planned.notes);
    let brings_code = |step: &Step| {
        matches!(
            step.kind,
            StepKind::Install(_) | StepKind::Replace { .. } | StepKind::Reinstall(_)
        )
    };
    if !change.yes && planned.steps.iter().any(brings_code) {
        println!("\n{}", sandbox::FOR_PLAYERS);
        confirm("Continue?")?;
    }
    finish(context, &planned, catalog)?;
    println!("Done.");
    Ok(())
}

/// The registry looked into its mods. A file from elsewhere must not even be installed if it reaches
/// out of the sandbox.
fn look_into(context: &Context, path: &Path) -> Outcome {
    let subject = read_mod(path)?;
    let Manifest { name, version, .. } = &subject.manifest.manifest;
    if subject.dlls.is_empty() {
        return Ok(());
    }
    let build = context.find_game().map(|installed| installed.build);
    match build.and_then(|build| examine(context, &build, &subject)) {
        Ok(checked) => match refusal(name, &version.to_string(), &checked) {
            Some(problem) => Err(problem.into()),
            None => Ok(()),
        },
        Err(_) => {
            println!("{name} can only be checked after `patchbay setup`.");
            Ok(())
        }
    }
}

/// For one's own mod, which needs no questions.
pub fn apply_quietly(context: &Context, instance: &str, changes: &[Change]) -> Outcome {
    let instances = Instances::new(&context.home);
    if !instances.list()?.iter().any(|name| name == instance) {
        instances.create(instance)?;
    }
    let instance = instances.open(instance)?;
    let catalog = context.catalog(false)?;
    let planned = plan(context, &instance, changes, catalog.as_ref())?;
    show_problems(&planned.notes);
    finish(context, &planned, catalog.as_ref())
}

fn plan(
    context: &Context,
    instance: &Instance,
    changes: &[Change],
    catalog: Option<&Catalog>,
) -> Outcome<Planned> {
    let build = context.find_game().ok().map(|installed| installed.build);
    let around = around(context, catalog, build.as_deref());
    Ok(with_progress(|task| instance.plan(changes, around, task))?)
}

fn finish(context: &Context, planned: &Planned, catalog: Option<&Catalog>) -> Outcome {
    // The build only matters for choosing versions, which has been done.
    with_progress(|task| planned.apply(around(context, catalog, None), task))?;
    Ok(())
}

fn around<'a>(
    context: &'a Context,
    catalog: Option<&'a Catalog>,
    build: Option<&'a str>,
) -> instance::Context<'a> {
    instance::Context {
        home: &context.home,
        catalog,
        patchbay: &context.patchbay,
        build,
    }
}

fn describe(step: &Step) -> String {
    let what = match &step.kind {
        StepKind::Install(version) => format!("install   {} {version}", step.name),
        StepKind::Replace { from, to } if from == to => format!("replace   {} {to}", step.name),
        StepKind::Replace { from, to } => format!("update    {} {from} -> {to}", step.name),
        StepKind::Reinstall(version) => format!("repair    {} {version}", step.name),
        StepKind::Remove(version) => format!("remove    {} {version}", step.name),
        StepKind::Enable => format!("enable    {}", step.name),
        StepKind::Disable => format!("disable   {}", step.name),
    };
    let mut text = format!("  {what}  ({}, {})", step.id, trust(step.trust));
    if !step.needed_by.is_empty() {
        text += &format!("\n              needed by {}", step.needed_by.join(", "));
    }
    if let Some(internet) = step.internet() {
        text += &format!("\n              {internet}");
    }
    text
}

fn trust(trust: patchbay_core::registry::Trust) -> &'static str {
    use patchbay_core::registry::Trust;
    match trust {
        Trust::Local => "from this computer",
        Trust::Checked => "checked automatically",
        Trust::Reviewed => "reviewed",
    }
}

/// The named one, the one used last, or the first.
fn open_instance(context: &Context, name: Option<&str>) -> Outcome<Instance> {
    let instances = Instances::new(&context.home);
    if let Some(name) = name {
        return Ok(instances.open(name)?);
    }
    let names = instances.list()?;
    let last = context
        .settings
        .instance
        .as_ref()
        .filter(|last| names.contains(last));
    match last.or(names.first()) {
        Some(name) => Ok(instances.open(name)?),
        None => Ok(instances.create(FIRST_INSTANCE)?),
    }
}

pub fn list(context: &Context, name: Option<&str>) -> Outcome {
    let instance = open_instance(context, name)?;
    println!("Instance `{}`", instance.name);
    if instance.installed().is_empty() {
        println!("  no mods yet");
    }
    for locked in instance.installed() {
        let manifest = instance.manifest(&locked.id, &context.home)?;
        let internet = manifest
            .as_ref()
            .and_then(|manifest| internet::describe(manifest.hosts()));
        let name = manifest.map(|manifest| manifest.name);
        let mut remarks = vec![trust(locked.trust)];
        if !locked.enabled {
            remarks.push("disabled");
        }
        if !instance.wanted().contains_key(&locked.id) {
            remarks.push("needed by another mod");
        }
        let name = name.unwrap_or_else(|| "(its files are missing)".to_owned());
        println!(
            "  {} {}  {name}  ({})",
            locked.id,
            locked.version,
            remarks.join(", ")
        );
        if let Some(internet) = internet {
            println!("      {internet}");
        }
    }
    Ok(())
}

pub fn instance(context: &Context, command: args::Instance) -> Outcome {
    let instances = Instances::new(&context.home);
    match command {
        args::Instance::List => {
            let last = context.settings.instance.as_deref();
            for name in instances.list()? {
                let count = instances.open(&name)?.installed().len();
                let used = if Some(name.as_str()) == last {
                    "  (used last)"
                } else {
                    ""
                };
                println!(
                    "{name}  {count} mod{}{used}",
                    if count == 1 { "" } else { "s" }
                );
            }
        }
        args::Instance::Create { name } => {
            instances.create(&name)?;
            println!(
                "Created `{name}`. Install mods with: patchbay install <id> --instance \"{name}\""
            );
        }
        args::Instance::Remove { name, yes } => {
            let instance = instances.open(&name)?;
            if !yes {
                println!("This deletes {}", instance.folder().display());
                confirm("The settings and saves of its mods are lost. Continue?")?;
            }
            instances.delete(&name)?;
            println!("Removed `{name}`.");
        }
    }
    Ok(())
}

pub fn launch_named(context: &Context, name: Option<&str>, no_start: bool) -> Outcome {
    let instance = open_instance(context, name)?;
    if context.settings.instance.as_ref() != Some(&instance.name) {
        let mut settings = context.settings.clone();
        settings.instance = Some(instance.name.clone());
        settings.save(&context.home)?;
    }
    launch(context, &instance.name, no_start)
}

/// Checks everything, writes the files the loader reads, and starts the game through Steam.
pub fn launch(context: &Context, instance: &str, no_start: bool) -> Outcome {
    let installed = context.find_game()?;
    let components = context.components()?;
    let catalog = context.catalog(false)?;
    // Looking at the game may start it, which is not wanted then.
    let may_look = !no_start || context.read_index(&installed.build).is_ok();
    let prepared = match prepare(context, instance, &installed, catalog.as_ref()) {
        // After an update of the game. Looking at it needs nobody's decision.
        Err(problems) if may_look && only_bindings_are_missing(&problems) => {
            println!("Looking at the game. It may be started for a moment.");
            with_progress(|task| context.create_bindings(&installed, components, task))?;
            prepare(context, instance, &installed, catalog.as_ref())?
        }
        result => result?,
    };
    show_problems(&prepared.remarks);
    if no_start {
        prepared.write(&context.home)?;
        println!("Prepared {}", context.home.plan(instance).display());
        return Ok(());
    }
    let session = prepared.start(&Steam::find()?, &installed.game, &context.home)?;
    follow(session, &context.home.log(instance))
}

fn prepare(
    context: &Context,
    instance: &str,
    installed: &Installed,
    catalog: Option<&Catalog>,
) -> Result<Prepared, Vec<Diagnostic>> {
    let instance = Instances::new(&context.home)
        .open(instance)
        .map_err(|problem| vec![problem])?;
    let environment = Environment {
        home: &context.home,
        components: &context.components,
        game: &installed.game.folder,
        build: &installed.build,
        patchbay: &context.patchbay,
        catalog,
        helper: None,
        without_sandbox: false,
    };
    let mut prepared = with_progress(|task| launch::prepare(&instance, environment, task))
        .map_err(|problems| in_commands(context, problems))?;
    let mut problems = in_commands(context, std::mem::take(&mut prepared.remarks));
    if instance.installed().iter().any(|locked| locked.enabled) {
        // Whatever is wrong with these files, looking at the game writes them again.
        let (game, platform) = context.surroundings(&installed.build).map_err(|problem| {
            vec![Diagnostic::new(&codes::BINDINGS_MISSING, problem.message).help(SETUP)]
        })?;
        problems.extend(check_plan(&prepared.plan, game, platform, false));
    }
    if problems.iter().any(Diagnostic::is_error) {
        return Err(problems);
    }
    prepared.remarks = problems;
    Ok(prepared)
}

/// The launcher has buttons for what these ask for.
fn in_commands(context: &Context, mut problems: Vec<Diagnostic>) -> Vec<Diagnostic> {
    // Who chose no registry has nothing to refresh.
    problems.retain(|p| context.has_registry() || p.code != &codes::REGISTRY_UNREACHABLE);
    for problem in &mut problems {
        if [&codes::HOOK_MISSING, &codes::BINDINGS_MISSING].contains(&problem.code) {
            problem.help = vec![SETUP.to_owned()];
        }
    }
    problems
}

fn only_bindings_are_missing(problems: &[Diagnostic]) -> bool {
    let mut errors = problems
        .iter()
        .filter(|problem| problem.is_error())
        .peekable();
    errors.peek().is_some() && errors.all(|problem| problem.code == &codes::BINDINGS_MISSING)
}

/// Shows the log until the game ends.
fn follow(mut session: launch::Session, log: &Path) -> Outcome {
    println!("Starting the game. Its messages follow; Ctrl+C stops showing them.");
    let started = Instant::now();
    let mut is_without_mods = false;
    loop {
        for entry in session.poll() {
            println!(
                "{} {:?} [{}] {}",
                entry.time, entry.level, entry.source, entry.text
            );
        }
        let phase = session.phase();
        if phase == Phase::Failed && !is_without_mods {
            match session.reason() {
                Some(reason) => println!("The game runs without mods: {reason}"),
                None => println!("The game runs without mods."),
            }
        }
        match phase {
            // It can also end before anybody saw that there are no mods.
            Phase::Closed if is_without_mods || session.status().is_none() => {
                return Err(Failure::Message(format!(
                    "the game ran without mods. Read {}",
                    log.display()
                )));
            }
            Phase::Closed => return Ok(()),
            Phase::Crashed => {
                return Err(Failure::Message(format!(
                    "the game ended unexpectedly. Read {}",
                    log.display()
                )));
            }
            Phase::Waiting if started.elapsed() > START_LIMIT && !steam::is_running() => {
                return Err(
                    Diagnostic::new(&codes::LAUNCH_FAILED, "Steam did not start the game")
                        .help("look for a message in the window of Steam")
                        .into(),
                );
            }
            // On a very slow computer the mods come after all.
            _ => is_without_mods = phase == Phase::Failed,
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// Goes through everything a start depends on and says how it is.
pub fn doctor(context: &Context) -> Outcome {
    let mut problems: Vec<Diagnostic> = Vec::new();
    let mut line = |name: &str, state: Result<String, Failure>| match state {
        Ok(state) => println!("{name:<14}{state}"),
        Err(Failure::Problems(found)) => {
            println!("{name:<14}not in order, see below");
            // The same thing can be in the way of several others.
            for problem in found {
                if !problems.contains(&problem) {
                    problems.push(problem);
                }
            }
        }
        Err(Failure::Message(text) | Failure::Usage(text)) => println!("{name:<14}{text}"),
        Err(Failure::Reported) => {}
    };
    line(
        "Patchbay",
        Ok(format!("{VERSION} in {}", context.home.folder().display())),
    );
    line(
        "own files",
        context.components().map(|_| "complete".to_owned()),
    );
    let game = context.find_game();
    let installed = match game {
        Ok(installed) => Some(installed),
        Err(failure) => {
            line("game", Err(failure));
            None
        }
    };
    if let Some(installed) = &installed {
        let folder = &installed.game.folder;
        line("game", Ok(folder.display().to_string()));
        line(
            "build",
            Ok(format!(
                "{} (Steam: {})",
                installed.build, installed.game.steam_build
            )),
        );
        let found = install::check(folder, &context.components.proxy(), &context.home);
        line(
            "connection",
            if found.is_empty() {
                Ok("installed".to_owned())
            } else {
                Err(in_commands(context, found).into())
            },
        );
        let bindings = context
            .check_bindings(&installed.build)
            .map_err(Failure::from);
        line("bindings", bindings.map(|()| "up to date".to_owned()));
    }
    let sdk = dotnet::find_sdk(
        context,
        &std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    );
    let sdk = sdk.map(|program| program.display().to_string());
    line(
        ".NET SDK",
        Ok(sdk.unwrap_or_else(|| "none; only needed for making mods".to_owned())),
    );
    let registry = match context.catalog(true) {
        Ok(Some(_)) => Ok("reachable".to_owned()),
        Ok(None) => Ok("none chosen".to_owned()),
        Err(failure) => Err(failure),
    };
    line("registry", registry);
    let catalog = context.catalog(false).ok().flatten();
    for name in Instances::new(&context.home).list()? {
        let Some(installed) = &installed else { break };
        let state = prepare(context, &name, installed, catalog.as_ref()).map_err(Failure::from);
        line(
            &format!("`{name}`"),
            state.map(|_| "can be started".to_owned()),
        );
    }
    if problems.is_empty() {
        return Ok(());
    }
    println!();
    Err(problems.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mods_can_be_named_in_several_ways() {
        let parse = |text: &str| wanted(text).ok();
        let id: ModId = "zoe.glow".parse().unwrap();
        let any = Change::Add {
            id: id.clone(),
            version: Requirement::any(),
        };
        assert_eq!(parse("zoe.glow"), Some(any));
        let Some(Change::Add { version, .. }) = parse("zoe.glow@1.2.0") else {
            panic!()
        };
        assert!(version.matches(&"1.2.0".parse().unwrap()));
        assert!(
            !version.matches(&"1.2.1".parse().unwrap()),
            "one version means that one"
        );
        let Some(Change::Add { version, .. }) = parse("zoe.glow@^1.2") else {
            panic!()
        };
        assert!(version.matches(&"1.9.0".parse().unwrap()));
        for path in ["zoe.glow-1.0.0.patchbay", r"mods\glow", "./glow"] {
            assert!(matches!(parse(path), Some(Change::AddLocal(path)) if path.is_absolute()));
        }
        assert!(parse("Zoe Glow").is_none() && parse("zoe.glow@latest").is_none());
    }
}
