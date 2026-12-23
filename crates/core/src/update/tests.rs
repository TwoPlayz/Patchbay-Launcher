use super::program::is_program;
use super::*;
use crate::diagnostic::codes;
use crate::registry::Reply;
use serde_json::{Value, json};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tempfile::TempDir;
use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

// ---- What GitHub says ----

/// Answers every request with the same bytes, or with nothing at all. Like the real one it never
/// sends more than it is asked for.
struct Server {
    content: Option<Vec<u8>>,
    /// Happens while it answers.
    meanwhile: Box<dyn Fn() + Send + Sync>,
}

impl Server {
    fn new(content: impl Into<Vec<u8>>) -> Self {
        Self {
            content: Some(content.into()),
            meanwhile: Box::new(|| {}),
        }
    }

    fn silent() -> Self {
        Self {
            content: None,
            ..Self::new("")
        }
    }
}

impl Source for Server {
    fn get(&self, fetch: &Fetch, out: &mut dyn Write, task: Task) -> Result<Reply, Diagnostic> {
        let content = self.content.as_ref();
        let content = content
            .ok_or_else(|| Diagnostic::new(&codes::REGISTRY_UNREACHABLE, "nobody answers"))?;
        for part in content.chunks(1 << 20) {
            task.step(fetch.what, 0, Some(content.len() as u64))?;
            out.write_all(part).unwrap();
        }
        (self.meanwhile)();
        if content.len() as u64 > fetch.limit {
            return Err(Diagnostic::new(&codes::REGISTRY_TOO_LARGE, "too large"));
        }
        Ok(Reply::Found { etag: None })
    }
}

/// An answer as GitHub gives it, without what nobody reads here.
fn answer() -> Value {
    json!({
        "html_url": "https://github.com/TwoPlayz/Patchbay-Launcher/releases/tag/v1.3.0",
        "tag_name": "v1.3.0",
        "name": "Patchbay 1.3.0",
        "draft": false,
        "prerelease": false,
        "body": "- It is **faster**",
        "assets": [
            {
                "name": "Patchbay-Dev.zip",
                "size": 5000,
                "digest": format!("sha256:{}", "b".repeat(64)),
                "browser_download_url":
                    "https://github.com/TwoPlayz/Patchbay-Launcher/releases/download/v1.3.0/Patchbay-Dev.zip"
            },
            {
                "name": "Patchbay.exe",
                "size": 60_000_000,
                "digest": format!("sha256:{}", "a".repeat(64)),
                "browser_download_url":
                    "https://github.com/TwoPlayz/Patchbay-Launcher/releases/download/v1.3.0/Patchbay.exe"
            }
        ]
    })
}

fn found(answer: &Value, current: &str) -> Option<Release> {
    let server = Server::new(answer.to_string());
    find(&server, &current.parse().unwrap(), Task::quiet()).unwrap()
}

#[test]
fn a_newer_release_is_found() {
    let release = found(&answer(), "1.2.9").unwrap();
    assert_eq!(release.version.to_string(), "1.3.0");
    assert_eq!(release.notes, "- It is **faster**");
    assert_eq!(
        (release.size, release.sha256.as_str()),
        (60_000_000, &*"a".repeat(64))
    );
    assert!(release.address.ends_with("/v1.3.0/Patchbay.exe"));
    assert_eq!(release.page(), answer()["html_url"].as_str().unwrap());
    let mut without_text = answer();
    without_text["body"] = Value::Null;
    assert_eq!(found(&without_text, "1.2.9").unwrap().notes, "");
}

#[test]
fn versions_are_compared_as_numbers() {
    for (current, is_newer) in [
        ("0.1.0", true),
        ("1.2.10", true),
        ("1.3.0-beta.1", true),
        ("1.3.0", false),
        ("1.3.1-beta.1", false),
        ("1.10.0", false),
        ("2.0.0", false),
    ] {
        assert_eq!(found(&answer(), current).is_some(), is_newer, "{current}");
    }
}

