//! Brings Patchbay's own files into the Patchbay folder, where the game loads them from.

use crate::diagnostic::{Diagnostic, codes};
use crate::files::{self, WorkFolder};
use crate::home::Home;
use crate::launch::Components;
use crate::version::Version;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Copies them from the package around the program. Nothing happens if the same files are there
/// already. While the game runs it may be using the old ones, so they stay.
pub fn bring(
    program: &Path,
    home: &Home,
    version: &str,
    is_running: bool,
) -> Result<(), Diagnostic> {
    // In the package the command line is one folder below the launcher, in `tools`.
    let places = [Some(program), program.parent()].into_iter().flatten();
    let places: Vec<PathBuf> = places.map(|folder| folder.join("components")).collect();
    let to = &home.components(version);
    let is_installed = Components::new(to).check().is_empty();
    match places
        .iter()
        .find(|folder| Components::new(*folder).check().is_empty())
    {
        None if is_installed => Ok(()),
        None => Err(incomplete(
            places
                .iter()
                .find(|folder| folder.is_dir())
                .unwrap_or(&places[0]),
        )),
        Some(from) if is_installed && (is_running || is_copy(from, to)) => Ok(()),
        Some(from) => replace(from, to, home),
    }
}

/// Deletes what other versions of Patchbay left, about 100 MB each: their own files, and the
/// bindings they made. Those for other builds of the game go as well. The index of a build stays,
/// so that the bindings can be made again without a start of the game, which must not run now.
/// What cannot be deleted stays until the next time.
pub fn forget_others(home: &Home, version: &str, build: &str) {
    let entries = |path: &Path| fs::read_dir(path).into_iter().flatten().flatten();
    let forget = |place: &Path, keeps: Option<&str>| {
        for entry in entries(place) {
            let name = entry.file_name();
            let is_old = |name: &str| Some(name) != keeps && name.parse::<Version>().is_ok();
            if name.to_str().is_some_and(is_old) {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    };
    if let Some(all) = home.components(version).parent() {
        forget(all, Some(version));
    }
    for other in entries(&home.folder().join("games")) {
        let is_current = other.file_name().to_str() == Some(build);
        forget(&other.path(), is_current.then_some(version));
    }
}

/// Windows starts a program that is still in a zip file without the files next to it.
fn incomplete(components: &Path) -> Diagnostic {
    let folder = components.parent().unwrap_or(components).display();
    let message = format!("files of Patchbay are missing in {folder}");
    let problem = Diagnostic::new(&codes::COMPONENTS_MISSING, message)
        .help("unpack the whole zip file into a folder and start Patchbay.exe from there")
        .help("if you did that, look whether a virus scanner took a file away");
    // The first ones are enough to see which of the two it is.
    let missing = Components::new(components).check();
    missing
        .iter()
        .take(3)
        .fold(problem, |problem, file| problem.note(&*file.message))
}

fn replace(from: &Path, to: &Path, home: &Home) -> Result<(), Diagnostic> {
    let parent = to.parent().unwrap_or(to);
    let work = WorkFolder::new(parent)?;
    copy_folder(from, work.path())?;
    forget_bindings(home)?;
    // Moved away and not deleted, as that could stop half-way.
    let old = WorkFolder::new(parent)?;
    if to.exists() {
        fs::rename(to, old.path().join("old"))
            .map_err(|error| files::access_error("replace", to, &error))?;
    }
    work.move_to(to)
}

/// Other files with the same version number are from a build of Patchbay that may make the bindings
/// differently, too. Making them again does not start the game.
fn forget_bindings(home: &Home) -> Result<(), Diagnostic> {
    let Ok(builds) = fs::read_dir(home.folder().join("games")) else {
        return Ok(());
    };
    for build in builds.flatten() {
        let bindings = home.bindings(&build.file_name().to_string_lossy());
        if bindings.exists() {
            fs::remove_file(&bindings)
                .map_err(|error| files::access_error("delete", &bindings, &error))?;
        }
    }
    Ok(())
}

fn copy_folder(from: &Path, to: &Path) -> Result<(), Diagnostic> {
    files::create_folder(to)?;
    let fail = |error: io::Error| files::access_error("copy", from, &error);
    for entry in fs::read_dir(from).map_err(fail)? {
        let entry = entry.map_err(fail)?;
        let target = to.join(entry.file_name());
        if entry.file_type().map_err(fail)?.is_dir() {
            copy_folder(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target).map_err(fail)?;
        }
    }
    Ok(())
}

/// Compares size and time of all files, which Windows copies along. Reading 70 MB at every look
/// would take too long.
fn is_copy(from: &Path, to: &Path) -> bool {
    fn list(folder: &Path) -> io::Result<BTreeMap<OsString, (u64, Option<SystemTime>)>> {
        let mut files = BTreeMap::new();
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let data = entry.metadata()?;
            if data.is_dir() {
                for (name, about) in list(&entry.path())? {
                    let name = Path::new(&entry.file_name()).join(name).into_os_string();
                    files.insert(name, about);
                }
            } else {
                files.insert(entry.file_name(), (data.len(), data.modified().ok()));
            }
        }
        Ok(files)
    }
    matches!((list(from), list(to)), (Ok(from), Ok(to)) if from == to)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn components_come_from_the_package_around_the_program() {
        let folder = tempfile::tempdir().unwrap();
        let package = folder.path().join("package");
        let home = Home::new(folder.path().join("home")).unwrap();
        // The command line in `tools` finds what the launcher finds next to it.
        let bring = |is_running| {
            let result = bring(&package.join("tools"), &home, "0.1.0", is_running);
            bring(&package, &home, "0.1.0", is_running).and(result)
        };
        let installed = Components::new(home.components("0.1.0"));
        let problem = bring(false).unwrap_err();
        assert_eq!(problem.code.id, "PB6010", "there is nothing to copy");
        assert_eq!(
            problem.notes.len(),
            3,
            "more would not help: {:?}",
            problem.notes
        );

        let own = Components::new(package.join("components"));
        for file in [
            own.loader(),
            own.proxy(),
            own.runtime(),
            own.api(),
            own.game_api(),
        ] {
            files::write_atomic(&file, b"one").unwrap();
        }
        let problem = bring(false).unwrap_err();
        let expected = format!("files of Patchbay are missing in {}", package.display());
        assert_eq!(
            problem.message, expected,
            "a package without .NET is of no use"
        );
        assert_eq!(
            problem.notes.len(),
            2,
            "both files are named: {:?}",
            problem.notes
        );
        assert!(!home.components("0.1.0").exists());

        for name in ["coreclr.dll", "System.Private.CoreLib.dll"] {
            files::write_atomic(&own.dotnet().join(name), b"one").unwrap();
        }
        bring(true).unwrap();
        assert_eq!(
            fs::read(installed.dotnet().join("coreclr.dll")).unwrap(),
            b"one"
        );

        let bindings = home.bindings("a build");
        files::write_atomic(&bindings, b"one").unwrap();
        bring(false).unwrap();
        assert!(bindings.exists(), "nothing changed");
        files::write_atomic(&own.api(), b"other").unwrap();
        bring(true).unwrap();
        assert_eq!(
            fs::read(installed.api()).unwrap(),
            b"one",
            "the game is using it"
        );
        assert!(bindings.exists());
        bring(false).unwrap();
        assert_eq!(fs::read(installed.api()).unwrap(), b"other");
        assert!(
            !bindings.exists(),
            "this Patchbay may make them differently"
        );
        let left = fs::read_dir(home.folder().join("components"))
            .unwrap()
            .count();
        assert_eq!(left, 1, "nothing is left over");

        // What was copied is enough, also for a program that was moved without its files.
        fs::remove_file(own.loader()).unwrap();
        bring(false).unwrap();
    }

    #[test]
    fn other_versions_leave_nothing_behind() {
        let folder = tempfile::tempdir().unwrap();
        let home = Home::new(folder.path()).unwrap();
        let games = folder.path().join("games");
        let old = [
            home.components("0.1.0").join("loader.dll"),
            games.join("new build/0.1.0/StageTour.dll"),
            games.join("old build/0.1.0/StageTour.dll"),
            games.join("old build/0.1.1/StageTour.dll"),
        ];
        let kept = [
            home.components("0.1.1").join("loader.dll"),
            // Not made by any version.
            home.components("notes").join("mine.txt"),
            games.join("new build/0.1.1/StageTour.dll"),
            games.join("new build/index.pbapi"),
            games.join("old build/index.pbapi"),
            games.join("hashes.json"),
        ];
        for file in old.iter().chain(&kept) {
            files::write_atomic(file, b"one").unwrap();
        }
        forget_others(&home, "0.1.1", "new build");
        assert_eq!(old.map(|file| file.exists()), [false; 4]);
        assert_eq!(kept.map(|file| file.exists()), [true; 6]);
        assert!(!home.components("0.1.0").exists());
        let nothing = Home::new(folder.path().join("nothing")).unwrap();
        forget_others(&nothing, "0.1.1", "new build");
    }
}
