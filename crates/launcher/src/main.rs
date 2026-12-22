//! `Patchbay.exe`, as the package calls it. `scripts/package.ps1` makes one.
//!
//! ```text
//! Patchbay.exe
//! Patchbay.exe --link "patchbay://install?id=..."    what Windows runs for such a link
//! Patchbay.exe --demo C:\some\folder                 everything, but without network and game
//! Patchbay.exe --from-game C:\some\folder main       changes the mods of a running game, no window
//! ```

// No console window. Messages before the window exists are shown in a box.
#![windows_subsystem = "windows"]

use patchbay_core::Home;
use patchbay_core::diagnostic::Diagnostic;
use patchbay_launcher::backend::Backend;
use patchbay_launcher::platform::Desktop;
use patchbay_launcher::prepare::Analyse;
use patchbay_launcher::{demo, from_game, run};
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    // A link cannot smuggle in other arguments: it has to be the only one.
    let (backend, link) = match arguments[..] {
        [] => (desktop(), None),
        ["--link", link] => (desktop(), Some(link.to_owned())),
        ["--demo", folder] => (demo::open(Path::new(folder)), None),
        // The game says what went wrong, so nothing is shown here.
        ["--from-game", folder, instance] => {
            let changed = at(folder.into()).map(|backend| from_game::answer(&backend, instance));
            return if let Ok(Ok(())) = changed {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            };
        }
        _ => {
            complain("Patchbay does not know these arguments. Start it without any.");
            return ExitCode::FAILURE;
        }
    };
    let backend = match backend {
        Ok(backend) => backend,
        Err(problems) => {
            let lines: Vec<_> = problems.iter().map(Diagnostic::to_string).collect();
            complain(&lines.join("\n"));
            return ExitCode::FAILURE;
        }
    };
    // Without a console nobody would see why the window is gone.
    match std::panic::catch_unwind(AssertUnwindSafe(|| run(backend, link))) {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Err(_) => {
            complain("Patchbay made a mistake and had to stop. Please start it again.");
            ExitCode::FAILURE
        }
        Ok(Err(error)) => {
            complain(&format!(
                "The window could not be opened: {error}\nUpdate the graphics driver."
            ));
            ExitCode::FAILURE
        }
    }
}

fn desktop() -> Result<Backend, Vec<Diagnostic>> {
    // Without LOCALAPPDATA the path stays relative, which `Home` refuses with an explanation.
    at(Home::default_folder().unwrap_or_else(|| "Patchbay".into()))
}

fn at(folder: PathBuf) -> Result<Backend, Vec<Diagnostic>> {
    let home = Home::new(folder).map_err(|problem| vec![problem])?;
    Ok(Backend::new(
        home,
        Box::new(Desktop),
        Box::<Analyse>::default(),
    ))
}

fn complain(text: &str) {
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("Patchbay")
        .set_description(text)
        .show();
}
