use super::*;
use crate::testing::{managed_dll, manifest, mod_folder, pack, package, png};
use std::fs;
use tempfile::TempDir;

const ID: &str = "ann.skins";

fn codes(result: Result<Package, Vec<Diagnostic>>) -> Vec<&'static str> {
    match result {
        Ok(_) => Vec::new(),
        Err(problems) => problems.iter().map(|problem| problem.code.id).collect(),
    }
}

/// Builds an archive with our writer but without any of the checks.
fn raw_package(folder: &TempDir, files: &[(&str, &[u8])]) -> PathBuf {
    let toml = manifest(ID, "1.0.0", "");
    let (dll, icon) = (managed_dll("x"), png(256, 256));
    let ordinary: [(&str, &[u8]); 4] = [
        ("patchbay.toml", toml.as_bytes()),
        ("icon.png", &icon),
        ("README.md", b"hello"),
        ("skins.dll", &dll),
    ];
    let mut zip = zip::Writer::new(Vec::new());
    let mut hashes = BTreeMap::new();
    for (name, content) in ordinary.iter().chain(files) {
        zip.add(name, content).unwrap();
        hashes.insert((*name).to_owned(), files::sha256(content));
    }
    let contents = Contents {
        format: FORMAT,
        manifest: Manifest::parse(&toml).unwrap(),
        files: hashes,
    };
    zip.add(MANIFEST_JSON, contents.to_json().as_bytes())
        .unwrap();
    let path = folder.path().join("raw.patchbay");
    fs::write(&path, zip.finish().unwrap()).unwrap();
    path
}

#[test]
fn harm_is_told_from_mistakes() {
    // Just enough of a program for Windows to call it one, and the same as a DLL.
    let program = |kind: u16| {
        let mut content = vec![0; 0x58];
        content[..2].copy_from_slice(b"MZ");
        content[0x3c] = 0x40;
        content[0x40..0x44].copy_from_slice(b"PE\0\0");
        content[0x56..].copy_from_slice(&kind.to_le_bytes());
        content
    };
    let (exe, dll) = (program(0x22), program(0x2022));
    let folder = tempfile::tempdir().unwrap();
    let signs = |files: &[(&str, &[u8])]| signs_of_harm(&raw_package(&folder, files));

    assert_eq!(
        signs(&[("song.ogg", &exe)]),
        ["hides a program as `song.ogg`"]
    );
    for path in [r"../x", r"a/../../x", r"..\..\x"] {
        assert_eq!(signs(&[(path, b"x")]).len(), 1, "{path}");
    }
    // Not allowed either, but everybody can see what it is.
    let mistakes: &[(&str, &[u8])] = &[
        ("setup.exe", &exe),
        ("tool.dll", &exe),
        ("native.png", &dll),
        (r"a/../b.txt", b"x"),
        ("song.ogg", b"MZ is how it starts"),
    ];
    assert!(signs(mistakes).is_empty(), "{:?}", signs(mistakes));
}

fn open(path: &Path) -> Result<Package, Vec<Diagnostic>> {
    Package::open(path, Task::quiet())
}

