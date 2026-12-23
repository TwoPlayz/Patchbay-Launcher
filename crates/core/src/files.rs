//! File helpers: everything Patchbay writes appears completely or not at all.

use crate::diagnostic::{Diagnostic, codes};
use crate::task::Task;
use sha2::{Digest, Sha256};
use std::fs::{self, File, Metadata};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

const CHUNK: usize = 256 * 1024;

/// "cannot read C:\...: Access is denied. (PB6001)"
pub fn access_error(action: &str, path: &Path, error: &io::Error) -> Diagnostic {
    Diagnostic::new(
        &codes::FILE_ACCESS,
        format!("cannot {action} {}: {error}", path.display()),
    )
}

pub fn read(path: &Path) -> Result<Vec<u8>, Diagnostic> {
    fs::read(path).map_err(|error| access_error("read", path, &error))
}

/// Reads a file of our own, or `None` if there is none yet. Virus scanners like to hold a file for
/// a moment after it was written, so a refusal is not believed at once.
pub fn read_if_there(path: &Path) -> Result<Option<Vec<u8>>, Diagnostic> {
    let mut tries = 0;
    loop {
        match fs::read(path) {
            Ok(content) => return Ok(Some(content)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) if tries == 10 => return Err(access_error("read", path, &error)),
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(20)),
        }
        tries += 1;
    }
}

pub fn create_folder(path: &Path) -> Result<(), Diagnostic> {
    fs::create_dir_all(path).map_err(|error| access_error("create", path, &error))
}

/// Writes a new file next to the target and moves it into place, so a crash or a full disk never
/// leaves half a file behind, and a reader sees either the old or the new content.
pub fn write_atomic(path: &Path, content: &[u8]) -> Result<(), Diagnostic> {
    let folder = path.parent().unwrap_or(Path::new("."));
    create_folder(folder)?;
    let partial = folder.join(format!(".{}.partial", random_name()?));
    let result = File::create(&partial)
        .and_then(|mut file| file.write_all(content).and_then(|()| file.sync_all()))
        .and_then(|()| fs::rename(&partial, path));
    result.map_err(|error| {
        let _ = fs::remove_file(&partial);
        access_error("write", path, &error)
    })
}

/// How the name of a [`WorkFolder`] begins.
const WORK: &str = ".work-";
/// Nobody works on one folder for so long.
const INTERRUPTED: Duration = Duration::from_secs(24 * 60 * 60);

/// A folder for work in progress. It is removed when dropped, unless it was moved into place.
pub struct WorkFolder {
    path: PathBuf,
    kept: bool,
}

