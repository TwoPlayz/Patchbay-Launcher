//! The check before a start: the mods of a plan, and what a player has to know about them.

use crate::{Checked, Context, Game, Mod, Platform, check_together, sandbox};
use patchbay_core::ManifestFile;
use patchbay_core::diagnostic::{Code, Diagnostic, codes};
use patchbay_core::sandbox::WayOut;
use patchbay_plan::{ModEntry, Mode, Plan};

/// Technical messages shown for one mod. Players pass them on to its author.
const DETAILS: usize = 3;

/// Checks the mods of a plan as they will run together. Returns one error in words for players for
/// each mod that cannot be used, then the conflicts between mods. Empty if the game can be started.
/// `without_sandbox` is only for Patchbay's own game tests, see [`Context::without_sandbox`].
pub fn check_plan(
    plan: &Plan,
    game: &Game,
    platform: &Platform,
    without_sandbox: bool,
) -> Vec<Diagnostic> {
    let Mode::Play(play) = &plan.mode else {
        return Vec::new();
    };
    let mods: Vec<_> = play.mods.iter().map(read).collect();
    let readable: Vec<&Mod> = mods.iter().flatten().collect();
    let result = check_together(
        &readable,
        &Context {
            without_sandbox,
            ..Context::new(game, platform)
        },
    );
    let mut checked = result.mods.into_iter();
    let unusable = play.mods.iter().zip(mods).filter_map(|(entry, subject)| {
        let checked = match subject {
            Ok(_) => checked.next()?,
            Err(diagnostics) => Checked {
                diagnostics,
                ..Checked::default()
            },
        };
        for_player(entry, &checked)
    });
    unusable.chain(result.conflicts).collect()
}

fn read(entry: &ModEntry) -> Result<Mod, Vec<Diagnostic>> {
    if !entry.capabilities.is_empty() {
        let message = format!("the plan lets {} out of the sandbox", entry.name);
        return Err(vec![Diagnostic::new(&codes::ABILITIES, message)]);
    }
    Mod::from_folder(ManifestFile::read(&entry.folder)?, &entry.folder)
}

/// Why nobody can use a mod, in words for players: it reaches out of the sandbox, or for what Patchbay
/// keeps away from mods. No update of the game changes that, so it need not be installed at all.
pub fn refusal(name: &str, version: &str, checked: &Checked) -> Option<Diagnostic> {
    let has = |code: &Code| {
        checked
            .diagnostics
            .iter()
            .any(|error| error.is_error() && error.code == code)
    };
    let ways: Vec<_> = WayOut::ALL
        .into_iter()
        .filter(|way| has(sandbox::code(*way)))
        .collect();
    let (code, what) = if let Some(first) = ways.first() {
        let ways: Vec<_> = ways.iter().map(|way| way.description()).collect();
        (
            sandbox::code(*first),
            format!("is not allowed: it {}", ways.join(", and it ")),
        )
    } else if has(&codes::ABILITIES) {
        (
            &codes::ABILITIES,
            "is not allowed: it asks for more than a mod may do".to_owned(),
        )
    } else if has(&codes::FAIR_PLAY) {
        let what = "is not allowed: it uses something Patchbay keeps away from mods, such as leaderboards or locked songs";
        (&codes::FAIR_PLAY, what.to_owned())
    } else {
        return None;
    };
    let problem = Diagnostic::new(code, format!("{name} {version} {what}")).help(format!(
        "do without {name}: mods may change the game, but reach nothing outside of it"
    ));
    Some(with_details(problem, checked))
}

/// One message for all errors of a mod. Warnings are for its author.
fn for_player(ModEntry { name, version, .. }: &ModEntry, checked: &Checked) -> Option<Diagnostic> {
    if let Some(refusal) = refusal(name, version, checked) {
        return Some(refusal);
    }
    let mut errors = checked
        .diagnostics
        .iter()
        .filter(|problem| problem.is_error())
        .peekable();
    errors.peek()?;
    let is_side = errors.any(|error| error.code == &codes::SIDE_TOO_SMALL);
    let (code, what) = if is_side {
        (
            &codes::SIDE_TOO_SMALL,
            "changes what is played, but says that only you need it",
        )
    } else {
        (
            &codes::MOD_INCOMPATIBLE,
            "does not fit this version of the game",
        )
    };
    let problem = Diagnostic::new(code, format!("{name} {version} {what}")).help(format!(
        "update {name}, or switch it off until there is an update"
    ));
    Some(with_details(problem, checked))
}

/// What its author has to know.
fn with_details(mut problem: Diagnostic, checked: &Checked) -> Diagnostic {
    let mut errors: Vec<_> = checked
        .diagnostics
        .iter()
        .filter(|problem| problem.is_error())
        .collect();
    // What the message is about comes first.
    errors.sort_by_key(|error| error.code != problem.code);
    for error in errors.iter().take(DETAILS) {
        problem = problem.note(format!("{}: {}", error.code.id, error.message));
    }
    if errors.len() > DETAILS {
        problem = problem.note(format!("and {} more problems", errors.len() - DETAILS));
    }
    problem
}