#[test]
fn pack_open_unpack_verify() {
    let folder = tempfile::tempdir().unwrap();
    let source = folder.path().join("mod");
    mod_folder(&source, ID, "1.0.0", "");
    fs::create_dir_all(source.join("content/deep")).unwrap();
    fs::write(source.join("content/deep/ünï.txt"), "a".repeat(100_000)).unwrap();
    fs::create_dir_all(source.join(".git")).unwrap();
    fs::write(source.join(".git/config"), "private").unwrap();

    let file = folder.path().join("out.patchbay");
    let package = pack(&source, &file).unwrap();
    assert_eq!(package.manifest.manifest.id.as_str(), ID);
    let names: Vec<_> = package.files.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        [
            "README.md",
            "content/deep/ünï.txt",
            "icon.png",
            "patchbay.toml",
            "skins.dll"
        ]
    );
    assert!(package.size < 20_000, "text is compressed");
    assert_eq!(package.sha256, files::sha256(&fs::read(&file).unwrap()));
    assert_eq!(package.read("README.md").unwrap(), b"# ann.skins");

    let cache = folder.path().join("cache");
    let unpacked = package.unpack(&cache, Task::quiet()).unwrap();
    assert_eq!(unpacked.folder, cache.join(&package.sha256));
    assert_eq!(
        fs::read(unpacked.folder.join("content/deep/ünï.txt"))
            .unwrap()
            .len(),
        100_000
    );
    unpacked.verify(Task::quiet()).unwrap();
    assert_eq!(
        fs::read_dir(&cache).unwrap().count(),
        1,
        "no work folder is left"
    );
    // A second time returns the same folder.
    assert_eq!(
        package.unpack(&cache, Task::quiet()).unwrap().folder,
        unpacked.folder
    );

    let damage = |change: &dyn Fn(&Path), text: &str| {
        Unpacked::remove(&cache, &package.sha256).unwrap();
        let unpacked = package.unpack(&cache, Task::quiet()).unwrap();
        change(&unpacked.folder);
        let problem = unpacked.verify(Task::quiet()).unwrap_err();
        assert_eq!(problem.code.id, "PB5009");
        assert!(problem.message.contains(text), "{problem}");
    };
    damage(
        &|f| fs::write(f.join("skins.dll"), "other").unwrap(),
        "`skins.dll` has other",
    );
    damage(
        &|f| fs::remove_file(f.join("icon.png")).unwrap(),
        "`icon.png` is missing",
    );
    damage(
        &|f| fs::write(f.join("extra.dll"), "").unwrap(),
        "`extra.dll` does not belong",
    );
}

#[test]
fn packing_is_deterministic() {
    let folder = tempfile::tempdir().unwrap();
    let source = folder.path().join("mod");
    mod_folder(&source, ID, "1.0.0", "");
    let first = pack(&source, &folder.path().join("a.patchbay"))
        .unwrap()
        .sha256;
    std::thread::sleep(std::time::Duration::from_millis(20));
    mod_folder(&source, ID, "1.0.0", "");
    assert_eq!(
        pack(&source, &folder.path().join("b.patchbay"))
            .unwrap()
            .sha256,
        first
    );
}

#[test]
fn other_zip_programs_can_read_it() {
    let folder = tempfile::tempdir().unwrap();
    let file = package(folder.path(), ID, "1.0.0", "");
    let zip = folder.path().join("copy.zip");
    fs::copy(&file, &zip).unwrap();
    // bsdtar ships with Windows and reads zip files.
    let tar = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/tar.exe");
    let output = std::process::Command::new(tar)
        .arg("-tf")
        .arg(&zip)
        .output()
        .unwrap();
    let list = String::from_utf8_lossy(&output.stdout).replace('\r', "");
    assert!(output.status.success());
    assert_eq!(
        list,
        "patchbay.toml\nREADME.md\nicon.png\nskins.dll\nmanifest.json\n"
    );
}

#[test]
fn problems_in_the_mod_folder_point_at_the_manifest() {
    let folder = tempfile::tempdir().unwrap();
    let source = folder.path().join("mod");
    let output = folder.path().join("out.patchbay");
    let check = |change: &dyn Fn(), code: &str, line: Option<usize>| {
        let _ = fs::remove_dir_all(&source);
        mod_folder(&source, ID, "1.0.0", "");
        change();
        let problems = pack(&source, &output).err().expect("must be refused");
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert_eq!(problems[0].code.id, code, "{problems:?}");
        assert_eq!(
            problems[0]
                .labels
                .first()
                .map(|label| label.span.start.line),
            line
        );
        assert!(!output.exists());
    };
    let write = |name: &str, content: &[u8]| {
        let path = source.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    };
    check(
        &|| fs::remove_file(source.join("skins.dll")).unwrap(),
        "PB1106",
        Some(11),
    );
    check(
        &|| fs::remove_file(source.join("icon.png")).unwrap(),
        "PB1106",
        Some(7),
    );
    check(&|| write("icon.png", &png(255, 256)), "PB1109", Some(7));
    check(&|| write("icon.png", b"GIF89a"), "PB1109", Some(7));
    check(
        &|| write("icon.png", &[png(256, 256), vec![0; 600_000]].concat()),
        "PB1109",
        Some(7),
    );
    check(&|| write("README.md", b"\xff\xfe"), "PB1110", Some(8));
    check(&|| write("lib/other.dll", &managed_dll("")), "PB1107", None);
    check(&|| write("skins.dll", b"MZ native"), "PB1108", None);
    check(&|| write("tool.exe", b"MZ"), "PB1105", None);
    check(&|| write("run.PS1", b"echo"), "PB1105", None);
    check(&|| write("picture.dat", b"MZ\x90"), "PB1105", None);
    check(&|| write("aux.txt", b""), "PB1102", None);
}

