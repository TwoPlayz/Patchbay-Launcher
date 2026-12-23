//! Patchbay's own files in one piece, for the program that has them inside of it.
//!
//! All files are compressed together, because the DLLs of .NET have a lot in common. Windows itself
//! can do that (LZMS), and the result is a quarter smaller than a zip file.
//!
//! ```text
//! 32 bytes   SHA-256 of everything that follows, before it was compressed
//!  8 bytes   its size
//!            compressed: 4 bytes with the size of the list, the list of names and sizes as JSON,
//!            and the contents of the files in the same order
//! ```

use super::{Looks, RECORD};
use crate::diagnostic::{Diagnostic, codes};
use crate::files;
use std::fs::File;
use std::io::{self, Write};
use std::path::Path;
use std::time::{Duration, SystemTime};

/// More than all files will ever have. Protects against a damaged size.
const LIMIT: u64 = 1 << 30;

pub struct Archive<'a> {
    /// Tells apart what two programs with the same version number contain.
    pub id: String,
    size: usize,
    packed: &'a [u8],
}

fn damaged() -> Diagnostic {
    Diagnostic::new(
        &codes::COMPONENTS_MISSING,
        "this file of Patchbay is damaged",
    )
    .help("download Patchbay again")
}

/// Returns the archive with all files of the folder.
pub fn pack(folder: &Path) -> Result<Vec<u8>, Diagnostic> {
    let (mut list, mut contents) = (Vec::new(), Vec::new());
    for (name, path) in files::walk(folder)? {
        if name != RECORD {
            let content = files::read(&path)?;
            list.push((name, content.len()));
            contents.extend(content);
        }
    }
    let list = serde_json::to_vec(&list).expect("names and numbers are always valid JSON");
    let mut all = (list.len() as u32).to_le_bytes().to_vec();
    all.extend(list);
    all.extend(contents);

    let mut archive = <sha2::Sha256 as sha2::Digest>::digest(&all).to_vec();
    archive.extend((all.len() as u64).to_le_bytes());
    let packed = windows::compress(&all).map_err(|error| {
        let problem = format!("Windows cannot compress {}: {error}", folder.display());
        Diagnostic::new(&codes::FILE_ACCESS, problem)
    })?;
    archive.extend(packed);
    Ok(archive)
}

impl<'a> Archive<'a> {
    pub fn read(bytes: &'a [u8]) -> Result<Self, Diagnostic> {
        let (id, rest) = bytes.split_first_chunk::<32>().ok_or_else(damaged)?;
        let (size, packed) = rest.split_first_chunk::<8>().ok_or_else(damaged)?;
        let size = Some(u64::from_le_bytes(*size)).filter(|size| *size <= LIMIT);
        Ok(Self {
            id: files::hex(id),
            size: size.ok_or_else(damaged)? as usize,
            packed,
        })
    }

    /// Writes all files into an empty folder, and says how they look there.
    pub fn unpack(&self, folder: &Path) -> Result<Looks, Diagnostic> {
        let all = windows::decompress(self.packed, self.size).map_err(|_| damaged())?;
        if files::sha256(&all) != self.id {
            return Err(damaged());
        }
        let (length, rest) = all.split_first_chunk().ok_or_else(damaged)?;
        let list = rest.split_at_checked(u32::from_le_bytes(*length) as usize);
        let (list, mut contents) = list.ok_or_else(damaged)?;
        let list: Vec<(String, usize)> = serde_json::from_slice(list).map_err(|_| damaged())?;

        let time = this_moment();
        let mut looks = Looks::new();
        for (name, size) in list {
            let (content, others) = contents.split_at_checked(size).ok_or_else(damaged)?;
            contents = others;
            let path = folder.join(&name);
            files::create_folder(path.parent().unwrap_or(folder))?;
            write(&path, content, time)
                .map_err(|error| files::access_error("write", &path, &error))?;
            looks.insert(name, (size as u64, Some(time)));
        }
        Ok(looks)
    }
}

/// Without waiting for the disk, a power failure could leave files of the right size with nothing in
/// them.
fn write(path: &Path, content: &[u8], time: SystemTime) -> io::Result<()> {
    let mut file = File::create_new(path)?;
    file.write_all(content)?;
    file.set_modified(time)?;
    file.sync_all()
}

/// In a form every disk can remember: some only know every second second.
fn this_moment() -> SystemTime {
    let seconds = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    SystemTime::UNIX_EPOCH + Duration::from_secs(seconds / 2 * 2)
}

#[cfg(windows)]
mod windows {
    use std::io;
    use std::ptr::null_mut;
    use windows_sys::Win32::Storage::Compression::{
        COMPRESS_ALGORITHM_LZMS, COMPRESS_INFORMATION_CLASS_BLOCK_SIZE, CloseCompressor,
        CloseDecompressor, Compress, CreateCompressor, CreateDecompressor, Decompress,
        SetCompressorInformation,
    };

    /// The largest one Windows takes. What is further away than this is not recognised again.
    static BLOCK: u32 = 64 << 20;