#[test]
fn a_release_that_cannot_be_used_is_not_offered() {
    type Edit = fn(&mut Value);
    let wrong: [(&str, Edit); 21] = [
        ("a draft", |a| a["draft"] = true.into()),
        ("a preview", |a| a["prerelease"] = true.into()),
        ("not said whether", |a| a["prerelease"] = Value::Null),
        ("a tag of a preview", |a| {
            a["tag_name"] = "v1.4.0-rc.1".into()
        }),
        ("a tag without v", |a| a["tag_name"] = "1.4.0".into()),
        ("a tag that is a word", |a| a["tag_name"] = "vnext".into()),
        ("half a version", |a| a["tag_name"] = "v1.4".into()),
        ("no tag", |a| a["tag_name"] = Value::Null),
        ("no files", |a| a["assets"] = json!([])),
        ("only the zip file of the first release", |a| {
            a["assets"][1]["name"] = "Patchbay.zip".into();
        }),
        ("no hash", |a| a["assets"][1]["digest"] = Value::Null),
        ("another hash", |a| {
            a["assets"][1]["digest"] = format!("sha512:{}", "a".repeat(128)).into();
        }),
        ("half a hash", |a| {
            a["assets"][1]["digest"] = "sha256:abc".into();
        }),
        ("no size", |a| a["assets"][1]["size"] = Value::Null),
        ("an empty file", |a| a["assets"][1]["size"] = 0.into()),
        ("too large", |a| {
            a["assets"][1]["size"] = (MAX_PROGRAM + 1).into();
        }),
        ("another host", |a| {
            a["assets"][1]["browser_download_url"] =
                "https://github.com.evil.example/x/releases/download/v1.3.0/Patchbay.exe".into();
        }),
        ("another host behind an @", |a| {
            a["assets"][1]["browser_download_url"] =
                "https://github.com@evil.example/x/releases/download/v1.3.0/Patchbay.exe".into();
        }),
        ("no https", |a| {
            a["assets"][1]["browser_download_url"] =
                "http://github.com/x/releases/download/v1.3.0/Patchbay.exe".into();
        }),
        ("a page of somebody", |a| {
            a["assets"][1]["browser_download_url"] = "https://github.com/x/Patchbay.exe".into();
        }),
        ("no address", |a| {
            a["assets"][1]["browser_download_url"] = Value::Null;
        }),
    ];
    for (what, edit) in wrong {
        let mut answer = answer();
        edit(&mut answer);
        assert_eq!(found(&answer, "0.1.0"), None, "{what}");
    }
    for text in ["", "null", "<html>", "{\"message\":\"Not Found\"}"] {
        let result = find(&Server::new(text), &Version::new(0, 1, 0), Task::quiet());
        assert_eq!(result.unwrap(), None, "{text}");
    }
    let nobody = find(&Server::silent(), &Version::new(0, 1, 0), Task::quiet());
    assert_eq!(nobody.unwrap_err().code.id, "PB5101");
}

#[test]
fn only_hosts_of_github_are_asked() {
    for host in [
        "github.com",
        "api.github.com",
        "release-assets.githubusercontent.com",
    ] {
        assert!(is_github(host), "{host}");
    }
    for host in [
        "",
        "evilgithub.com",
        "github.com.evil.example",
        "githubusercontent.com",
        "someone.github.io",
        ".github.com",
        "localhost",
    ] {
        assert!(!is_github(host), "{host}");
    }
}

// ---- Taking the place of a program ----

/// The programs below are copies of this one, which start here. What they do is written at their
/// end, so every one of them is another file.
const ARGUMENTS: [&str; 2] = ["--exact", "update::tests::stand_in"];
const MARK: &[u8] = b"\nrole: ";

fn program(role: &str) -> Vec<u8> {
    let own = fs::read(std::env::current_exe().unwrap()).unwrap();
    [&own, MARK, role.as_bytes()].concat()
}

/// No test, but what such a program does.
#[test]
fn stand_in() {
    let own = running();
    let content = fs::read(std::env::current_exe().unwrap()).unwrap();
    let Some(place) = content[content.len() - 40..]
        .windows(MARK.len())
        .position(|part| part == MARK)
    else {
        return;
    };
    let role = &content[content.len() - 40 + place + MARK.len()..];
    let folder = std::env::current_exe().unwrap().with_file_name("");
    match std::str::from_utf8(role).unwrap() {
        "works" => {
            say_ready();
            own.tidy();
            fs::write(folder.join("opened"), "").unwrap();
            std::process::exit(0);
        }
        "ends" => std::process::exit(1),
        "stays" => std::thread::sleep(Duration::from_secs(30)),
        "updates" => {
            let next = fs::read(folder.join("next")).unwrap();
            let result = own.replace(&release(&next), &Server::new(next), Task::quiet());
            let result = result.map_or_else(|problem| problem.message, |()| "done".to_owned());
            fs::write(folder.join("result"), result).unwrap();
            std::process::exit(0);
        }
        role => panic!("{role}?"),
    }
}

