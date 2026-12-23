//! The two files Patchbay places next to the game: `version.dll` and `patchbay.ini`.
//!
//! Nothing else in the game folder is ever written, and files that are not ours are never touched.

use crate::diagnostic::{Diagnostic, codes};
use crate::files::{self, access_error};
use crate::home::Home;
use crate::steam;
use std::fs;
use std::path::{Path, PathBuf};

const PROXY: &str = "version.dll";
const INI: &str = "patchbay.ini";
/// The function our `version.dll` calls in the loader. No other program contains this name.
const MARK: &[u8] = b"patchbay_loader_start";

/// What is in the game folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Proxy {
    Missing,
    /// Ours, in this or another version.
    Ours {
        sha256: String,
    },
    /// Another program's file with the same name.
    Foreign,
}

pub fn find_proxy(game: &Path) -> Result<Proxy, Diagnostic> {
    let path = game.join(PROXY);
    if !path.exists() {
        return Ok(Proxy::Missing);
    }
    let content = files::read(&path)?;
    Ok(if is_ours(&content) {
        Proxy::Ours {
            sha256: files::sha256(&content),
        }
    } else {
        Proxy::Foreign
    })
}

fn is_ours(content: &[u8]) -> bool {
    content.windows(MARK.len()).any(|window| window == MARK)
}

/// Copies our `version.dll` (`proxy`) into the game folder and points it at the home folder. Also
/// updates an older version.
pub fn install(game: &Path, proxy: &Path, home: &Home) -> Result<(), Diagnostic> {
    let content = files::read(proxy)?;
    if !is_ours(&content) {
        return Err(Diagnostic::new(
            &codes::COMPONENTS_MISSING,
            format!("{} is not Patchbay's version.dll", proxy.display()),
        )
        .help("install Patchbay again"));
    }
    let current = Proxy::Ours {
        sha256: files::sha256(&content),
    };
    let found = find_proxy(game)?;
    if found == Proxy::Foreign {
        return Err(foreign(game));
    }
    // First the setting, so that the DLL never runs without it.
    let ini = format!("home={}\n", home.folder().display());
    files::write_atomic(&game.join(INI), ini.as_bytes()).map_err(explain_running)?;
    if found == current {
        return Ok(());
    }
    files::write_atomic(&game.join(PROXY), &content).map_err(explain_running)
}

/// Puts our files into the state [`install`] leaves them in, but only where they are already: who
/// took them out of the game does not want them back. Returns whether anything had to be done.
pub fn refresh(game: &Path, proxy: &Path, home: &Home) -> Result<bool, Diagnostic> {
    let Proxy::Ours { sha256 } = find_proxy(game)? else {
        return Ok(false);
    };
    if sha256 == files::sha256(&files::read(proxy)?) && names_home(game, home) {
        return Ok(false);
    }
    install(game, proxy, home).map(|()| true)
}

/// Whether [`uninstall`] has something to do. Another program may have replaced our `version.dll`.
pub fn is_present(game: &Path) -> Result<bool, Diagnostic> {
    Ok(game.join(INI).exists() || matches!(find_proxy(game)?, Proxy::Ours { .. }))
}

/// Removes both files. The game is then as Steam installed it.
pub fn uninstall(game: &Path) -> Result<(), Diagnostic> {
    let remove = |path: PathBuf| match fs::remove_file(&path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(explain_running(access_error("delete", &path, &error)))
        }
        _ => Ok(()),
    };
    if matches!(find_proxy(game)?, Proxy::Ours { .. }) {
        remove(game.join(PROXY))?;
    }
    remove(game.join(INI))
}

/// Everything about the game folder that keeps mods from working, or may do so. `proxy` is the
/// `version.dll` that should be there.
pub fn check(game: &Path, proxy: &Path, home: &Home) -> Vec<Diagnostic> {
    let mut problems = find_other_loaders(game);
    let missing = |problem: &str| {
        Diagnostic::new(
            &codes::HOOK_MISSING,
            format!("{problem} in {}", game.display()),
        )
        .help("install Patchbay into the game folder again")
    };
    match find_proxy(game) {
        Err(problem) => problems.push(problem),
        Ok(Proxy::Foreign) => problems.push(foreign(game)),
        Ok(Proxy::Missing) => problems.push(missing("there is no version.dll")),
        Ok(Proxy::Ours { sha256 }) => match files::read(proxy) {
            Err(problem) => problems.push(problem),
            Ok(expected) if files::sha256(&expected) != sha256 => {
                problems.push(missing("there is an outdated version.dll"));
            }
            Ok(_) => {}
        },
    }
    if problems.iter().all(|problem| !problem.is_error()) && !names_home(game, home) {
        problems.push(missing("patchbay.ini names another Patchbay folder"));
    }
    problems
}