#[test]
fn hostile_names_are_refused_without_touching_the_disk() {
    let folder = tempfile::tempdir().unwrap();
    let cases = [
        ("../evil.txt", "PB1102"),
        ("content/../../evil.txt", "PB1102"),
        ("..\\evil.txt", "PB1102"),
        ("/evil.txt", "PB1102"),
        ("C:/evil.txt", "PB1102"),
        ("C:evil.txt", "PB1102"),
        ("//server/share/evil.txt", "PB1102"),
        ("a.txt:stream", "PB1102"),
        ("a//b.txt", "PB1102"),
        ("a/./b.txt", "PB1102"),
        ("a/", "PB1102"),
        ("", "PB1102"),
        ("evil.txt.", "PB1102"),
        ("evil.txt ", "PB1102"),
        ("a\0b", "PB1102"),
        ("con", "PB1102"),
        ("x/NUL.txt", "PB1102"),
        ("com1.log", "PB1102"),
        ("com¹", "PB1102"),
        ("ICON.PNG", "PB1103"),
        ("icon.png/x", "PB1103"),
        ("Skins.DLL", "PB1103"),
    ];
    for (name, code) in cases {
        let path = raw_package(&folder, &[(name, b"x")]);
        let found = codes(open(&path));
        assert!(found.contains(&code), "{name:?} gave {found:?}");
    }
    let long = "x".repeat(141);
    assert_eq!(
        codes(open(&raw_package(&folder, &[(&long, b"x")]))),
        ["PB1102"]
    );
    // An exact duplicate, which many libraries hide by keeping only the last one.
    assert_eq!(
        codes(open(&raw_package(&folder, &[("a", b"1"), ("a", b"2")]))),
        ["PB1103"]
    );
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
}

#[test]
fn a_package_must_match_its_own_list() {
    let folder = tempfile::tempdir().unwrap();
    let path = raw_package(&folder, &[]);
    assert_eq!(codes(open(&path)), Vec::<&str>::new());

    // Same structure, but the list names other contents than the archive has.
    let toml = manifest(ID, "1.0.0", "");
    for (version, listed) in [("1.0.0", "wrong"), ("1.0.1", "x")] {
        let mut zip = zip::Writer::new(Vec::new());
        let mut hashes = BTreeMap::new();
        let files: [(&str, &[u8], &[u8]); 4] = [
            ("patchbay.toml", toml.as_bytes(), toml.as_bytes()),
            ("icon.png", &png(256, 256), &png(256, 256)),
            ("README.md", b"x", listed.as_bytes()),
            ("skins.dll", &managed_dll("x"), &managed_dll("x")),
        ];
        for (name, content, listed) in files {
            zip.add(name, content).unwrap();
            hashes.insert(name.to_owned(), files::sha256(listed));
        }
        let manifest = Manifest::parse(&manifest(ID, version, "")).unwrap();
        let contents = Contents {
            format: FORMAT,
            manifest,
            files: hashes,
        };
        zip.add(MANIFEST_JSON, contents.to_json().as_bytes())
            .unwrap();
        fs::write(&path, zip.finish().unwrap()).unwrap();
        assert_eq!(codes(open(&path)), ["PB1111"], "{version} {listed}");
    }
}

/// Offset of the first central directory entry.
fn list_start(bytes: &[u8]) -> usize {
    let end = bytes.len() - 22;
    u32::from_le_bytes(bytes[end + 16..end + 20].try_into().unwrap()) as usize
}