fn running() -> Program {
    with_arguments(Program::running().unwrap())
}

fn with_arguments(mut program: Program) -> Program {
    program.arguments = ARGUMENTS.map(str::to_owned).to_vec();
    program
}

fn release(content: &[u8]) -> Release {
    Release {
        version: Version::new(1, 3, 0),
        notes: String::new(),
        address: "https://github.com/x/releases/download/v1.3.0/Patchbay.exe".into(),
        size: content.len() as u64,
        sha256: files::sha256(content),
    }
}

/// A folder with a program in it.
struct Place(TempDir);

impl Place {
    const OLD: &str = "the old program";

    fn new() -> Self {
        let place = Self(tempfile::tempdir().unwrap());
        fs::write(place.exe(), Self::OLD).unwrap();
        place
    }

    /// The player gave it this name.
    fn exe(&self) -> PathBuf {
        self.file("My Patchbay.exe")
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn program(&self) -> Program {
        with_arguments(Program::at(self.exe()))
    }

    fn files(&self) -> Vec<String> {
        let entries = fs::read_dir(self.0.path()).unwrap();
        let mut names: Vec<_> = entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn wait_for(&self, files: &[&str]) {
        let since = Instant::now();
        while self.files() != files {
            assert!(
                since.elapsed() < Duration::from_secs(20),
                "{:?} instead of {files:?}",
                self.files()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Tries to update to a program that would work, and expects that everything stays.
    fn refuses(&self, server: Server, code: &str, message: &str) {
        self.refuses_release(&release(&program("works")), server, code, message);
    }

    fn refuses_release(&self, release: &Release, server: Server, code: &str, message: &str) {
        let result = self.program().replace(release, &server, Task::quiet());
        let problem = result.unwrap_err();
        assert_eq!(problem.code.id, code, "{problem}");
        assert!(problem.message.contains(message), "{problem}");
        self.is_as_before();
    }

    fn is_as_before(&self) {
        assert_eq!(self.files(), ["My Patchbay.exe"]);
        assert_eq!(fs::read_to_string(self.exe()).unwrap(), Self::OLD);
    }
}

impl Drop for Place {
    /// The last program may still be about to end, and then its file cannot be deleted.
    fn drop(&mut self) {
        let since = Instant::now();
        while fs::remove_dir_all(self.0.path()).is_err() && since.elapsed().as_secs() < 5 {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Opens a file as a program that is not polite: nobody can rename or delete it.
fn hold(path: &Path) -> File {
    let mut options = OpenOptions::new();
    let options = options
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
    options.open(path).unwrap()
}

#[test]
fn a_running_program_is_replaced_and_the_new_one_deletes_it() {
    let place = Place::new();
    let next = program("works");
    fs::write(place.exe(), program("updates")).unwrap();
    fs::write(place.file("next"), &next).unwrap();
    // Left from attempts that were interrupted.
    fs::write(place.file("My Patchbay.exe.update"), "half").unwrap();
    fs::write(place.file("My Patchbay.exe.before-update"), "older").unwrap();
    run(&place.exe());
    let result = fs::read_to_string(place.file("result")).unwrap();
    assert_eq!(result, "done");
    place.wait_for(&["My Patchbay.exe", "next", "opened", "result"]);
    assert!(fs::read(place.exe()).unwrap() == next);
}

#[test]
fn a_running_program_comes_back_if_the_new_one_does_not_work() {
    let place = Place::new();
    let old = program("updates");
    fs::write(place.exe(), &old).unwrap();
    fs::write(place.file("next"), program("ends")).unwrap();
    // It works the second time as well.
    for _ in 0..2 {
        run(&place.exe());
        let result = fs::read_to_string(place.file("result")).unwrap();
        assert_eq!(result, "Patchbay 1.3.0 ended at once, so the old one stays");
        assert_eq!(place.files(), ["My Patchbay.exe", "next", "result"]);
        assert!(fs::read(place.exe()).unwrap() == old);
        fs::remove_file(place.file("result")).unwrap();
    }
}

/// Until it ends.
fn run(program: &Path) {
    let mut command = Command::new(program);
    command.args(ARGUMENTS).creation_flags(CREATE_NO_WINDOW);
    assert!(command.status().unwrap().success());
}

#[test]
fn a_download_that_is_not_the_release_changes_nothing() {
    let place = Place::new();
    let good = program("works");
    place.refuses(Server::silent(), "PB6101", "nobody answers");
    place.refuses(
        Server::new(&good[..good.len() - 1]),
        "PB6102",
        "ended too early",
    );
    let longer = [&good[..], b"x"].concat();
    place.refuses(Server::new(longer), "PB6102", "larger than the release");
    place.refuses(
        Server::new(program("w0rks")),
        "PB6102",
        "differ from the release",
    );
    let text = b"This is not a program.";
    place.refuses_release(
        &release(text),
        Server::new(text),
        "PB6102",
        "64-bit Windows",
    );
}

#[test]
fn only_programs_for_this_kind_of_windows_are_accepted() {
    let good = program("works");
    assert!(is_program(&good));
    let header = u32::from_le_bytes(good[0x3c..0x40].try_into().unwrap()) as usize;
    let with = |at: usize, value: u8| {
        let mut content = good[..4096].to_vec();
        content[at] = value;
        content
    };
    assert!(is_program(&with(0, b'M')));
    assert!(!is_program(&with(0, b'Z')), "no MZ");
    assert!(!is_program(&with(header, b'N')), "no PE");
    assert!(!is_program(&with(header + 4, 0x4c)), "32 bits");
    let kind = good[header + 23];
    assert!(!is_program(&with(header + 23, kind | 0x20)), "a DLL");
    assert!(!is_program(&with(0x3f, 0xff)), "a header beyond the end");
    assert!(!is_program(&good[..header + 10]) && !is_program(b""));
}

#[test]
fn who_cancels_keeps_the_old_program() {
    let place = Place::new();
    let next = program("stays");
    for text in ["Downloading Patchbay 1.3.0", "Starting Patchbay 1.3.0"] {
        let cancel = AtomicBool::new(false);
        let show = |progress: crate::Progress| {
            cancel.fetch_or(progress.what == text, Ordering::Relaxed);
        };
        let task = Task::new(&show, &cancel);
        let server = Server::new(&next[..]);
        let result = place.program().replace(&release(&next), &server, task);
        assert_eq!(result.unwrap_err().code, &codes::CANCELLED, "{text}");
        place.is_as_before();
    }
}

#[test]
fn a_file_that_cannot_be_moved_stops_the_update() {
    let place = Place::new();
    let works = || Server::new(program("works"));
    let held = hold(&place.exe());
    place.refuses(works(), "PB6101", "cannot rename");
    drop(held);

    // A virus scanner looks into the new program and does not let go of it.
    let new = place.file("My Patchbay.exe.update");
    let scanner = std::sync::Arc::new(std::sync::Mutex::new(None));
    let server = Server {
        meanwhile: {
            let (new, scanner) = (new.clone(), scanner.clone());
            Box::new(move || *scanner.lock().unwrap() = Some(hold(&new)))
        },
        ..works()
    };
    let good = release(&program("works"));
    let result = place.program().replace(&good, &server, Task::quiet());
    assert_eq!(result.unwrap_err().code.id, "PB6101");
    assert_eq!(fs::read_to_string(place.exe()).unwrap(), Place::OLD);
    scanner.lock().unwrap().take();
    place.program().tidy();
    place.is_as_before();
}

#[test]
fn a_new_program_that_does_not_open_its_window_is_taken_back() {
    let place = Place::new();
    let mut slow = place.program();
    slow.start_limit = Duration::from_millis(500);
    let next = program("stays");
    let result = slow.replace(&release(&next), &Server::new(&next[..]), Task::quiet());
    let problem = result.unwrap_err();
    assert!(problem.message.contains("did not open its window"));
    place.is_as_before();

    // It starts like a program, but Windows cannot do anything with it.
    let mut broken = program("works");
    broken[4096..].fill(0);
    let header = u32::from_le_bytes(broken[0x3c..0x40].try_into().unwrap()) as usize;
    broken[header + 24..header + 200].fill(0);
    place.refuses_release(
        &release(&broken),
        Server::new(&broken[..]),
        "PB6101",
        "cannot be started",
    );
}

/// The worst case. Even then the player learns what to do.
#[test]
fn an_old_program_that_cannot_come_back_is_named() {
    let place = Place::new();
    let mut slow = place.program();
    slow.start_limit = Duration::from_millis(500);
    let old = place.file("My Patchbay.exe.before-update");
    let watching = std::thread::spawn({
        let old = old.clone();
        move || {
            while !old.exists() {
                std::thread::sleep(Duration::from_millis(5));
            }
            hold(&old)
        }
    });
    let next = program("stays");
    let result = slow.replace(&release(&next), &Server::new(&next[..]), Task::quiet());
    let problem = result.unwrap_err();
    assert!(problem.message.contains("before-update cannot be renamed"));
    assert!(problem.help[0].contains("rename that file to"));
    assert_eq!(fs::read_to_string(&old).unwrap(), Place::OLD);
    drop(watching.join().unwrap());
}

#[test]
fn a_folder_where_nobody_may_write_is_named_before_the_download() {
    let place = Place::new();
    let folder = place.0.path();
    let rights = |arguments: &[&str]| {
        let mut command = Command::new("icacls");
        command.arg(folder).args(arguments);
        let output = command.creation_flags(CREATE_NO_WINDOW).output().unwrap();
        assert!(output.status.success());
    };
    // Everybody.
    rights(&["/deny", "*S-1-1-0:(WD)"]);
    place.refuses(
        Server {
            meanwhile: Box::new(|| panic!("this download is in vain")),
            ..Server::new("")
        },
        "PB6103",
        "does not let Patchbay change files in",
    );
    rights(&["/remove:d", "*S-1-1-0"]);
}

#[test]
fn two_windows_do_not_disturb_each_other() {
    let place = Place::new();
    let (first, second) = (place.program(), place.program());
    let next = program("works");
    let new = release(&next);
    // Both at the same moment.
    let server = Server {
        meanwhile: Box::new({
            let (exe, new) = (place.exe(), new.clone());
            move || {
                let other = with_arguments(Program::at(exe.clone()));
                let result = other.replace(&new, &Server::silent(), Task::quiet());
                let problem = result.unwrap_err();
                assert!(problem.message.contains("another window"), "{problem}");
            }
        }),
        ..Server::new(&next[..])
    };
    first.replace(&new, &server, Task::quiet()).unwrap();
    place.wait_for(&["My Patchbay.exe", "opened"]);
    fs::remove_file(place.file("opened")).unwrap();

    // One after the other: the new program is there already, and nothing is downloaded.
    second
        .replace(&new, &Server::silent(), Task::quiet())
        .unwrap();
    place.wait_for(&["My Patchbay.exe", "opened"]);
    assert!(fs::read(place.exe()).unwrap() == next);
}

#[test]
fn an_old_program_that_still_runs_is_not_in_the_way() {
    let place = Place::new();
    let old = place.file("My Patchbay.exe.before-update");
    fs::write(&old, program("stays")).unwrap();
    let mut command = Command::new(&old);
    command.args(ARGUMENTS).creation_flags(CREATE_NO_WINDOW);
    let mut other = command.spawn().unwrap();
    let next = program("works");
    let result = place
        .program()
        .replace(&release(&next), &Server::new(&next[..]), Task::quiet());
    result.unwrap();
    assert!(fs::read(place.exe()).unwrap() == next);
    // The new one deletes what it can.
    let still_there = ["My Patchbay.exe", "My Patchbay.exe.before-update"];
    place.wait_for(&still_there);
    other.kill().unwrap();
    other.wait().unwrap();
    place.wait_for(&["My Patchbay.exe", "opened"]);
}

#[test]
fn the_same_program_is_not_offered_again() {
    let place = Place::new();
    let program = place.program();
    let (this, other) = (release(Place::OLD.as_bytes()), release(b"something else"));
    assert!(program.is(&this, Task::quiet()) && !program.is(&other, Task::quiet()));
    // Another window has updated: this one still runs the old one.
    fs::write(place.exe(), "something else").unwrap();
    assert!(!program.is(&this, Task::quiet()) && !program.is(&other, Task::quiet()));
}
