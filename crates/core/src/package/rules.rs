//! What may be in a package. The same rules apply when packing and when opening.

use super::{MANIFEST_JSON, MAX_FILES, MAX_UNPACKED};
use crate::diagnostic::{Diagnostic, codes};
use crate::manifest::{self, ManifestFile};
use std::collections::HashMap;

/// Leaves room for the cache folder in front of it, as Windows programs often fail at 260.
const MAX_PATH: usize = 140;
const MAX_ICON: usize = 512 * 1024;
const MAX_README: usize = 1024 * 1024;
const ICON_SIDE: u32 = 256;

/// Files that run something when double-clicked. The game has no use for any of them.
const FORBIDDEN: &[&str] = &[
    "appinstaller",
    "application",
    "appref-ms",
    "appx",
    "appxbundle",
    "bat",
    "cab",
    "chm",
    "cmd",
    "com",
    "cpl",
    "diagcab",
    "drv",
    "exe",
    "gadget",
    "hta",
    "inf",
    "ins",
    "iso",
    "isp",
    "jar",
    "js",
    "jse",
    "lnk",
    "msc",
    "msh",
    "msi",
    "msix",
    "msixbundle",
    "msp",
    "mst",
    "ocx",
    "pif",
    "ps1",
    "ps1xml",
    "psd1",
    "psm1",
    "py",
    "pyc",
    "pyw",
    "reg",
    "scf",
    "scr",
    "sct",
    "settingcontent-ms",
    "sh",
    "shb",
    "so",
    "sys",
    "url",
    "vb",
    "vbe",
    "vbs",
    "vhd",
    "vhdx",
    "website",
    "ws",
    "wsc",
    "wsf",
    "wsh",
    "xll",
];

/// Checks one path the way Windows would see it.
pub fn check_path(path: &str) -> Result<(), String> {
    let fail = |problem: &str| Err(format!("the path `{path}` {problem}"));
    if path.is_empty() {
        return Err("the path is empty".to_owned());
    }
    if path.encode_utf16().count() > MAX_PATH {
        return Err(format!(
            "the path `{path}` has more than {MAX_PATH} characters"
        ));
    }
    if path.contains('\\') {
        return fail("contains `\\`; use `/`");
    }
    if path.starts_with('/') || path.contains(':') {
        return fail("is not relative to the mod's folder");
    }
    for part in path.split('/') {
        if part == ".." {
            return fail("leaves the mod's folder");
        }
        if part.is_empty() || part == "." {
            return fail("contains an empty part");
        }
        if part.ends_with(['.', ' ']) || part.starts_with(' ') {
            return fail("has a part that starts with a space or ends with a space or dot");
        }
        if part
            .chars()
            .any(|c| c.is_control() || matches!(c, '<' | '>' | '"' | '|' | '?' | '*'))
        {
            return fail("contains characters Windows does not allow");
        }
        if is_reserved(part) {
            return fail("uses a name Windows reserves");
        }
    }
    Ok(())
}

/// Whether a path leads above the folder it is unpacked into. No zip program writes one like this.
pub fn climbs_out(path: &str) -> bool {
    let mut depth = 0i32;
    path.split(['/', '\\']).any(|part| {
        depth += match part {
            "" | "." => 0,
            ".." => -1,
            _ => 1,
        };
        depth < 0
    })
}

/// Nobody expects a program behind these names.
const HARMLESS: &[&str] = &[
    "bmp", "css", "csv", "flac", "gif", "htm", "html", "jpeg", "jpg", "json", "md", "mp3", "mp4",
    "ogg", "otf", "pdf", "png", "toml", "ttf", "txt", "wav", "webm", "webp", "xml",
];