    pub fn compress(content: &[u8]) -> io::Result<Vec<u8>> {
        let mut compressor = null_mut();
        // SAFETY: the handle is written to a variable that lives long enough.
        check(unsafe {
            CreateCompressor(COMPRESS_ALGORITHM_LZMS, std::ptr::null(), &mut compressor)
        })?;
        // What cannot be compressed gets a little larger.
        let mut packed = vec![0; content.len() + (1 << 20)];
        let mut size = 0;
        // SAFETY: the handle is open, and both buffers have the sizes given here.
        let result = unsafe {
            let result = check(SetCompressorInformation(
                compressor,
                COMPRESS_INFORMATION_CLASS_BLOCK_SIZE,
                (&raw const BLOCK).cast(),
                size_of_val(&BLOCK),
            ))
            .and_then(|()| {
                check(Compress(
                    compressor,
                    content.as_ptr().cast(),
                    content.len(),
                    packed.as_mut_ptr().cast(),
                    packed.len(),
                    &mut size,
                ))
            });
            CloseCompressor(compressor);
            result
        };
        result.map(|()| {
            packed.truncate(size);
            packed
        })
    }

    pub fn decompress(packed: &[u8], size: usize) -> io::Result<Vec<u8>> {
        let mut decompressor = null_mut();
        // SAFETY: the handle is written to a variable that lives long enough.
        check(unsafe {
            CreateDecompressor(COMPRESS_ALGORITHM_LZMS, std::ptr::null(), &mut decompressor)
        })?;
        let mut content = vec![0; size];
        let mut written = 0;
        // SAFETY: the handle is open, and both buffers have the sizes given here.
        let result = unsafe {
            let result = check(Decompress(
                decompressor,
                packed.as_ptr().cast(),
                packed.len(),
                content.as_mut_ptr().cast(),
                size,
                &mut written,
            ));
            CloseDecompressor(decompressor);
            result
        };
        result.map(|()| {
            content.truncate(written);
            content
        })
    }

    fn check(result: i32) -> io::Result<()> {
        if result == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
}

#[cfg(not(windows))]
mod windows {
    use std::io;

    pub fn compress(_content: &[u8]) -> io::Result<Vec<u8>> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn decompress(_packed: &[u8], _size: usize) -> io::Result<Vec<u8>> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::{Record, bring, list, pack, unpack};
    use crate::files;
    use crate::home::Home;
    use crate::launch::Components;
    use std::fs::{self, File};
    use std::path::{Path, PathBuf};

    const VERSION: &str = "0.1.0";

    struct World {
        folder: tempfile::TempDir,
        home: Home,
        /// Patchbay's own files.
        installed: PathBuf,
        bindings: PathBuf,
    }

    impl World {
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let home = Home::new(folder.path().join("home")).unwrap();
            let bindings = home.bindings("a build");
            files::write_atomic(&bindings, b"bindings").unwrap();
            Self {
                installed: home.components(VERSION),
                folder,
                home,
                bindings,
            }
        }

        /// Everything the game needs, with this content.
        fn package(&self, name: &str, content: &[u8]) -> PathBuf {
            let package = self.folder.path().join(name);
            let own = Components::new(package.join("components"));
            let code = [own.loader(), own.proxy(), own.runtime(), own.api()];
            let library = own.dotnet().join("System.Private.CoreLib.dll");
            let others = [own.game_api(), own.dotnet().join("coreclr.dll"), library];
            for file in code.iter().chain(&others) {
                files::write_atomic(file, content).unwrap();
            }
            files::write_atomic(&package.join("components/sdk/empty.props"), b"").unwrap();
            package
        }

        fn unpack(&self, archive: &[u8]) {
            unpack(archive, &self.home, VERSION, false).unwrap();
        }

        /// In the folder of all versions.
        fn count(&self) -> usize {
            fs::read_dir(self.installed.parent().unwrap())
                .unwrap()
                .count()
        }
    }

    /// Without changing what a look sees.
    fn change_secretly(file: &Path, content: &[u8]) {
        let time = file.metadata().unwrap().modified().unwrap();
        fs::write(file, content).unwrap();
        let file = File::options().write(true).open(file).unwrap();
        file.set_modified(time).unwrap();
    }

    #[test]
    fn files_are_unpacked_once_and_again_if_one_is_damaged() {
        let world = World::new();
        let package = world.package("package", b"one");
        let archive = pack(&package.join("components")).unwrap();
        world.unpack(&archive);
        let names = |folder: &Path| Vec::from_iter(list(folder).unwrap().into_keys());
        assert_eq!(names(&world.installed), names(&package.join("components")));
        assert!(world.installed.join("sdk/empty.props").is_file());
        let library = world.installed.join("dotnet/coreclr.dll");
        assert_eq!(fs::read(&library).unwrap(), b"one");
        assert!(!world.bindings.exists(), "there were other files before");

        files::write_atomic(&world.bindings, b"bindings").unwrap();
        change_secretly(&library, b"two");
        world.unpack(&archive);
        assert_eq!(fs::read(&library).unwrap(), b"two", "nothing was unpacked");

        // One that no other check looks for, and one that is only half there.
        let other = world.installed.join("sdk/empty.props");
        fs::remove_file(&other).unwrap();
        world.unpack(&archive);
        assert!(other.is_file());
        assert_eq!(fs::read(&library).unwrap(), b"one");
        fs::write(&library, b"o").unwrap();
        world.unpack(&archive);
        assert_eq!(fs::read(&library).unwrap(), b"one");
        assert!(world.bindings.exists(), "it is still the same Patchbay");
        assert_eq!(world.count(), 1, "nothing is left over");
    }

