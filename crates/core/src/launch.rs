//! Starting the game with an instance.
//!
//! [`prepare`] checks everything and works out the plan, [`Prepared::start`] writes it and asks Steam
//! to start the game, [`Session`] watches it run. What was checked is what runs: the plan names every
//! code file with its hash, and the loader compares it again.

mod check;
mod session;

pub use check::{Prepared, prepare, shared_code};
pub use session::{
    Level, LogEntry, LogReader, ModState, ModStatus, Phase, Session, SessionError, Status, logs,
};

use crate::diagnostic::{Diagnostic, codes};
use crate::files;
use crate::home::Home;
use crate::install::{self, Proxy};
use crate::instance::INDEX_NAME;
use crate::package::is_managed_dll;
use crate::registry::Catalog;
use crate::sandbox::WayOut;
use crate::steam::{self, GAME_EXE};
use crate::task::Task;
use crate::version::Version;
use patchbay_plan::{FORMAT, Mode, Plan};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

const ARGUMENT: &str = "--patchbay=";
/// The loader gives up after two minutes itself. If it does not even start, we end the game.
const INDEX_LIMIT: Duration = Duration::from_secs(150);

/// Everything around an instance that decides whether it can run.
#[derive(Clone, Copy)]
pub struct Environment<'a> {
    pub home: &'a Home,
    pub components: &'a Components,
    /// Folder of the game.
    pub game: &'a Path,
    /// [`steam::BuildHashes::id`]
    pub build: &'a str,
    /// Version of the mod API.
    pub patchbay: &'a Version,
    /// Knows which mods were withdrawn. A remembered one is enough.
    pub catalog: Option<&'a Catalog>,
    /// The program that changes mods while the game runs, if there is one.
    pub helper: Option<&'a Path>,
    /// Brings all of .NET into the game. Only for Patchbay's own tests of the game, see
    /// `Backend::without_sandbox` in `patchbay-launcher`.
    pub without_sandbox: bool,
}

/// Patchbay's own files of one version: `<home>\components\<version>\`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Components {
    folder: PathBuf,
}

impl Components {
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        Self {
            folder: folder.into(),
        }
    }

    pub fn loader(&self) -> PathBuf {
        self.folder.join("patchbay_loader.dll")
    }

    /// Our `version.dll`, to be copied next to the game.
    pub fn proxy(&self) -> PathBuf {
        self.folder.join("version.dll")
    }

    pub fn runtime(&self) -> PathBuf {
        self.folder.join("Patchbay.Runtime.dll")
    }

    /// The mod API.
    pub fn api(&self) -> PathBuf {
        self.folder.join("Patchbay.dll")
    }

    /// The part of the mod API that is specific to the game. It needs the bindings.
    pub fn game_api(&self) -> PathBuf {
        self.folder.join("Patchbay.Game.dll")
    }

    /// `coreclr.dll` and the .NET base library in one folder.
    pub fn dotnet(&self) -> PathBuf {
        self.folder.join("dotnet")
    }

    /// Of .NET and of all libraries, as one text.
    pub fn licences(&self) -> PathBuf {
        self.folder.join("THIRD-PARTY.txt")
    }

    /// Reports every file that is missing.
    pub fn check(&self) -> Vec<Diagnostic> {
        let dotnet = self.dotnet();
        let files = [
            self.loader(),
            self.proxy(),
            self.runtime(),
            self.api(),
            self.game_api(),
            dotnet.join("coreclr.dll"),
            dotnet.join("System.Private.CoreLib.dll"),
        ];
        files
            .into_iter()
            .filter(|file| !file.is_file())
            .map(|file| {
                let message = format!("{} is missing", file.display());
                Diagnostic::new(&codes::COMPONENTS_MISSING, message)
                    .help("start Patchbay again, which puts its files back")
            })
            .collect()
    }

    /// Files of the .NET base library, sorted: those that exist in the game, or all of them. Of what
    /// is closed to mods, those that Patchbay itself needs for the internet are there.
    pub fn framework(&self, all: bool) -> Result<Vec<String>, Diagnostic> {
        let folder = self.dotnet();
        let fail = |error: std::io::Error| files::access_error("list", &folder, &error);
        let mut names = Vec::new();
        for entry in std::fs::read_dir(&folder).map_err(fail)? {
            let entry = entry.map_err(fail)?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let Some(assembly) = name.strip_suffix(".dll") else {
                continue;
            };
            let is_there =
                all || INTERNET.contains(&assembly) || WayOut::through_assembly(assembly).is_none();
            if is_there && has_managed_header(&entry.path())? {
                names.push(name);
            }
        }
        names.sort();
        Ok(names)
    }
}

