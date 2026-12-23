//! The parts of `scripts/package.ps1` that need this crate.
//!
//! ```text
//! cargo run --release -p patchbay-core --example package -- components <folder> <archive>
//! cargo run --release -p patchbay-core --example package -- mod <folder> <folder for the package>
//! ```
//!
//! The first one makes the archive the launcher is compiled with. The second one packs a mod that was
//! compiled already. Unlike `patchbay pack` it does not look at the game, which is not there when a
//! release is made. `crates/cli/tests/end_to_end.rs` checks the examples.

use patchbay_core::package::{EXTENSION, PackageSource};
use patchbay_core::{Diagnostic, Task, components, files};
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let result = match arguments[..] {
        ["components", folder, archive] => pack_components(folder.as_ref(), archive.as_ref()),
        ["mod", folder, target] => pack_mod(folder.as_ref(), target.as_ref()),
        _ => {
            eprintln!("usage: package components <folder> <archive> | mod <folder> <target>");
            return ExitCode::from(2);
        }
    };
    let Err(problems) = result else {
        return ExitCode::SUCCESS;
    };
    for problem in problems {
        eprintln!("{problem}");
    }
    ExitCode::FAILURE
}

fn pack_components(folder: &Path, archive: &Path) -> Result<(), Vec<Diagnostic>> {
    let one = |problem| vec![problem];
    let packed = components::pack(folder).map_err(one)?;
    files::write_atomic(archive, &packed).map_err(one)?;
    let size = packed.len() as f64 / f64::from(1 << 20);
    println!("{}: {size:.1} MB", archive.display());
    Ok(())
}

fn pack_mod(folder: &Path, target: &Path) -> Result<(), Vec<Diagnostic>> {
    let source = PackageSource::from_folder(folder)?;
    let about = &source.manifest.manifest;
    let file = target.join(format!("{}-{}.{EXTENSION}", about.id, about.version));
    source.write(&file, Task::quiet())?;
    println!("{}", file.display());
    Ok(())
}
