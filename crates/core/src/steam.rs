//! Finding the game through Steam, and telling its builds apart.

mod vdf;

use crate::diagnostic::{Diagnostic, codes};
use crate::files;
use crate::task::Task;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};
use vdf::Table;

pub const APP_ID: u32 = 4_452_700;
pub const GAME_EXE: &str = "StageTour.exe";
const CODE: &str = "GameAssembly.dll";
const METADATA: &str = "StageTour_Data/il2cpp_data/Metadata/global-metadata.dat";

/// `StateFlags` in Steam's record of a game.
const FULLY_INSTALLED: u32 = 4;
const RUNNING: u32 = 64;

#[derive(Debug, Clone)]
pub struct Steam {
    pub folder: PathBuf,
}

/// The installed game, as Steam describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Game {
    pub folder: PathBuf,
    /// The number shown under Properties > Updates.
    pub steam_build: String,
    /// `public`, or the name of a beta.
    pub branch: String,
    /// Installed completely, with no update waiting or running.
    pub ready: bool,
}

impl Steam {
    /// Asks the Windows registry.
    #[cfg(windows)]
    pub fn find() -> Result<Self, Diagnostic> {
        use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
        use windows_sys::w;
        let places = [
            (
                HKEY_CURRENT_USER,
                w!("Software\\Valve\\Steam"),
                w!("SteamPath"),
            ),
            (
                HKEY_LOCAL_MACHINE,
                w!("SOFTWARE\\WOW6432Node\\Valve\\Steam"),
                w!("InstallPath"),
            ),
        ];
        places
            .into_iter()
            .filter_map(|(root, key, value)| unsafe { windows::registry_text(root, key, value) })
            // Steam writes this path with `/`.
            .map(|path| Self::at(path.replace('/', "\\")))
            .find(|steam| steam.exe().is_file())
            .ok_or_else(|| {
                Diagnostic::new(
                    &codes::STEAM_NOT_FOUND,
                    "Steam was not found on this computer",
                )
                .help("install Steam and start it once")
            })
    }

    pub fn at(folder: impl Into<PathBuf>) -> Self {
        Self {
            folder: folder.into(),
        }
    }

    pub fn exe(&self) -> PathBuf {
        self.folder.join("steam.exe")
    }

    /// Every folder games can be installed in. Drives that are not connected are left out.
    pub fn libraries(&self) -> Result<Vec<PathBuf>, Diagnostic> {
        let table = read_vdf(&self.folder.join("steamapps").join("libraryfolders.vdf"))?;
        let mut found = vec![self.folder.clone()];
        let folders = table
            .table("libraryfolders")
            .map(Table::tables)
            .into_iter()
            .flatten();
        for path in folders
            .filter_map(|(_, folder)| folder.text("path"))
            .map(PathBuf::from)
        {
            let same = |other: &PathBuf| other.as_os_str().eq_ignore_ascii_case(&path);
            if path.is_absolute() && path.is_dir() && !found.iter().any(same) {
                found.push(path);
            }
        }
        Ok(found)
    }

    pub fn game(&self) -> Result<Game, Diagnostic> {
        for library in self.libraries()? {
            let apps = library.join("steamapps");
            let record = apps.join(format!("appmanifest_{APP_ID}.acf"));
            if record.is_file() {
                return Game::read(&record, &apps);
            }
        }
        Err(Diagnostic::new(
            &codes::GAME_NOT_FOUND,
            "STAGE TOUR is not installed in Steam",
        )
        .help("install the game in Steam, then try again"))
    }
}