    #[test]
    fn other_files_with_the_same_version_wait_until_the_game_has_ended() {
        let world = World::new();
        let old = pack(&world.package("old", b"old").join("components")).unwrap();
        let new = pack(&world.package("new", b"new").join("components")).unwrap();
        unpack(&old, &world.home, VERSION, true).unwrap();
        files::write_atomic(&world.bindings, b"bindings").unwrap();
        let api = world.installed.join("Patchbay.dll");

        unpack(&new, &world.home, VERSION, true).unwrap();
        assert_eq!(fs::read(&api).unwrap(), b"old", "the game is using it");
        assert!(world.bindings.exists());
        world.unpack(&new);
        assert_eq!(fs::read(&api).unwrap(), b"new");
        assert!(
            !world.bindings.exists(),
            "this Patchbay may make them differently"
        );
    }

    /// Who makes mods has both. If they did not see that they are the same, each would throw away
    /// what the other one brought, and the bindings with it.
    #[test]
    fn the_launcher_and_the_command_line_share_the_files() {
        let world = World::new();
        let package = world.package("package", b"one");
        let archive = pack(&package.join("components")).unwrap();
        // Unpacking a zip file changes the times.
        for file in ["components/Patchbay.dll", "components/dotnet/coreclr.dll"] {
            fs::write(package.join(file), b"one").unwrap();
        }
        let tools = package.join("tools");
        let from_package = || bring(&tools, &world.home, VERSION, false).unwrap();
        let from_archive = || world.unpack(&archive);
        let ways: [[&dyn Fn(); 2]; 2] = [
            [&from_package, &from_archive],
            [&from_archive, &from_package],
        ];
        for [first, second] in ways {
            first();
            files::write_atomic(&world.bindings, b"bindings").unwrap();
            let library = world.installed.join("dotnet/coreclr.dll");
            change_secretly(&library, b"two");
            second();
            first();
            assert_eq!(fs::read(&library).unwrap(), b"two", "nothing was replaced");
            assert!(world.bindings.exists());
            fs::remove_dir_all(&world.installed).unwrap();
        }
    }

    /// A virus scanner took it out of the package.
    #[test]
    fn a_file_the_package_has_lost_is_missed() {
        let world = World::new();
        let package = world.package("package", b"one");
        let archive = pack(&package.join("components")).unwrap();
        fs::remove_file(package.join("components/sdk/empty.props")).unwrap();
        let from_package = || bring(&package, &world.home, VERSION, false);
        for _ in 0..2 {
            let problem = from_package().unwrap_err();
            assert_eq!(problem.code.id, "PB6010");
            assert_eq!(problem.notes, ["sdk/empty.props is missing"]);
        }
        world.unpack(&archive);
        from_package().unwrap();
    }

    #[test]
    fn a_damaged_program_changes_nothing() {
        let world = World::new();
        let old = pack(&world.package("old", b"old").join("components")).unwrap();
        let new = pack(&world.package("new", b"new").join("components")).unwrap();
        world.unpack(&old);
        let mut changed = new.clone();
        *changed.last_mut().unwrap() ^= 1;
        let mut huge = new.clone();
        huge[32..40].fill(0xff);
        let mut of_other = new.clone();
        of_other[0] ^= 1;
        let cut = &new[..new.len() - 1];
        for archive in [&[], &new[..39], cut, &changed, &huge, &of_other] {
            let problem = unpack(archive, &world.home, VERSION, false).unwrap_err();
            assert_eq!(problem.code.id, "PB6010");
            assert_eq!(problem.help, ["download Patchbay again"]);
        }
        let api = world.installed.join("Patchbay.dll");
        assert_eq!(fs::read(api).unwrap(), b"old");
        assert_eq!(world.count(), 1, "nothing is left over");
    }

    /// The program was ended, or the power went out.
    #[test]
    fn an_interrupted_start_is_no_problem_for_the_next_one() {
        let world = World::new();
        let archive = pack(&world.package("package", b"one").join("components")).unwrap();
        let half = world.installed.with_file_name(".work-0123456789abcdef");
        files::write_atomic(&half.join("Patchbay.dll"), b"o").unwrap();
        world.unpack(&archive);
        assert_eq!(
            fs::read(world.installed.join("Patchbay.dll")).unwrap(),
            b"one"
        );
        // Everything is there, but not what says what it is.
        fs::remove_file(world.installed.join("contents.json")).unwrap();
        world.unpack(&archive);
        assert!(Record::read(&world.installed).is_some());
    }
}
