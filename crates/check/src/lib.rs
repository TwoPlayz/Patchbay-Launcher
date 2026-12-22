//! Checks a mod before the game starts: does everything it uses exist in this build, do its patches
//! fit, and does it stay inside the game?
//!
//! The input is what players get: the DLLs, not the source code. The PDB leads from there back to the
//! author's lines, so that every message points into C#.
//!
//! ```no_run
//! # use patchbay_core::{Diagnostic, Home, launch::Components};
//! # use std::path::Path;
//! use patchbay_check::{Context, Game, Mod, Platform, check_mod};
//! # fn check(home: Home, build: &str, components: Components, folder: &Path) -> Result<(), Vec<Diagnostic>> {
//! let game = Game::read(&home, build).map_err(|problem| vec![problem])?;
//! let platform = Platform::read(&components).map_err(|problem| vec![problem])?;
//! let manifest = patchbay_core::ManifestFile::read(folder)?;
//! let subject = Mod::from_folder(manifest, &folder.join("bin"))?.with_sources(folder);
//! let checked = check_mod(&subject, &Context::new(&game, &platform));
//! # Ok(())
//! # }
//! ```
//!
//! A mod is made by a stranger. Reading one never runs any of its code, and never opens a file it
//! names. And this check is the sandbox: a mod runs in the process of the game, where nothing else
//! would keep it from the player's files, so what does not pass must not start. See `sandbox.rs`.

pub mod closed;
mod dotnet;
mod entry;
mod flow;
mod framework;
mod game;
mod intent;
mod json;
mod limits;
mod own_types;
mod patches;
pub mod policy;
pub mod record;
mod references;
mod report;
mod sandbox;
mod start;
mod subject;
mod types;
mod uses;
mod world;

pub use game::{Game, GameMethod};
pub use intent::signs_of_harm;
pub use patches::Kind as PatchKind;
pub use start::{check_plan, refusal};
pub use subject::{Dll, Mod, Platform};

use crate::report::Report;
use crate::world::World;
use patchbay_core::diagnostic::{Diagnostic, Label, codes};
use patchbay_core::package::Package;
use patchbay_core::task::Task;
use std::path::Path;

/// What a mod is checked against.
#[derive(Clone, Copy)]
pub struct Context<'a> {
    pub game: &'a Game,
    pub platform: &'a Platform,
    /// Mods that will be loaded together with it, at least those it depends on. The checked mod itself
    /// may be among them.
    pub others: &'a [&'a Mod],
    /// Only for Patchbay's own game tests, whose mod has to look at everything. See
    /// `Backend::without_sandbox` in `patchbay-launcher`.
    pub without_sandbox: bool,
}

impl<'a> Context<'a> {
    pub fn new(game: &'a Game, platform: &'a Platform) -> Self {
        Self {
            game,
            platform,
            others: &[],
            without_sandbox: false,
        }
    }
}

/// The result for one mod.
#[derive(Debug, Clone, Default)]
pub struct Checked {
    /// The most basic problems first. Empty if everything is fine.
    pub diagnostics: Vec<Diagnostic>,
    pub patches: Vec<PatchedMethod>,
}

/// A method of the game that a mod patches.
#[derive(Debug, Clone)]
pub struct PatchedMethod {
    pub kind: PatchKind,
    pub target: GameMethod,
    /// `GameplayManager.FinishSong`
    pub name: String,
    pub label: Option<Label>,
}

impl Checked {
    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(Diagnostic::is_error)
    }
}