impl Game {
    fn read(record: &Path, apps: &Path) -> Result<Self, Diagnostic> {
        let table = read_vdf(record)?;
        let strange = |problem: &str| {
            Diagnostic::new(
                &codes::STEAM_FILE,
                format!("{} cannot be understood: {problem}", record.display()),
            )
        };
        let state = table
            .table("AppState")
            .ok_or_else(|| strange("it has no AppState"))?;
        let text = |key: &str| {
            state
                .text(key)
                .ok_or_else(|| strange(&format!("it has no {key}")))
        };
        let name = text("installdir")?;
        if crate::package::check_path(name).is_err() || name.contains('/') {
            return Err(strange("the folder name is not valid"));
        }
        let folder = apps.join("common").join(name);
        if !folder.join(GAME_EXE).is_file() {
            return Err(Diagnostic::new(
                &codes::GAME_NOT_FOUND,
                format!(
                    "Steam lists STAGE TOUR, but {} is missing",
                    folder.join(GAME_EXE).display()
                ),
            )
            .help("let Steam verify the game files"));
        }
        let flags: u32 = text("StateFlags")?
            .parse()
            .map_err(|_| strange("StateFlags is wrong"))?;
        let branch = state
            .table("UserConfig")
            .and_then(|config| config.text("BetaKey"));
        Ok(Self {
            folder,
            steam_build: text("buildid")?.to_owned(),
            branch: branch
                .filter(|name| !name.is_empty())
                .unwrap_or("public")
                .to_owned(),
            ready: flags & !RUNNING == FULLY_INSTALLED,
        })
    }
}

fn read_vdf(path: &Path) -> Result<Table, Diagnostic> {
    let text = String::from_utf8_lossy(&files::read(path)?).into_owned();
    vdf::parse(&text).map_err(|problem| {
        Diagnostic::new(
            &codes::STEAM_FILE,
            format!("{} cannot be understood: {problem}", path.display()),
        )
        .help("restart Steam, which writes the file again")
    })
}

/// Identifies a build by the contents of the files everything depends on. Steam's build number is
/// not enough: it does not change when a file on disk is replaced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildHashes {
    /// Lower-case hexadecimal SHA-256 of `GameAssembly.dll`.
    pub game_assembly: String,
    /// Of `global-metadata.dat`.
    pub metadata: String,
}

impl BuildHashes {
    /// The build id used for folders and in the registry: the first twelve digits of both hashes,
    /// such as `0efd7202b22a-e9e01f31ca0a`. The index of the game (`patchbay-gameapi`) uses the
    /// same one.
    pub fn id(&self) -> String {
        format!("{}-{}", &self.game_assembly[..12], &self.metadata[..12])
    }
}

pub fn is_build_id(text: &str) -> bool {
    let half = |half: &str| {
        half.len() == 12 && half.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    };
    text.split_once('-')
        .is_some_and(|(code, metadata)| half(code) && half(metadata))
}

/// What the hash of a file is remembered by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Remembered {
    size: u64,
    /// Nanoseconds since 1970.
    modified: u128,
    sha256: String,
}

/// Hashes the game's code and metadata, about 170 MB. The result is kept in `cache`, a file, for as
/// long as size and modification time of both stay the same.
pub fn hash_build(game: &Path, cache: &Path, task: Task) -> Result<BuildHashes, Diagnostic> {
    let mut known: BTreeMap<PathBuf, Remembered> = std::fs::read(cache)
        .ok()
        .and_then(|text| serde_json::from_slice(&text).ok())
        .unwrap_or_default();
    known.retain(|_, file| files::is_sha256(&file.sha256));
    let before = known.clone();
    let mut hash = |name: &str| {
        let path = game.join(name);
        let fail = |error: std::io::Error| files::access_error("read", &path, &error);
        let data = path.metadata().map_err(fail)?;
        let modified = data.modified().map_err(fail)?;
        let modified = modified
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        if let Some(old) = known.get(&path)
            && old.size == data.len()
            && old.modified == modified
        {
            return Ok(old.sha256.clone());
        }
        let sha256 = files::sha256_file(&path, "Identifying the game version", task)?;
        known.insert(
            path,
            Remembered {
                size: data.len(),
                modified,
                sha256: sha256.clone(),
            },
        );
        Ok(sha256)
    };
    let hashes = BuildHashes {
        game_assembly: hash(CODE)?,
        metadata: hash(METADATA)?,
    };
    if known != before {
        let text = serde_json::to_vec_pretty(&known).expect("paths come from text");
        files::write_atomic(cache, &text)?;
    }
    Ok(hashes)
}

