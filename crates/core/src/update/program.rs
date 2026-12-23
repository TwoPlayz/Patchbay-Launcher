//! The file of the running program, and how another one takes its place.
//!
//! Windows lets nobody write to a program that runs, or delete it, but it can be renamed. So the new
//! one is written next to it, both change their names, and the new one is started. The old one waits
//! until the new one says that its window is open. Until then it can put everything back.

use super::Release;
use crate::diagnostic::{Diagnostic, codes};
use crate::files;
use crate::registry::{Fetch, Source};
use crate::task::Task;
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Seek, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant, SystemTime};
use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION};
use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

/// What the new program writes to its output as soon as its window is open. Every later version has
/// to do so as well: one that does not counts as broken, and the old one comes back.
const READY: &str = "patchbay is ready";

/// Put behind the name of the program. Nobody else calls a file like this, so what is left of an
/// interrupted attempt can be deleted.
const NEW: &str = ".update";
const OLD: &str = ".before-update";
/// How many windows can still run old programs.
const OLD_NAMES: usize = 9;

/// Virus scanners look at a new program for a while before they let it start.
const START_LIMIT: Duration = Duration::from_secs(90);
/// How long the old program may need to end.
const END_LIMIT: Duration = Duration::from_secs(20);
const PAUSE: Duration = Duration::from_millis(100);

/// The file this program was started from.
pub struct Program {
    path: PathBuf,
    /// What the file was like at the start, because another window may replace it.
    stamp: Option<(u64, SystemTime)>,
    /// Patchbay is started without any. Only the programs of the tests need some.
    pub(super) arguments: Vec<String>,
    pub(super) start_limit: Duration,
}

/// Tells the old program, if there is one, that this one works. To be called when the window is
/// open.
pub fn say_ready() {
    // Usually nobody listens.
    let mut out = io::stdout();
    let _ = writeln!(out, "{READY}").and_then(|()| out.flush());
}

impl Program {
    /// To be called early, before anything can have happened to the file.
    pub fn running() -> Option<Self> {
        std::env::current_exe().ok().map(Self::at)
    }

    pub(super) fn at(path: PathBuf) -> Self {
        Self {
            stamp: stamp(&path),
            path,
            arguments: Vec::new(),
            start_limit: START_LIMIT,
        }
    }

    /// Whether this program is that release, whatever its version says. Else a release with a wrong
    /// version in it would be offered again and again.
    pub fn is(&self, release: &Release, task: Task) -> bool {
        let hash = || files::sha256_file(&self.path, "Looking at this Patchbay", task);
        self.is_unchanged() && hash().is_ok_and(|hash| hash == release.sha256)
    }

    fn is_unchanged(&self) -> bool {
        self.stamp.is_some() && stamp(&self.path) == self.stamp
    }

    /// Downloads the release, puts it in the place of this program and starts it. When this returns
    /// without an error, the window of the new one is open, and this program has to end. After an
    /// error everything is as before.
    pub fn replace(
        &self,
        release: &Release,
        source: &dyn Source,
        task: Task,
    ) -> Result<(), Diagnostic> {
        let mut new = NewFile::create(self.named(NEW))?;
        if !self.is_unchanged() {
            // Another window has updated already. Its new program only has to be started.
            drop(new);
            return self.start(release, task);
        }
        new.fill(release, source, task)?;
        self.swap(new, release, task)
    }

    fn swap(&self, new: NewFile, release: &Release, task: Task) -> Result<(), Diagnostic> {
        let old = self.name_for_old()?;
        task.check()?;
        patiently(|| fs::rename(&self.path, &old))
            .map_err(|error| self.not_replaced("rename", &self.path, &error))?;
        let result = new
            .move_to(&self.path)
            .map_err(|error| self.not_replaced("write", &self.path, &error))
            .and_then(|()| self.start(release, task));
        result.map_err(|problem| self.put_back(&old, problem))
    }

    /// The old program gets its name again.
    fn put_back(&self, old: &Path, problem: Diagnostic) -> Diagnostic {
        // Renamed first, because a scanner may look at it, and then it could not be overwritten.
        let new = self.named(NEW);
        let _ = patiently(|| fs::rename(&self.path, &new));
        let result = patiently(|| fs::rename(old, &self.path));
        let _ = patiently(|| fs::remove_file(&new));
        match result {
            Ok(()) => problem,
            Err(error) => {
                let (old, name) = (old.display(), self.path.display());
                let message = format!("{}, and {old} cannot be renamed: {error}", problem.message);
                Diagnostic::new(&codes::UPDATE_FAILED, message)
                    .help(format!("close Patchbay and rename that file to {name}"))
            }
        }
    }