impl WorkFolder {
    /// Created inside `parent`, so that moving it to its final place never crosses drives.
    pub fn new(parent: &Path) -> Result<Self, Diagnostic> {
        forget_interrupted(parent, INTERRUPTED);
        let path = parent.join(format!("{WORK}{}", random_name()?));
        create_folder(&path)?;
        Ok(Self { path, kept: false })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Moves the finished folder to `target`. If somebody else was faster, their result stays.
    pub fn move_to(mut self, target: &Path) -> Result<(), Diagnostic> {
        match fs::rename(&self.path, target) {
            Ok(()) => {
                self.kept = true;
                Ok(())
            }
            Err(_) if target.is_dir() => Ok(()),
            Err(error) => Err(access_error("write", target, &error)),
        }
    }
}

impl Drop for WorkFolder {
    fn drop(&mut self) {
        if !self.kept {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

/// Deletes the work folders of programs that were ended before they could do it themselves.
fn forget_interrupted(parent: &Path, age: Duration) {
    for entry in fs::read_dir(parent).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let number = name.to_str().and_then(|name| name.strip_prefix(WORK));
        let is_ours = number.is_some_and(|number| from_hex::<8>(number).is_some());
        let changed = entry.metadata().ok().filter(Metadata::is_dir);
        let changed = changed.and_then(|about| about.modified().ok());
        let is_old = changed.is_some_and(|time| time.elapsed().is_ok_and(|since| since >= age));
        if is_ours && is_old {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

fn random_name() -> Result<String, Diagnostic> {
    let mut bytes = [0; 8];
    getrandom::fill(&mut bytes).map_err(|error| {
        Diagnostic::new(
            &codes::FILE_ACCESS,
            format!("Windows gives no random numbers: {error}"),
        )
    })?;
    Ok(hex(&bytes))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn from_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let text = text.as_bytes();
    if text.len() != N * 2 {
        return None;
    }
    let digit = |byte: u8| (byte as char).to_digit(16).map(|value| value as u8);
    let mut bytes = [0; N];
    for (byte, pair) in bytes.iter_mut().zip(text.chunks(2)) {
        *byte = digit(pair[0])? << 4 | digit(pair[1])?;
    }
    Some(bytes)
}

/// Whether the text is a SHA-256 in the only form we write: 64 lower-case hexadecimal digits.
pub fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn sha256(content: &[u8]) -> String {
    hex(&Sha256::digest(content))
}

pub fn sha256_file(path: &Path, what: &str, task: Task) -> Result<String, Diagnostic> {
    let fail = |error: io::Error| access_error("read", path, &error);
    let mut file = File::open(path).map_err(fail)?;
    let total = file.metadata().map_err(fail)?.len();
    let mut hash = Sha256::new();
    copy(
        &mut file,
        &mut hash,
        |done| task.step(what, done, Some(total)),
        fail,
    )?;
    Ok(hex(&hash.finalize()))
}

/// Copies everything, calling `step` with the bytes copied so far. Returns the total.
pub(crate) fn copy(
    from: &mut dyn Read,
    to: &mut dyn Write,
    mut step: impl FnMut(u64) -> Result<(), Diagnostic>,
    fail: impl Fn(io::Error) -> Diagnostic,
) -> Result<u64, Diagnostic> {
    let mut buffer = vec![0; CHUNK];
    let mut done = 0;
    loop {
        step(done)?;
        let count = match from.read(&mut buffer) {
            Ok(0) => return Ok(done),
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(fail(error)),
        };
        to.write_all(&buffer[..count]).map_err(&fail)?;
        done += count as u64;
    }
}

/// All files below a folder as (path with `/`, full path), sorted. Links are reported, not
/// followed: they could lead outside or in a circle.
pub(crate) fn walk(folder: &Path) -> Result<Vec<(String, PathBuf)>, Diagnostic> {
    fn visit(
        folder: &Path,
        prefix: &str,
        found: &mut Vec<(String, PathBuf)>,
    ) -> Result<(), Diagnostic> {
        let fail = |error: io::Error| access_error("list", folder, &error);
        for entry in fs::read_dir(folder).map_err(fail)? {
            let entry = entry.map_err(fail)?;
            let name = entry.file_name().into_string().map_err(|name| {
                Diagnostic::new(
                    &codes::PACKAGE_PATH,
                    format!("the file name {name:?} is not valid Unicode"),
                )
            })?;
            let path = format!("{prefix}{name}");
            let kind = entry.file_type().map_err(fail)?;
            if kind.is_symlink() {
                return Err(
                    Diagnostic::new(&codes::PACKAGE_LINK, format!("`{path}` is a link"))
                        .help("replace the link with the file itself"),
                );
            } else if kind.is_dir() {
                visit(&entry.path(), &format!("{path}/"), found)?;
            } else {
                found.push((path, entry.path()));
            }
        }
        Ok(())
    }
    let mut found = Vec::new();
    visit(folder, "", &mut found)?;
    found.sort();
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hexadecimal_round_trip() {
        assert_eq!(hex(&[0, 0xab, 0x0f]), "00ab0f");
        assert_eq!(from_hex::<3>("00aB0f"), Some([0, 0xab, 0x0f]));
        assert_eq!(from_hex::<3>("00ab0"), None);
        assert_eq!(from_hex::<3>("00ab0g"), None);
        assert_eq!(
            sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(!is_sha256(&"A".repeat(64)));
    }

    #[test]
    fn atomic_writes_replace_and_leave_nothing_behind() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("sub").join("file.txt");
        write_atomic(&path, b"one").unwrap();
        write_atomic(&path, b"two").unwrap();
        assert_eq!(read_if_there(&path).unwrap().unwrap(), b"two");
        assert_eq!(read_if_there(&path.with_extension("other")).unwrap(), None);
        assert!(read_if_there(folder.path()).is_err());
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn unfinished_work_disappears() {
        let folder = tempfile::tempdir().unwrap();
        let work = WorkFolder::new(folder.path()).unwrap();
        fs::write(work.path().join("a"), b"x").unwrap();
        drop(work);
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);

        let work = WorkFolder::new(folder.path()).unwrap();
        fs::write(work.path().join("a"), b"x").unwrap();
        work.move_to(&folder.path().join("done")).unwrap();
        assert_eq!(
            fs::read(folder.path().join("done").join("a")).unwrap(),
            b"x"
        );
    }

    #[test]
    fn interrupted_work_disappears_later() {
        let folder = tempfile::tempdir().unwrap();
        let interrupted = folder.path().join(".work-c95a396fd86c4f23");
        let others = [".work-of-somebody", "c95a396fd86c4f23", "0.1.1"];
        let others = others.map(|name| folder.path().join(name));
        for path in others.iter().chain([&interrupted]) {
            write_atomic(&path.join("a"), b"x").unwrap();
        }
        drop(WorkFolder::new(folder.path()).unwrap());
        assert!(interrupted.exists(), "somebody may still work there");
        forget_interrupted(folder.path(), Duration::ZERO);
        assert!(!interrupted.exists());
        assert_eq!(others.map(|path| path.join("a").exists()), [true; 3]);
        forget_interrupted(&folder.path().join("nothing"), Duration::ZERO);
    }
}
