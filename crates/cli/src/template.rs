//! `patchbay new`

use crate::context::{VERSION, absolute};
use crate::output::{Failure, Outcome, typed};
use patchbay_core::{ModId, files, manifest};
use std::fs;
use std::path::{Path, PathBuf};

const FILES: &[(&str, &str)] = &[
    (
        "{{Name}}.csproj",
        include_str!("../../../sdk/templates/mod/Mod.csproj"),
    ),
    (
        "{{Name}}Mod.cs",
        include_str!("../../../sdk/templates/mod/Mod.cs"),
    ),
    (
        "patchbay.toml",
        include_str!("../../../sdk/templates/mod/patchbay.toml"),
    ),
    (
        "README.md",
        include_str!("../../../sdk/templates/mod/README.md"),
    ),
    (
        ".gitignore",
        include_str!("../../../sdk/templates/mod/gitignore"),
    ),
];
const ICON: &[u8] = include_bytes!("../../../sdk/templates/mod/icon.png");

/// Classes and DLLs a mod sees anyway. The same name for the mod would hide them, or replace them.
const TAKEN: &[&str] = &[
    "Events",
    "Flow",
    "Game",
    "Log",
    "Mod",
    "Mods",
    "Patchbay",
    "Settings",
    "StageTour",
    "System",
    "Unity",
    "UnityEngine",
];

/// Returns the new folder.
pub fn create(id: &ModId, folder: Option<PathBuf>) -> Outcome<PathBuf> {
    let words: Vec<String> = id
        .as_str()
        .split_once('.')
        .map_or("", |(_, name)| name)
        .split('_')
        .filter(|word| !word.is_empty())
        .map(capitalise)
        .collect();
    let name = class_name(&words);
    // Not the name of the mod: a mod about the loading screen could not use the game's class
    // `LoadingScreen` in a namespace of that name.
    let namespace = format!(
        "{}Mods",
        id.author().split('_').map(capitalise).collect::<String>()
    );
    let folder = folder.unwrap_or_else(|| PathBuf::from(&name));
    if is_used(&folder) {
        return Err(Failure::Message(format!(
            "{} is not empty. Choose another folder with --folder",
            folder.display()
        )));
    }
    if let Some(outer) = find_project_around(&absolute(&folder)?) {
        let beside = outer.with_file_name(&name);
        return Err(Failure::Message(format!(
            "{} would be inside the project in {}, which takes everything in its folder for a part \
             of itself. Choose another place, for example --folder {}",
            folder.display(),
            outer.display(),
            typed(&beside)
        )));
    }
    let fill = |text: &str| {
        text.replace("{{Name}}", &name)
            .replace("{{Namespace}}", &namespace)
            .replace("{{id}}", id.as_str())
            .replace("{{title}}", &words.join(" "))
            .replace("{{author}}", id.author())
            .replace("{{patchbay}}", &compatible_versions(VERSION))
    };
    for (path, text) in FILES {
        files::write_atomic(&folder.join(fill(path)), fill(text).as_bytes())?;
    }
    files::write_atomic(&folder.join("icon.png"), ICON)?;
    Ok(folder)
}

fn is_used(folder: &Path) -> bool {
    fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_some()) || folder.is_file()
}

fn find_project_around(folder: &Path) -> Option<&Path> {
    folder.ancestors().skip(1).find(|outer| {
        let is_project = |path: PathBuf| path.extension().is_some_and(|kind| kind == "csproj");
        outer.join(manifest::FILE_NAME).is_file()
            || fs::read_dir(outer)
                .is_ok_and(|entries| entries.flatten().any(|entry| is_project(entry.path())))
    })
}

fn capitalise(word: &str) -> String {
    let mut letters = word.chars();
    let first = letters.next().map(|letter| letter.to_ascii_uppercase());
    first.into_iter().chain(letters).collect()
}

fn class_name(words: &[String]) -> String {
    let name = words.concat();
    if TAKEN.contains(&name.as_str()) {
        format!("My{name}")
    } else {
        name
    }
}

/// Before 1.0 every second number may break something.
fn compatible_versions(version: &str) -> String {
    let mut numbers = version
        .split('.')
        .map(|part| part.parse::<u64>().unwrap_or(0));
    let (major, minor) = (numbers.next().unwrap_or(0), numbers.next().unwrap_or(0));
    match major {
        0 => format!(">=0.{minor}, <0.{}", minor + 1),
        _ => format!(">={major}.{minor}, <{}", major + 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use patchbay_core::ManifestFile;

    #[test]
    fn a_new_mod_has_a_valid_manifest_and_names() {
        let folder = tempfile::tempdir().unwrap();
        for (id, name, title) in [
            ("zoe.fancy_glow", "FancyGlow", "Fancy Glow"),
            ("zoe.game", "MyGame", "Game"),
            ("zoe.notes3d", "Notes3d", "Notes3d"),
        ] {
            let target = folder.path().join(name);
            let created = create(&id.parse().unwrap(), Some(target.clone()));
            assert_eq!(created.unwrap_or_else(|_| panic!("{id}")), target);
            let manifest = ManifestFile::read(&target).unwrap().manifest;
            assert_eq!((manifest.id.as_str(), manifest.name.as_str()), (id, title));
            assert_eq!(manifest.code.unwrap().main, format!("{name}.dll"));
            assert!(manifest.game.patchbay.matches(&VERSION.parse().unwrap()));
            for file in [
                format!("{name}.csproj"),
                format!("{name}Mod.cs"),
                ".gitignore".to_owned(),
            ] {
                let text = fs::read_to_string(target.join(&file)).unwrap();
                assert!(!text.contains("{{"), "{file}");
            }
            assert!(
                create(&id.parse().unwrap(), Some(target)).is_err(),
                "nothing is overwritten"
            );
        }
    }

    #[test]
    fn a_new_mod_is_not_put_into_another_one() {
        let folder = tempfile::tempdir().unwrap();
        let id: ModId = "zoe.fancy_glow".parse().unwrap();
        let outer = folder.path().join("Outer");
        assert!(create(&id, Some(outer.clone())).is_ok());
        let is_refused = |target: PathBuf| match create(&id, Some(target.clone())) {
            Err(Failure::Message(message)) => {
                assert!(
                    message.contains(&typed(&folder.path().join("FancyGlow"))),
                    "{message}"
                );
                !target.exists()
            }
            _ => false,
        };
        assert!(is_refused(outer.join("Inner")));
        // One of the two files is enough.
        fs::remove_file(outer.join("patchbay.toml")).unwrap();
        assert!(is_refused(outer.join("mods/Inner")));
        assert!(create(&id, Some(folder.path().join("Beside"))).is_ok());
    }

    #[test]
    fn requirements_end_before_the_next_breaking_version() {
        assert_eq!(compatible_versions("0.1.7"), ">=0.1, <0.2");
        assert_eq!(compatible_versions("1.4.0"), ">=1.4, <2");
    }
}
