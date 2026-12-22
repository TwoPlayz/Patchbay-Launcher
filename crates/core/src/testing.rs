//! Small but valid mods for tests.

use crate::package::{Package, PackageSource};
use crate::task::Task;
use std::fs;
use std::path::{Path, PathBuf};

/// The header of a .NET assembly followed by a text, so that every version differs.
pub fn managed_dll(content: &str) -> Vec<u8> {
    let mut dll = vec![0; 0x200];
    dll[..2].copy_from_slice(b"MZ");
    dll[0x3c] = 0x80;
    dll[0x80..0x84].copy_from_slice(b"PE\0\0");
    let optional = 0x80 + 24;
    dll[optional..optional + 2].copy_from_slice(&0x20bu16.to_le_bytes());
    dll[optional + 108] = 16; // number of data directories
    dll[optional + 112 + 14 * 8 + 1] = 0x20; // address of the .NET header
    dll.extend(content.as_bytes());
    dll
}

pub fn png(width: u32, height: u32) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    png.extend(width.to_be_bytes());
    png.extend(height.to_be_bytes());
    png.extend([8, 6, 0, 0, 0]);
    png
}

pub fn manifest(id: &str, version: &str, extra: &str) -> String {
    let name = id.split_once('.').unwrap().1;
    format!(
        r#"[mod]
id = "{id}"
name = "{name}"
version = "{version}"
description = "A test"
authors = ["Tester"]
icon = "icon.png"
readme = "README.md"

[code]
main = "{name}.dll"
abilities = []

[game]
patchbay = ">=0.1, <0.2"

{extra}"#
    )
}

/// Writes a complete mod folder.
pub fn mod_folder(folder: &Path, id: &str, version: &str, extra: &str) {
    fs::create_dir_all(folder).unwrap();
    let name = id.split_once('.').unwrap().1;
    fs::write(folder.join("patchbay.toml"), manifest(id, version, extra)).unwrap();
    fs::write(folder.join("icon.png"), png(256, 256)).unwrap();
    fs::write(folder.join("README.md"), format!("# {id}")).unwrap();
    let dll = managed_dll(&format!("{id} {version}"));
    fs::write(folder.join(format!("{name}.dll")), dll).unwrap();
}

/// Packs such a mod and returns the file.
pub fn package(folder: &Path, id: &str, version: &str, extra: &str) -> PathBuf {
    let source = folder.join(format!("{id}-{version}"));
    mod_folder(&source, id, version, extra);
    let output = folder.join(format!("{id}-{version}.patchbay"));
    pack(&source, &output).unwrap();
    output
}

pub fn pack(source: &Path, output: &Path) -> Result<Package, Vec<crate::diagnostic::Diagnostic>> {
    PackageSource::from_folder(source)?.write(output, Task::quiet())
}