    fn start(&self, release: &Release, task: Task) -> Result<(), Diagnostic> {
        let name = format!("Patchbay {}", release.version);
        let failed = |why: &str| {
            failed(format!("{name} {why}, so the old one stays"))
                .help("try again later, or download the new version yourself")
        };
        let mut command = Command::new(&self.path);
        command
            .args(&self.arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            // Patchbay opens its window all the same. This is about the console of a test.
            .creation_flags(CREATE_NO_WINDOW);
        let mut child = patiently(|| command.spawn())
            .map_err(|error| failed(&format!("cannot be started ({error})")))?;
        let output = child.stdout.take().expect("it was asked for");
        let (sender, signs) = channel();
        // The output also ends if the program does.
        std::thread::spawn(move || {
            let mut lines = BufReader::new(output).split(b'\n').map_while(Result::ok);
            let _ = sender.send(lines.any(|line| line == READY.as_bytes()));
        });
        let since = Instant::now();
        let problem = loop {
            match signs.recv_timeout(PAUSE) {
                Ok(true) => return Ok(()),
                Ok(false) | Err(RecvTimeoutError::Disconnected) => {
                    break failed("ended at once");
                }
                Err(RecvTimeoutError::Timeout) if since.elapsed() > self.start_limit => {
                    break failed("did not open its window");
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            if let Err(cancelled) = task.step(&format!("Starting {name}"), 0, None) {
                break cancelled;
            }
        };
        let _ = child.kill();
        let _ = child.wait();
        Err(problem)
    }

    /// Deletes what an update has left behind, and waits a while for an old program that still ends.
    /// Files that another window needs stay for the next time.
    pub fn tidy(&self) {
        let left = [NEW.to_owned()].into_iter().chain(old_names());
        let mut left: Vec<_> = left.map(|end| self.named(&end)).collect();
        let since = Instant::now();
        loop {
            left.retain(|path| !delete(path));
            if left.is_empty() || since.elapsed() > END_LIMIT {
                return;
            }
            std::thread::sleep(PAUSE);
        }
    }

    /// Next to the program, so that moving it never crosses drives. The player may have given it
    /// another name.
    fn named(&self, end: &str) -> PathBuf {
        let mut name = OsString::from(self.path.file_name().unwrap_or_default());
        name.push(end);
        self.path.with_file_name(name)
    }

    /// Another window may still run the program from before the last update.
    fn name_for_old(&self) -> Result<PathBuf, Diagnostic> {
        let mut names = old_names().map(|end| self.named(&end));
        let free = names.find(|path| delete(path));
        free.ok_or_else(|| {
            failed("too many old versions of Patchbay are still open").help("close all of them")
        })
    }

    fn not_replaced(&self, action: &str, path: &Path, error: &io::Error) -> Diagnostic {
        if is_forbidden(error) {
            return folder_is_closed(path, error);
        }
        failed(format!("cannot {action} {}: {error}", path.display()))
    }
}

fn old_names() -> impl Iterator<Item = String> {
    let numbered = (2..=OLD_NAMES).map(|number| format!("{OLD}-{number}"));
    [OLD.to_owned()].into_iter().chain(numbered)
}

fn stamp(path: &Path) -> Option<(u64, SystemTime)> {
    let data = fs::metadata(path).ok()?;
    Some((data.len(), data.modified().ok()?))
}

/// The new program while it is being written. Until it is in its place, nobody else can write to the
/// file, so two windows never update at the same time. It is deleted if it is not needed.
struct NewFile {
    path: PathBuf,
    file: Option<File>,
}

impl NewFile {
    fn create(path: PathBuf) -> Result<Self, Diagnostic> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
            .open(&path);
        match file {
            Ok(file) => Ok(Self {
                path,
                file: Some(file),
            }),
            Err(error) if is_in_use(&error) => {
                Err(failed("another window of Patchbay is updating already")
                    .help("close the other window"))
            }
            Err(error) if is_forbidden(&error) => Err(folder_is_closed(&path, &error)),
            Err(error) => Err(failed(format!("cannot write {}: {error}", path.display()))),
        }
    }

    /// Downloads the release into it. What is not exactly the release is refused.
    fn fill(
        &mut self,
        release: &Release,
        source: &dyn Source,
        task: Task,
    ) -> Result<(), Diagnostic> {
        let file = self.file.as_mut().expect("it is open until it is moved");
        let fetch = Fetch {
            location: &release.address,
            etag: None,
            limit: release.size,
            what: &format!("Downloading Patchbay {}", release.version),
        };
        let mut out = Hashing {
            file,
            hash: Sha256::new(),
            size: 0,
        };
        let result = source.get(&fetch, &mut out, task);
        let (size, sha256) = (out.size, files::hex(&out.hash.finalize()));
        result.map_err(|problem| {
            if problem.code == &codes::CANCELLED {
                problem
            } else if problem.code == &codes::REGISTRY_TOO_LARGE {
                damaged("it is larger than the release")
            } else {
                failed(problem.message).help("check the connection and try again later")
            }
        })?;
        if size != release.size {
            return Err(damaged("it ended too early"));
        }
        if sha256 != release.sha256 {
            return Err(damaged("its contents differ from the release"));
        }
        let fail = |error: io::Error| failed(format!("cannot save the new Patchbay: {error}"));
        file.sync_all().map_err(fail)?;
        let mut start = Vec::new();
        file.rewind().map_err(fail)?;
        file.take(4096).read_to_end(&mut start).map_err(fail)?;
        if !is_program(&start) {
            return Err(damaged("it is not a program for 64-bit Windows"));
        }
        Ok(())
    }

    /// Windows does not start a file somebody can still write to, so it is closed after that.
    fn move_to(mut self, target: &Path) -> io::Result<()> {
        patiently(|| fs::rename(&self.path, target))?;
        self.file = None;
        Ok(())
    }
}

impl Drop for NewFile {
    fn drop(&mut self) {
        // Deleted before it is closed, because then it could be the file of another window.
        if self.file.is_some() {
            let _ = fs::remove_file(&self.path);
        }
    }
}

struct Hashing<'a> {
    file: &'a mut File,
    hash: Sha256,
    size: u64,
}

impl Write for Hashing<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let count = self.file.write(bytes)?;
        self.hash.update(&bytes[..count]);
        self.size += count as u64;
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// Whether the file starts like a program for the processors Patchbay runs on.
pub(super) fn is_program(start: &[u8]) -> bool {
    const X64: u16 = 0x8664;
    const EXECUTABLE: u16 = 0x0002;
    const LIBRARY: u16 = 0x2000;
    let number = |at: usize| -> Option<u16> {
        let bytes = start.get(at..)?.first_chunk()?;
        Some(u16::from_le_bytes(*bytes))
    };
    let check = || {
        let place = start.get(0x3c..)?.first_chunk()?;
        let header = u32::from_le_bytes(*place) as usize;
        let kind = number(header + 22)?;
        let is_right = start.starts_with(b"MZ")
            && start.get(header..header + 4)? == b"PE\0\0"
            && number(header + 4)? == X64
            && kind & (EXECUTABLE | LIBRARY) == EXECUTABLE;
        Some(is_right)
    };
    check().unwrap_or(false)
}

/// Returns whether the file is gone. One that runs, or that another window is writing, stays.
fn delete(path: &Path) -> bool {
    let file = OpenOptions::new()
        .write(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
        .open(path);
    match file {
        Ok(_open) => fs::remove_file(path).is_ok(),
        Err(error) => error.kind() == ErrorKind::NotFound,
    }
}

/// Virus scanners hold a new file for a moment.
fn patiently<T>(mut act: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for _ in 0..20 {
        match act() {
            Err(error) if is_in_use(&error) || is_forbidden(&error) => std::thread::sleep(PAUSE),
            result => return result,
        }
    }
    act()
}

fn is_in_use(error: &io::Error) -> bool {
    error.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32)
}

fn is_forbidden(error: &io::Error) -> bool {
    error.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32)
        || error.kind() == ErrorKind::ReadOnlyFilesystem
}

fn failed(message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(&codes::UPDATE_FAILED, message)
}

fn damaged(why: &str) -> Diagnostic {
    let message = format!("the downloaded Patchbay was thrown away: {why}");
    Diagnostic::new(&codes::UPDATE_DAMAGED, message).help("try again later")
}

fn folder_is_closed(path: &Path, error: &io::Error) -> Diagnostic {
    let folder = path.parent().unwrap_or(path).display();
    let message = format!("Windows does not let Patchbay change files in {folder}: {error}");
    Diagnostic::new(&codes::UPDATE_FOLDER, message)
        .help("download the new version yourself, or move Patchbay.exe into a folder of your own")
}