#[test]
fn ambiguous_and_damaged_archives_are_refused() {
    let folder = tempfile::tempdir().unwrap();
    let path = raw_package(&folder, &[]);
    let good = fs::read(&path).unwrap();
    let list = list_start(&good);
    let check = |what: &str, code: &str, change: &dyn Fn(&mut Vec<u8>)| {
        let mut bytes = good.clone();
        change(&mut bytes);
        fs::write(&path, bytes).unwrap();
        assert_eq!(codes(open(&path)), [code], "{what}");
    };
    check("cut off", "PB1101", &|b| b.truncate(b.len() - 1));
    check("empty", "PB1101", &|b| b.clear());
    check("data behind the end", "PB1101", &|b| b.extend([0; 22]));
    check("data in front", "PB1101", &|b| {
        b.splice(0..0, *b"MZ").for_each(drop)
    });
    check("damaged contents", "PB1101", &|b| b[60] ^= 1);
    check("only the inner size differs", "PB1101", &|b| b[22] ^= 1);
    check("only the inner name differs", "PB1101", &|b| b[30] ^= 1);
    check("encrypted", "PB1101", &|b| b[list + 8] |= 1);
    check("unknown compression", "PB1101", &|b| b[list + 10] = 14);
    check("wrong count", "PB1101", &|b| {
        let end = b.len() - 22;
        b[end + 8] -= 1;
        b[end + 10] -= 1;
    });
    check("symbolic link", "PB1112", &|b| {
        b[list + 5] = 3;
        b[list + 38..list + 42].copy_from_slice(&(0o120_777u32 << 16).to_le_bytes());
    });
    check("folder attribute", "PB1112", &|b| b[list + 38] = 0x10);
}

/// Archives of zeros shrink a thousandfold. The promised size is in the headers, so there are two
/// cases: an honest bomb, and one that lies.
#[test]
fn zip_bombs_are_stopped() {
    let folder = tempfile::tempdir().unwrap();
    let zeros = vec![0; 64 << 20];
    let files: Vec<(String, &[u8])> = (0..9)
        .map(|index| (format!("zeros{index}"), &zeros[..]))
        .collect();
    let files: Vec<(&str, &[u8])> = files.iter().map(|(name, c)| (name.as_str(), *c)).collect();
    let path = raw_package(&folder, &files);
    assert!(path.metadata().unwrap().len() < 1 << 20);
    assert_eq!(codes(open(&path)), ["PB1104"]);

    // One file that claims to have 10 bytes in both headers but unpacks to 64 MiB.
    let path = raw_package(&folder, &files[..1]);
    let mut bytes = fs::read(&path).unwrap();
    let needle = (64u32 << 20).to_le_bytes();
    let places: Vec<usize> = (0..bytes.len() - 4)
        .filter(|&at| bytes[at..at + 4] == needle)
        .collect();
    assert_eq!(places.len(), 2);
    for at in places {
        bytes[at..at + 4].copy_from_slice(&10u32.to_le_bytes());
    }
    fs::write(&path, bytes).unwrap();
    assert_eq!(codes(open(&path)), ["PB1101"]);
}

#[test]
fn too_many_files_are_refused() {
    let folder = tempfile::tempdir().unwrap();
    let names: Vec<String> = (0..=MAX_FILES).map(|index| format!("f{index}")).collect();
    let files: Vec<(&str, &[u8])> = names.iter().map(|name| (name.as_str(), &b""[..])).collect();
    assert_eq!(codes(open(&raw_package(&folder, &files))), ["PB1101"]);
}

#[test]
fn cancelling_leaves_nothing_behind() {
    let folder = tempfile::tempdir().unwrap();
    let file = package(folder.path(), ID, "1.0.0", "");
    let opened = open(&file).unwrap();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let progress = |progress: crate::task::Progress| {
        if progress.done == 2 {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    };
    let cache = folder.path().join("cache");
    let problem = opened
        .unpack(&cache, Task::new(&progress, &cancel))
        .unwrap_err();
    assert_eq!(problem.code.id, "PB6002");
    assert_eq!(fs::read_dir(&cache).unwrap().count(), 0);
}

#[test]
fn links_in_a_folder_are_refused() {
    let folder = tempfile::tempdir().unwrap();
    let source = folder.path().join("mod");
    mod_folder(&source, ID, "1.0.0", "");
    let outside = folder.path().join("outside");
    fs::create_dir(&outside).unwrap();
    // A junction needs no special rights, unlike a symbolic link.
    let made = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(source.join("link"))
        .arg(&outside)
        .output()
        .unwrap();
    assert!(made.status.success());
    let found = codes(pack(&source, &folder.path().join("out.patchbay")));
    assert_eq!(found, ["PB1112"]);
}