/// Checks one mod: references, types the game cannot use, constants, patches, the sandbox and the rules
/// for its DLLs.
pub fn check_mod(subject: &Mod, context: &Context) -> Checked {
    let world = World::new(context.game, context.platform, subject, context.others);
    let mut report = Report::new(subject);
    entry::check_dlls(&world, &mut report);
    if !report.diagnostics.is_empty() {
        // Everything else would follow from this.
        return Checked {
            diagnostics: report.diagnostics,
            ..Checked::default()
        };
    }

    let uses = match uses::collect(subject) {
        Ok(uses) => uses,
        Err(problems) => return unreadable(problems, report),
    };
    let found: Vec<_> = uses
        .members
        .iter()
        .map(|used| world.find(&used.member))
        .collect();
    if !subject.dlls.is_empty() {
        entry::check_mod_class(&world, &mut report);
    }
    references::check(&world, &uses, &found, &mut report);
    own_types::check(&world, &mut report);
    record::check(&world, &mut report);
    let patches = patches::check(&world, &mut report);
    if !context.without_sandbox {
        if let Err(problems) = sandbox::check(&world, &uses, &found, &patches, &mut report) {
            return unreadable(problems, report);
        }
        limits::check(&world, &uses, &found, &patches, &mut report);
    }
    let patches = patches
        .into_iter()
        .map(|patch| PatchedMethod {
            kind: patch.kind,
            target: patch.target,
            label: report.attribute_label(patch.place, patch.kind.name(), patch.method_name()),
            name: patch.method,
        })
        .collect();
    Checked {
        diagnostics: report.diagnostics,
        patches,
    }
}

fn unreadable(problems: Vec<uses::Unreadable>, mut report: Report) -> Checked {
    for problem in problems.iter().take(10) {
        entry::unreadable(problem.place, &problem.error, &mut report);
    }
    Checked {
        diagnostics: report.diagnostics,
        ..Checked::default()
    }
}

/// Opens a package, which checks its files and manifest, and then checks the mod in it.
pub fn check_package(
    path: &Path,
    context: &Context,
    task: Task,
) -> Result<(Package, Checked), Vec<Diagnostic>> {
    let package = Package::open(path, task)?;
    let checked = check_mod(&Mod::from_package(&package)?, context);
    Ok((package, checked))
}

/// The result for mods that run together.
#[derive(Debug, Clone, Default)]
pub struct CheckedInstance {
    /// In the order of the mods.
    pub mods: Vec<Checked>,
    /// What only goes wrong because of the combination.
    pub conflicts: Vec<Diagnostic>,
}

/// Checks every mod of an instance and how they get along. `mods` are the enabled ones in load order.
pub fn check_instance(mods: &[&Mod], game: &Game, platform: &Platform) -> CheckedInstance {
    check_together(mods, &Context::new(game, platform))
}

fn check_together(mods: &[&Mod], context: &Context) -> CheckedInstance {
    let context = Context {
        others: mods,
        ..*context
    };
    let checked: Vec<Checked> = mods
        .iter()
        .map(|subject| check_mod(subject, &context))
        .collect();
    let mut conflicts = Vec::new();
    let mut replaced: Vec<(usize, &PatchedMethod)> = Vec::new();
    for (index, checked) in checked.iter().enumerate() {
        for patch in checked
            .patches
            .iter()
            .filter(|patch| patch.kind == PatchKind::Replace)
        {
            // Two of the same mod know about each other.
            let first = replaced
                .iter()
                .find(|(other, known)| *other != index && known.target == patch.target);
            if let Some((other, known)) = first {
                let name = |index: usize| &mods[index].manifest.manifest.name;
                let message = format!(
                    "{} and {} both replace `{}`",
                    name(*other),
                    name(index),
                    patch.name
                );
                let mut diagnostic =
                    Diagnostic::new(&codes::PATCH_TWO_REPLACEMENTS, message).help(format!(
                        "switch one of them off, for example with `patchbay disable {}`",
                        mods[index].manifest.manifest.id
                    ));
                diagnostic.labels.extend(patch.label.clone());
                diagnostic
                    .labels
                    .extend(known.label.clone().map(|label| Label {
                        primary: false,
                        text: format!("also replaced by {}", name(*other)),
                        ..label
                    }));
                conflicts.push(diagnostic);
            }
            replaced.push((index, patch));
        }
    }
    CheckedInstance {
        mods: checked,
        conflicts,
    }
}
