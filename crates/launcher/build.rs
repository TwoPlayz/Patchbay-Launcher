//! Gives `Patchbay.exe` its icon and its entry in the file properties, and puts Patchbay's own files
//! into it if there are any.

use std::path::{Path, PathBuf};

/// Path of the archive that `scripts/package.ps1` makes. Without it the program looks for the files
/// next to it, so that compiling and testing needs neither .NET nor the game.
const COMPONENTS: &str = "PATCHBAY_COMPONENTS";

fn main() {
    println!("cargo::rerun-if-changed=../../assets/patchbay.ico");
    embed_components();
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("../../assets/patchbay.ico")
        .set("ProductName", "Patchbay")
        .set(
            "FileDescription",
            "Patchbay, mods for STAGE TOUR (unofficial)",
        )
        .compile()
        .expect("the resource compiler comes with the Windows SDK, like the linker");
}

/// Writes the value of a constant in `src/backend.rs`.
fn embed_components() {
    println!("cargo::rerun-if-env-changed={COMPONENTS}");
    let folder = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets it"));
    let value = match std::env::var_os(COMPONENTS).filter(|path| !path.is_empty()) {
        None => "None",
        Some(archive) => {
            let archive = Path::new(&archive);
            println!("cargo::rerun-if-changed={}", archive.display());
            // A copy, because the archive may change while the compiler reads it.
            std::fs::copy(archive, folder.join("components"))
                .unwrap_or_else(|error| panic!("{COMPONENTS}, {}: {error}", archive.display()));
            r#"Some(include_bytes!(concat!(env!("OUT_DIR"), "/components")))"#
        }
    };
    std::fs::write(folder.join("components.rs"), value).expect("the folder is for that");
}