/// Whether this is a complete Windows program under the name of a picture, a sound or a text. Other names
/// happen by mistake: a C# project that is set to make a program names it `.dll` all the same.
pub fn is_hidden_program(path: &str, content: &[u8]) -> bool {
    const EXECUTABLE: u16 = 0x2;
    const DLL: u16 = 0x2000;
    let extension = path
        .rsplit_once('.')
        .map(|(_, end)| end.to_ascii_lowercase());
    let extension = extension.as_deref().unwrap_or("");
    if !HARMLESS.contains(&extension) || !content.starts_with(b"MZ") {
        return false;
    }
    let kind = || {
        let pe = u32::from_le_bytes(*content.get(0x3c..)?.first_chunk()?) as usize;
        let header: &[u8; 24] = content.get(pe..)?.first_chunk()?;
        let is_pe = header.starts_with(b"PE\0\0");
        is_pe.then(|| u16::from_le_bytes([header[22], header[23]]))
    };
    kind().is_some_and(|kind| kind & EXECUTABLE != 0 && kind & DLL == 0)
}

/// `con`, `nul.txt`, `COM1` and so on are devices in every folder.
pub fn is_reserved(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or(name)
        .trim_end()
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$"
    ) {
        return true;
    }
    let number = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"));
    // Windows also accepts the superscript digits.
    number.is_some_and(|rest| {
        let mut rest = rest.chars();
        matches!(
            (rest.next(), rest.next()),
            (Some('0'..='9' | '¹' | '²' | '³'), None)
        )
    })
}

/// Names and total size, before any content is read.
pub fn check_list<'a>(files: impl Iterator<Item = (&'a str, u64)> + Clone) -> Vec<Diagnostic> {
    let mut problems = Vec::new();
    // Windows compares names through an upper-case table. Folding both ways catches letters that
    // only one direction joins, such as `ſ` and `s`.
    let fold = |path: &str| path.to_uppercase().to_lowercase();
    let mut seen: HashMap<String, &str> = HashMap::new();
    let (mut count, mut total) = (0, 0u64);
    for (path, size) in files.clone() {
        count += 1;
        total = total.saturating_add(size);
        if let Err(problem) = check_path(path) {
            problems.push(Diagnostic::new(&codes::PACKAGE_PATH, problem));
        }
        if let Some(other) = seen.insert(fold(path), path) {
            problems.push(Diagnostic::new(
                &codes::PACKAGE_DUPLICATE,
                format!("`{other}` and `{path}` are the same file for Windows"),
            ));
        }
    }
    for (path, _) in files {
        let folders = path.match_indices('/').map(|(at, _)| &path[..at]);
        if let Some(other) = folders.filter_map(|folder| seen.get(&fold(folder))).next() {
            problems.push(Diagnostic::new(
                &codes::PACKAGE_DUPLICATE,
                format!("`{other}` is a file, but `{path}` needs a folder of this name"),
            ));
        }
    }
    if count > MAX_FILES || total > MAX_UNPACKED {
        problems.push(
            Diagnostic::new(
                &codes::PACKAGE_TOO_LARGE,
                format!(
                    "the mod has {count} files with {} MiB in total",
                    total >> 20
                ),
            )
            .help(format!(
                "possible are {MAX_FILES} files and {} MiB",
                MAX_UNPACKED >> 20
            )),
        );
    }
    problems
}

/// Every file the manifest names must be there.
pub fn check_named_files<'a>(
    manifest: &ManifestFile,
    names: impl Iterator<Item = &'a str> + Clone,
) -> Vec<Diagnostic> {
    let content = &manifest.manifest;
    let code = content.code.iter().flat_map(|code| {
        let libraries = code.libraries.iter().enumerate();
        std::iter::once(("code", "main", None, &code.main))
            .chain(libraries.map(|(index, name)| ("code", "libraries", Some(index), name)))
    });
    [
        ("mod", "icon", None, &content.icon),
        ("mod", "readme", None, &content.readme),
    ]
    .into_iter()
    .chain(code)
    .filter(|(.., path)| !names.clone().any(|name| name == path.as_str()))
    .map(|(section, key, index, path)| {
        let problem = Diagnostic::new(
            &codes::PACKAGE_MISSING_FILE,
            format!("the file `{path}` does not exist in the mod's folder"),
        )
        .suggest(path, names.clone());
        manifest.locate(problem, section, key, index)
    })
    .collect()
}