/// Whether the game is running now, however it was started.
pub fn is_running() -> bool {
    any_process(|_, name| name.eq_ignore_ascii_case(GAME_EXE))
}

/// Whether this process still exists and is the game. Windows uses numbers again.
pub(crate) fn is_game_process(process: u32) -> bool {
    any_process(|id, name| id == process && name.eq_ignore_ascii_case(GAME_EXE))
}

/// Closes the game: first as the cross of its window does, so that it can save, and by force if it is
/// still there after some seconds. The caller waits.
pub fn stop() -> Result<(), Diagnostic> {
    stop_program(GAME_EXE, Duration::from_secs(8))
}

fn stop_program(name: &str, patience: Duration) -> Result<(), Diagnostic> {
    /// By force it takes moments.
    const END: Duration = Duration::from_secs(5);
    let started = Instant::now();
    let mut is_asked = false;
    loop {
        let mut processes = Vec::new();
        any_process(|id, other| {
            if other.eq_ignore_ascii_case(name) {
                processes.push(id);
            }
            false
        });
        if processes.is_empty() {
            return Ok(());
        }
        let waited = started.elapsed();
        if waited > patience + END {
            let message = "the game does not close, and Windows did not let Patchbay end it";
            return Err(Diagnostic::new(&codes::GAME_RUNNING, message)
                .help("close the game yourself, if necessary in the Task Manager of Windows"));
        } else if waited > patience {
            for process in processes {
                end(process, name);
            }
        } else if !is_asked {
            // While it is still starting there is no window yet.
            is_asked = ask_to_close(&processes);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(windows)]
use windows::{any_process, ask_to_close, end};

#[cfg(not(windows))]
fn any_process(_matches: impl FnMut(u32, &str) -> bool) -> bool {
    false
}

#[cfg(not(windows))]
fn ask_to_close(_processes: &[u32]) -> bool {
    false
}

#[cfg(not(windows))]
fn end(_process: u32, _name: &str) {}

#[cfg(windows)]
mod windows {
    use std::path::Path;
    use windows_sys::Win32::Foundation::{CloseHandle, HWND, INVALID_HANDLE_VALUE, LPARAM};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Registry::{HKEY, RRF_RT_REG_SZ, RegGetValueW};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
        QueryFullProcessImageNameW, TerminateProcess,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GW_OWNER, GetWindow, GetWindowThreadProcessId, IsWindowVisible, PostMessageW,
        WM_CLOSE,
    };
    use windows_sys::core::{BOOL, PCWSTR};

    /// # Safety
    /// `key` and `value` must be nul-terminated.
    pub unsafe fn registry_text(root: HKEY, key: PCWSTR, value: PCWSTR) -> Option<String> {
        let mut buffer = [0u16; 1024];
        let mut size = size_of_val(&buffer) as u32;
        let status = unsafe {
            RegGetValueW(
                root,
                key,
                value,
                RRF_RT_REG_SZ,
                core::ptr::null_mut(),
                buffer.as_mut_ptr().cast(),
                &mut size,
            )
        };
        (status == 0)
            .then(|| from_wide(&buffer))
            .filter(|text| !text.is_empty())
    }

    /// Whether any of their windows got the message that a click on its cross sends.
    pub fn ask_to_close(processes: &[u32]) -> bool {
        struct Search<'a> {
            processes: &'a [u32],
            found: bool,
        }
        unsafe extern "system" fn look(window: HWND, search: LPARAM) -> BOOL {
            // SAFETY: it is the pointer given to EnumWindows below, which calls this from inside.
            let search = unsafe { &mut *(search as *mut Search) };
            let mut process = 0;
            unsafe { GetWindowThreadProcessId(window, &mut process) };
            if search.processes.contains(&process)
                && unsafe { IsWindowVisible(window) } != 0
                && unsafe { GetWindow(window, GW_OWNER) }.is_null()
            {
                search.found |= unsafe { PostMessageW(window, WM_CLOSE, 0, 0) } != 0;
            }
            1
        }
        let mut search = Search {
            processes,
            found: false,
        };
        unsafe { EnumWindows(Some(look), &raw mut search as LPARAM) };
        search.found
    }

    /// Ends this process if it is still the program with this name. Windows uses numbers again.
    pub fn end(process: u32, name: &str) {
        let rights = PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION;
        let handle = unsafe { OpenProcess(rights, 0, process) };
        if handle.is_null() {
            return;
        }
        let mut path = [0u16; 1024];
        let mut size = path.len() as u32;
        let is_known = unsafe {
            QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, path.as_mut_ptr(), &mut size)
        } != 0;
        let path = from_wide(&path);
        let file = Path::new(&path).file_name();
        if is_known && file.is_some_and(|file| file.eq_ignore_ascii_case(name)) {
            unsafe { TerminateProcess(handle, 1) };
        }
        unsafe { CloseHandle(handle) };
    }

    pub fn any_process(mut matches: impl FnMut(u32, &str) -> bool) -> bool {
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut entry: PROCESSENTRY32W = unsafe { core::mem::zeroed() };
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = unsafe { Process32FirstW(snapshot, &mut entry) };
        let mut found = false;
        while more != 0 && !found {
            found = matches(entry.th32ProcessID, &from_wide(&entry.szExeFile));
            more = unsafe { Process32NextW(snapshot, &mut entry) };
        }
        unsafe { CloseHandle(snapshot) };
        found
    }

    fn from_wide(text: &[u16]) -> String {
        let end = text
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(text.len());
        String::from_utf16_lossy(&text[..end])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// With a name of its own, because a real game may be running.
    #[cfg(windows)]
    #[test]
    fn a_program_that_does_not_close_is_ended() {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        const NO_WINDOW: u32 = 0x0800_0000;
        let folder = tempfile::tempdir().unwrap();
        let name = format!("patchbay-test-{}.exe", std::process::id());
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        fs::copy(system.join("System32/cmd.exe"), folder.path().join(&name)).unwrap();
        // It waits for commands.
        let mut child = Command::new(folder.path().join(&name))
            .creation_flags(NO_WINDOW)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        windows::end(child.id(), "another.exe");
        assert!(any_process(|id, _| id == child.id()), "it is another one");
        stop_program(&name.to_uppercase(), Duration::from_millis(300)).unwrap();
        assert_eq!(child.wait().unwrap().code(), Some(1), "by force");
        stop_program(&name, Duration::ZERO).unwrap();
    }

    /// A Steam installation with a second library that contains the game.
    pub fn fake_steam(folder: &Path, flags: u32) -> Steam {
        let (steam, library) = (folder.join("Steam"), folder.join("Library"));
        let game = library.join("steamapps/common/STAGE TOUR");
        fs::create_dir_all(steam.join("steamapps")).unwrap();
        fs::create_dir_all(game.join("StageTour_Data/il2cpp_data/Metadata")).unwrap();
        let path = library.to_str().unwrap().replace('\\', "\\\\");
        let gone = "Z:\\\\not\\\\there";
        let libraries = format!(
            "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{path}\"\n\t\t\"apps\"\n\t\t{{\n\
             \t\t\t\"{APP_ID}\"\t\t\"1\"\n\t\t}}\n\t}}\n\t\"1\" {{ \"path\" \"{gone}\" }}\n}}\n"
        );
        fs::write(steam.join("steamapps/libraryfolders.vdf"), libraries).unwrap();
        let record = format!(
            "\"AppState\"\n{{\n\t\"appid\"\t\t\"{APP_ID}\"\n\t\"StateFlags\"\t\t\"{flags}\"\n\
             \t\"installdir\"\t\t\"STAGE TOUR\"\n\t\"buildid\"\t\t\"27382270\"\n\
             \t\"UserConfig\"\n\t{{\n\t\t\"BetaKey\"\t\t\"preview\"\n\t}}\n}}\n"
        );
        let name = format!("steamapps/appmanifest_{APP_ID}.acf");
        fs::write(library.join(name), record).unwrap();
        for (name, content) in [(GAME_EXE, "exe"), (CODE, "code"), (METADATA, "metadata")] {
            fs::write(game.join(name), content).unwrap();
        }
        Steam::at(steam)
    }

    #[test]
    fn finds_the_game_in_another_library() {
        let folder = tempfile::tempdir().unwrap();
        let steam = fake_steam(folder.path(), 4);
        assert_eq!(
            steam.libraries().unwrap().len(),
            2,
            "a missing drive is ignored"
        );
        let game = steam.game().unwrap();
        assert!(game.folder.ends_with("STAGE TOUR"));
        assert_eq!(
            (game.steam_build.as_str(), game.branch.as_str()),
            ("27382270", "preview")
        );
        assert!(game.ready);
    }

    #[test]
    fn an_update_or_a_missing_game_is_noticed() {
        // Update required, update running, uninstalling, being verified; and simply running.
        for (flags, ready) in [
            (6, false),
            (1030, false),
            (2052, false),
            (36, false),
            (68, true),
        ] {
            let folder = tempfile::tempdir().unwrap();
            assert_eq!(
                fake_steam(folder.path(), flags).game().unwrap().ready,
                ready,
                "{flags}"
            );
        }
        let folder = tempfile::tempdir().unwrap();
        let steam = fake_steam(folder.path(), 4);
        let game = steam.game().unwrap();
        fs::remove_file(game.folder.join(GAME_EXE)).unwrap();
        assert_eq!(steam.game().unwrap_err().code.id, "PB6004");
        let record = folder
            .path()
            .join(format!("Library/steamapps/appmanifest_{APP_ID}.acf"));
        fs::write(&record, "\"AppState\" { \"installdir\" \"../../x\" }").unwrap();
        assert_eq!(steam.game().unwrap_err().code.id, "PB6016");
        fs::remove_file(&record).unwrap();
        assert_eq!(steam.game().unwrap_err().code.id, "PB6004");
    }

    #[test]
    fn hashes_are_remembered_until_a_file_changes() {
        let folder = tempfile::tempdir().unwrap();
        let game = fake_steam(folder.path(), 4).game().unwrap().folder;
        let cache = folder.path().join("games/hashes.json");
        let first = hash_build(&game, &cache, Task::quiet()).unwrap();
        assert_eq!(first.game_assembly, files::sha256(b"code"));
        assert!(is_build_id(&first.id()), "{}", first.id());

        // Prove that the cache is used by planting another value.
        let planted = "7".repeat(64);
        let text = fs::read_to_string(&cache)
            .unwrap()
            .replace(&first.metadata, &planted);
        fs::write(&cache, text).unwrap();
        assert_eq!(
            hash_build(&game, &cache, Task::quiet()).unwrap().metadata,
            planted
        );
        fs::write(game.join(METADATA), "changed!").unwrap();
        let changed = hash_build(&game, &cache, Task::quiet()).unwrap();
        assert_eq!(changed.metadata, files::sha256(b"changed!"));
        assert_ne!(changed.id(), first.id());
    }

    #[test]
    fn running_programs_are_found() {
        let own = std::env::current_exe().unwrap();
        let own = own.file_name().unwrap().to_str().unwrap();
        assert!(any_process(
            |id, name| id == std::process::id() && name == own
        ));
        assert!(!any_process(|_, name| name == "no such program.exe"));
        assert!(!is_game_process(std::process::id()));
    }

    /// Reads the real installation if there is one. Nothing is written.
    #[test]
    fn the_real_steam_files_are_understood() {
        let Ok(steam) = Steam::find() else { return };
        assert!(!steam.libraries().unwrap().is_empty());
        if let Ok(game) = steam.game() {
            assert!(game.folder.join(GAME_EXE).is_file());
            assert!(game.steam_build.parse::<u64>().is_ok());
            println!("{game:?}");
        }
    }
}