/// Whether our `version.dll` in the game folder looks into this Patchbay folder.
fn names_home(game: &Path, home: &Home) -> bool {
    let ini = fs::read_to_string(game.join(INI)).unwrap_or_default();
    let configured = ini
        .lines()
        .find_map(|line| line.strip_prefix("home="))
        .map(Path::new);
    let default = Home::default_folder();
    configured.or(default.as_deref()) == Some(home.folder())
}

/// Warnings about other programs that change the game.
pub fn find_other_loaders(game: &Path) -> Vec<Diagnostic> {
    let loaders: [(&str, &[&str]); 2] = [
        (
            "BepInEx",
            &[
                "BepInEx",
                "winhttp.dll",
                "doorstop_config.ini",
                ".doorstop_version",
            ],
        ),
        ("MelonLoader", &["MelonLoader", "dobby.dll", "NOTICE.txt"]),
    ];
    let mut warnings = Vec::new();
    for (name, traces) in loaders {
        let found: Vec<&str> = traces
            .iter()
            .copied()
            .filter(|trace| game.join(trace).exists())
            .collect();
        // The notice alone could belong to anything.
        if found.is_empty() || found == ["NOTICE.txt"] {
            continue;
        }
        warnings.push(
            Diagnostic::new(
                &codes::OTHER_MOD_LOADER,
                format!(
                    "{name} is installed in the game folder ({})",
                    found.join(", ")
                ),
            )
            .help(format!(
                "remove {name} before you start the game with Patchbay"
            ))
            .note("two mod loaders at once change the same functions and make the game crash"),
        );
    }
    // Other names Windows loads from the game folder; the game itself brings none of them.
    for name in [
        "winmm.dll",
        "dinput8.dll",
        "dxgi.dll",
        "d3d11.dll",
        "d3d12.dll",
        "xinput1_3.dll",
    ] {
        if game.join(name).exists() {
            warnings.push(
                Diagnostic::new(
                    &codes::OTHER_MOD_LOADER,
                    format!("the game folder contains {name}, which is not part of the game"),
                )
                .help("if the game crashes with mods, remove this file with its own program"),
            );
        }
    }
    warnings
}

fn foreign(game: &Path) -> Diagnostic {
    Diagnostic::new(
        &codes::FOREIGN_PROXY,
        format!("{} belongs to another program", game.join(PROXY).display()),
    )
    .help("remove it with the program it came from, then try again")
}