/// What `Mod.Internet` is made of. The runtime does not load these for the code of a mod.
const INTERNET: &[&str] = &[
    "Microsoft.Win32.Registry",
    "System.Net.Http",
    "System.Net.NameResolution",
    "System.Net.NetworkInformation",
    "System.Net.Primitives",
    "System.Net.Quic",
    "System.Net.Security",
    "System.Net.Sockets",
    "System.Net.WebHeaderCollection",
    "System.Net.WebSockets",
    "System.Net.WebSockets.Client",
];

/// The folder also contains native DLLs. The header is at the start, so not all of the 70 MB are
/// read.
fn has_managed_header(path: &Path) -> Result<bool, Diagnostic> {
    let mut start = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(4096).read_to_end(&mut start))
        .map_err(|error| files::access_error("read", path, &error))?;
    Ok(is_managed_dll(&start))
}

/// What `version.dll` reads. Both paths are inside the home folder, which has no line breaks.
fn write_launch_files(home: &Home, loader: &Path, plan: &Plan) -> Result<(), Diagnostic> {
    let path = home.plan(&plan.instance);
    files::write_atomic(&path, plan.to_json().as_bytes())?;
    let ini = format!("loader={}\nplan={}\n", loader.display(), path.display());
    files::write_atomic(&home.launch_file(&plan.instance), ini.as_bytes())
}

/// Starts the game for a few seconds to write the index of its types, and returns the path of the
/// index. The game does not get as far as a window. Needs an installed `version.dll`.
pub fn create_index(
    home: &Home,
    components: &Components,
    game: &Path,
    build: &str,
    task: Task,
) -> Result<PathBuf, Diagnostic> {
    // Without our DLL the game would start normally.
    if !matches!(install::find_proxy(game)?, Proxy::Ours { .. }) {
        return Err(Diagnostic::new(
            &codes::HOOK_MISSING,
            format!("there is no version.dll of Patchbay in {}", game.display()),
        )
        .help("install Patchbay into the game folder first"));
    }
    let output = home.game_index(build);
    let unfinished = output.with_extension("unfinished");
    let log = home.log(INDEX_NAME);
    for old in [&unfinished, &log] {
        delete_old(old)?;
    }
    files::create_folder(output.parent().unwrap_or(home.folder()))?;
    let plan = Plan {
        format: FORMAT,
        instance: INDEX_NAME.to_owned(),
        mode: Mode::Index {
            output: unfinished.clone(),
        },
        log: log.clone(),
    };
    write_launch_files(home, &components.loader(), &plan)?;
    let mut command = Command::new(game.join(GAME_EXE));
    command
        .arg(format!("{ARGUMENT}{INDEX_NAME}"))
        .current_dir(game);
    run_index(command, &unfinished, &log, INDEX_LIMIT, task)?;
    std::fs::rename(&unfinished, &output)
        .map_err(|error| files::access_error("write", &output, &error))?;
    Ok(output)
}

fn run_index(
    mut command: Command,
    output: &Path,
    log: &Path,
    limit: Duration,
    task: Task,
) -> Result<(), Diagnostic> {
    /// Ends the game if we return early.
    struct Guard(Child);
    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let fail = |problem: String| {
        Diagnostic::new(&codes::INDEX_FAILED, problem)
            .help(format!("read {} for the reason", log.display()))
    };
    let program = command.get_program().display().to_string();
    let child = command
        .spawn()
        .map_err(|error| fail(format!("cannot start {program}: {error}")))?;
    let mut child = Guard(child);
    let started = Instant::now();
    let status = loop {
        task.step("Analysing the game", started.elapsed().as_secs(), None)?;
        match child.0.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < limit => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Ok(None) => return Err(fail("the game did not answer in time and was ended".into())),
            Err(error) => return Err(fail(format!("cannot watch {program}: {error}"))),
        }
    };
    if !status.success() || !output.is_file() {
        let code = status.code().unwrap_or(-1);
        return Err(fail(format!(
            "the game ended without a result (code {code})"
        )));
    }
    Ok(())
}

fn delete_old(path: &Path) -> Result<(), Diagnostic> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(files::access_error("delete", path, &error))
        }
        _ => Ok(()),
    }
}

/// Steam passes everything after the number on to the game.
fn steam_command(steam: &steam::Steam, instance: &str) -> Command {
    let mut command = Command::new(steam.exe());
    command.args([
        "-applaunch",
        &steam::APP_ID.to_string(),
        &format!("{ARGUMENT}{instance}"),
    ]);
    command
}

#[cfg(test)]
mod tests;
