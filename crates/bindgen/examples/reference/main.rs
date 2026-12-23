//! A stand-in for `StageTour.dll` that is enough to compile `managed/Patchbay.Game` and the example
//! mods, for computers without the game. `scripts/reference.ps1` uses both forms:
//!
//! ```text
//! cargo run -p patchbay-bindgen --example reference -- describe StageTour.dll managed/StageTour.txt managed/Patchbay.Game Patchbay.Game.dll
//! cargo run -p patchbay-bindgen --example reference -- build managed/StageTour.txt StageTour.dll
//! ```
//!
//! The first one needs the full bindings and writes down which types and members of them the
//! programs use. After the text come all programs and the folders with their sources. The second one
//! makes a DLL of the text, on any computer.
//!
//! The text is no C# because C# cannot say everything the bindings contain: it always names the two
//! methods of an event `add_X` and `remove_X`, which are other methods in the bindings.

mod build;
mod describe;
mod uses;

use patchbay_clr::Assembly;
use std::collections::HashSet;
use std::path::Path;
use uses::Uses;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const HEAD: &str = "\
// What Patchbay.Game and the example mods use of the game, for computers that do not have it: names
// only, no code. Made by scripts/reference.ps1. docs/RELEASING.md says when to make it again.
";

fn main() -> Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        ["describe", bindings, text, ref inputs @ ..] => {
            let (programs, folders): (Vec<&str>, Vec<&str>) =
                inputs.iter().partition(|input| input.ends_with(".dll"));
            let bindings = read_assembly(bindings)?;
            let programs: Vec<Assembly> = programs
                .into_iter()
                .map(read_assembly)
                .collect::<Result<_>>()?;
            let mut sources = String::new();
            for folder in folders {
                add_sources(Path::new(folder), &mut sources)?;
            }
            let uses = Uses::find(&bindings, &programs, &sources)?;
            let words = sources
                .split(|letter: char| letter != '_' && !letter.is_alphanumeric())
                .collect::<HashSet<_>>();
            let described = describe::describe(&bindings, &uses, &words)?;
            std::fs::write(text, format!("{HEAD}{described}"))?;
            let (types, members) = (uses.types.len(), uses.members.len());
            println!("{text}: {types} types, {members} members");
        }
        ["build", text, dll] => {
            let built = build::build(&std::fs::read_to_string(text)?)
                .map_err(|error| format!("{text}: {error}"))?;
            std::fs::write(dll, built)?;
        }
        _ => {
            return Err(
                "usage: reference describe <StageTour.dll> <text> <programs and folders>, or \
                 reference build <text> <StageTour.dll>"
                    .into(),
            );
        }
    }
    Ok(())
}

fn read_assembly(path: &str) -> Result<Assembly> {
    let file = std::fs::read(path).map_err(|error| format!("{path}: {error}"))?;
    Ok(Assembly::parse(file).map_err(|error| format!("{path}: {error}"))?)
}

/// Adds all C# files in a folder, one after the other.
fn add_sources(folder: &Path, sources: &mut String) -> Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            // The compiler may have put its own files there.
            if !path.ends_with("obj") {
                add_sources(&path, sources)?;
            }
        } else if path.extension().is_some_and(|extension| extension == "cs") {
            *sources += &std::fs::read_to_string(path)?;
            *sources += "\n";
        }
    }
    Ok(())
}