/// Windows only says "access denied" about files of a running program.
fn explain_running(problem: Diagnostic) -> Diagnostic {
    if steam::is_running() {
        Diagnostic::new(
            &codes::GAME_RUNNING,
            "this is not possible while the game is running",
        )
        .help("quit the game and try again")
    } else {
        problem
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn setup() -> (TempDir, PathBuf, PathBuf, Home) {
        let folder = tempfile::tempdir().unwrap();
        let game = folder.path().join("game");
        fs::create_dir(&game).unwrap();
        fs::write(game.join("StageTour.exe"), "game").unwrap();
        let proxy = folder.path().join("version.dll");
        fs::write(&proxy, b"MZ v2 patchbay_loader_start\0").unwrap();
        let home = Home::new(folder.path().join("home")).unwrap();
        (folder, game, proxy, home)
    }

    fn names(game: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(game)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn codes(problems: &[Diagnostic]) -> Vec<&str> {
        problems.iter().map(|problem| problem.code.id).collect()
    }

    #[test]
    fn installs_updates_and_removes_only_its_two_files() {
        let (_folder, game, proxy, home) = setup();
        assert_eq!(codes(&check(&game, &proxy, &home)), ["PB6009"]);
        fs::write(game.join(PROXY), b"MZ v1 patchbay_loader_start\0").unwrap();
        assert_eq!(
            codes(&check(&game, &proxy, &home)),
            ["PB6009"],
            "an old one is not enough"
        );
        install(&game, &proxy, &home).unwrap();
        assert_eq!(
            names(&game),
            ["StageTour.exe", "patchbay.ini", "version.dll"]
        );
        assert_eq!(
            fs::read(game.join(PROXY)).unwrap(),
            fs::read(&proxy).unwrap()
        );
        let ini = fs::read_to_string(game.join(INI)).unwrap();
        assert_eq!(ini, format!("home={}\n", home.folder().display()));
        assert_eq!(codes(&check(&game, &proxy, &home)), Vec::<&str>::new());

        let elsewhere = Home::new("C:\\elsewhere").unwrap();
        assert_eq!(codes(&check(&game, &proxy, &elsewhere)), ["PB6009"]);
        uninstall(&game).unwrap();
        assert_eq!(names(&game), ["StageTour.exe"]);
        uninstall(&game).unwrap();
    }

    #[test]
    fn only_files_that_are_there_are_brought_up_to_date() {
        let (_folder, game, proxy, home) = setup();
        let refresh = |home: &Home| refresh(&game, &proxy, home).unwrap();
        assert!(!refresh(&home));
        assert_eq!(names(&game), ["StageTour.exe"], "nobody asked for them");
        fs::write(game.join(PROXY), b"MZ somebody else").unwrap();
        assert!(!refresh(&home));
        assert_eq!(names(&game), ["StageTour.exe", "version.dll"]);

        fs::write(game.join(PROXY), b"MZ v1 patchbay_loader_start\0").unwrap();
        assert!(refresh(&home));
        assert_eq!(codes(&check(&game, &proxy, &home)), Vec::<&str>::new());
        assert!(!refresh(&home), "it is right now");

        let elsewhere = Home::new("C:\\elsewhere").unwrap();
        assert!(refresh(&elsewhere));
        assert_eq!(codes(&check(&game, &proxy, &elsewhere)), Vec::<&str>::new());
    }

    #[test]
    fn what_is_left_after_another_program_took_our_place_can_be_removed() {
        let (_folder, game, proxy, home) = setup();
        assert!(!is_present(&game).unwrap());
        install(&game, &proxy, &home).unwrap();
        assert!(is_present(&game).unwrap());
        fs::write(game.join(PROXY), b"MZ somebody else").unwrap();
        assert!(is_present(&game).unwrap());
        uninstall(&game).unwrap();
        assert_eq!(names(&game), ["StageTour.exe", "version.dll"]);
        assert!(!is_present(&game).unwrap());
    }

    #[test]
    fn a_foreign_dll_is_never_touched() {
        let (_folder, game, proxy, home) = setup();
        fs::write(game.join(PROXY), b"MZ somebody else").unwrap();
        assert_eq!(install(&game, &proxy, &home).unwrap_err().code.id, "PB6007");
        assert_eq!(
            names(&game),
            ["StageTour.exe", "version.dll"],
            "nothing was added either"
        );
        uninstall(&game).unwrap();
        assert_eq!(fs::read(game.join(PROXY)).unwrap(), b"MZ somebody else");
        assert_eq!(codes(&check(&game, &proxy, &home)), ["PB6007"]);
        // Our own copy must be ours, too.
        fs::write(&proxy, b"MZ damaged").unwrap();
        fs::remove_file(game.join(PROXY)).unwrap();
        assert_eq!(install(&game, &proxy, &home).unwrap_err().code.id, "PB6010");
    }

    #[test]
    fn other_loaders_are_reported_as_warnings() {
        let (_folder, game, proxy, home) = setup();
        install(&game, &proxy, &home).unwrap();
        fs::create_dir(game.join("BepInEx")).unwrap();
        fs::write(game.join("winhttp.dll"), "").unwrap();
        fs::write(game.join("dinput8.dll"), "").unwrap();
        fs::write(game.join("NOTICE.txt"), "").unwrap();
        let problems = check(&game, &proxy, &home);
        assert_eq!(codes(&problems), ["PB6008", "PB6008"]);
        assert!(problems.iter().all(|problem| !problem.is_error()));
        assert!(
            problems[0].message.contains("BepInEx, winhttp.dll"),
            "{}",
            problems[0]
        );
    }

    /// The real `version.dll` files on this computer, if they exist. Nothing is written.
    #[test]
    fn the_system_dll_is_not_mistaken_for_ours() {
        let Some(root) = std::env::var_os("SystemRoot") else {
            return;
        };
        let system = files::read(&PathBuf::from(root).join("System32").join(PROXY)).unwrap();
        assert!(!is_ours(&system));
        let game = steam::Steam::find().and_then(|steam| steam.game());
        if let Ok(game) = game {
            println!(
                "in the real game folder: {:?}",
                find_proxy(&game.folder).unwrap()
            );
        }
    }
}