pub fn check_file(manifest: &ManifestFile, path: &str, content: &[u8]) -> Option<Diagnostic> {
    if path == manifest::FILE_NAME || path == MANIFEST_JSON {
        return None;
    }
    let extension = path
        .rsplit_once('.')
        .map(|(_, end)| end.to_ascii_lowercase());
    let extension = extension.as_deref().unwrap_or("");
    let runs =
        content.starts_with(b"MZ") || content.starts_with(b"\x7fELF") || content.starts_with(b"#!");
    if FORBIDDEN.contains(&extension) || (runs && extension != "dll") {
        return Some(
            Diagnostic::new(
                &codes::PACKAGE_FORBIDDEN_FILE,
                format!("`{path}` is a program or script"),
            )
            .help("remove it from the mod's folder"),
        );
    }
    if extension == "dll" {
        return check_dll(manifest, path, content);
    }
    if path == manifest.manifest.icon {
        let problem = check_icon(content)?;
        let problem = Diagnostic::new(&codes::PACKAGE_ICON, format!("the icon `{path}` {problem}"));
        return Some(manifest.locate(problem, "mod", "icon", None));
    }
    if path == manifest.manifest.readme {
        let problem = if content.len() > MAX_README {
            "is larger than 1 MiB"
        } else if std::str::from_utf8(content).is_err() {
            "is not UTF-8 text"
        } else {
            return None;
        };
        let problem = Diagnostic::new(
            &codes::PACKAGE_README,
            format!("the readme `{path}` {problem}"),
        );
        return Some(manifest.locate(problem, "mod", "readme", None));
    }
    None
}

fn check_dll(manifest: &ManifestFile, path: &str, content: &[u8]) -> Option<Diagnostic> {
    if !manifest.manifest.dlls().any(|dll| dll == path) {
        let help = match &manifest.manifest.code {
            Some(_) => format!("add \"{path}\" to `libraries`, or remove the file"),
            None => format!("add a section [code] with main = \"{path}\", or remove the file"),
        };
        return Some(
            Diagnostic::new(
                &codes::PACKAGE_UNLISTED_DLL,
                format!("`{path}` is not listed in {}", manifest::FILE_NAME),
            )
            .help(help),
        );
    }
    (!is_managed_dll(content)).then(|| {
        Diagnostic::new(
            &codes::PACKAGE_NATIVE_DLL,
            format!("`{path}` is not a .NET assembly"),
        )
    })
}

fn check_icon(content: &[u8]) -> Option<String> {
    if content.len() > MAX_ICON {
        return Some(format!(
            "has {} KiB, at most 512 are possible",
            content.len() / 1024
        ));
    }
    // Signature, then always the IHDR chunk, which starts with width and height.
    let header = content
        .strip_prefix(b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR")
        .and_then(|rest| rest.first_chunk::<8>());
    let Some(header) = header else {
        return Some("is not a PNG image".to_owned());
    };
    let side = |at: usize| {
        u32::from_be_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
    };
    let (width, height) = (side(0), side(4));
    (width != ICON_SIDE || height != ICON_SIDE)
        .then(|| format!("has {width}x{height} pixels, it must have {ICON_SIDE}x{ICON_SIDE}"))
}

/// Whether the file is a Windows DLL with a .NET header. The checker looks inside later; this only
/// keeps native code out.
pub fn is_managed_dll(content: &[u8]) -> bool {
    fn number<const N: usize>(content: &[u8], at: usize) -> Option<[u8; N]> {
        content.get(at..)?.first_chunk().copied()
    }
    let has_clr_header = || {
        if !content.starts_with(b"MZ") {
            return None;
        }
        let pe = u32::from_le_bytes(number(content, 0x3c)?) as usize;
        if number(content, pe)? != *b"PE\0\0" {
            return None;
        }
        let optional = pe + 24;
        let directories = match u16::from_le_bytes(number(content, optional)?) {
            0x10b => optional + 96,
            0x20b => optional + 112,
            _ => return None,
        };
        let count = u32::from_le_bytes(number(content, directories - 4)?);
        let address = u32::from_le_bytes(number(content, directories + 14 * 8)?);
        Some(count > 14 && address != 0)
    };
    has_clr_header().unwrap_or(false)
}
