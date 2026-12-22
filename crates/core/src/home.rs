//! The Patchbay folder: where everything is, and the settings.

use crate::diagnostic::{Diagnostic, codes};
use crate::files;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// `<home>` in the documentation. Only knows paths; it creates nothing by itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Home {
    folder: PathBuf,
}

impl Home {
    pub fn new(folder: impl Into<PathBuf>) -> Result<Self, Diagnostic> {
        let folder = folder.into();
        // `version.dll` ignores a relative path, and a line break would end the line in its file.
        // The launch files are text, so the path must be valid Unicode.
        let is_text = folder
            .to_str()
            .is_some_and(|path| !path.contains(['\r', '\n']));
        if folder.is_absolute() && is_text {
            Ok(Self { folder })
        } else {
            Err(Diagnostic::new(
                &codes::HOME_FOLDER,
                format!("{} is not the full path of a folder", folder.display()),
            ))
        }
    }

    /// `%LOCALAPPDATA%\Patchbay`, where `version.dll` looks if nothing else is configured.
    pub fn default_folder() -> Option<PathBuf> {
        let folder = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
        folder.is_absolute().then(|| folder.join("Patchbay"))
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Read by `version.dll`.
    pub fn launch_file(&self, instance: &str) -> PathBuf {
        self.folder.join("launch").join(format!("{instance}.ini"))
    }

    /// Read by the loader.
    pub fn plan(&self, instance: &str) -> PathBuf {
        self.folder.join("launch").join(format!("{instance}.json"))
    }

    /// Written by the runtime while the game runs.
    pub fn session(&self, instance: &str) -> PathBuf {
        self.folder
            .join("launch")
            .join(format!("{instance}.session.json"))
    }

    /// What the runtime asks the launcher for while the game runs, see [`patchbay_plan::request`].
    pub fn request(&self, instance: &str) -> PathBuf {
        self.folder
            .join("launch")
            .join(format!("{instance}.request.json"))
    }

    /// The answer to it.
    pub fn answer(&self, instance: &str) -> PathBuf {
        self.folder
            .join("launch")
            .join(format!("{instance}.answer.json"))
    }

    /// Log of the last start of an instance.
    pub fn log(&self, instance: &str) -> PathBuf {
        self.folder.join("logs").join(format!("{instance}.log"))
    }

    /// Of `version.dll`. Says why the loader was not even started.
    pub fn bootstrap_log(&self) -> PathBuf {
        self.folder.join("logs").join("bootstrap.log")
    }

    pub fn instances(&self) -> PathBuf {
        self.folder.join("instances")
    }

    /// Unpacked packages by SHA-256.
    pub fn cache(&self) -> PathBuf {
        self.folder.join("cache")
    }

    /// `build` is [`crate::steam::BuildHashes::id`].
    pub fn game_index(&self, build: &str) -> PathBuf {
        self.folder.join("games").join(build).join("index.pbapi")
    }

    /// Made from the index. Every version of Patchbay makes its own, because it may do it differently.
    pub fn bindings(&self, build: &str) -> PathBuf {
        let version = env!("CARGO_PKG_VERSION");
        self.folder
            .join("games")
            .join(build)
            .join(version)
            .join("StageTour.dll")
    }

    /// Remembers the hashes of game files, which take a second to compute.
    pub fn hash_cache(&self) -> PathBuf {
        self.folder.join("games").join("hashes.json")
    }

    /// Loader, runtime and .NET of one Patchbay version.
    pub fn components(&self, version: &str) -> PathBuf {
        self.folder.join("components").join(version)
    }

    /// Verified documents of one registry. Different registries never share a folder.
    pub fn registry(&self, location: &str) -> PathBuf {
        let name = &files::sha256(location.trim_end_matches('/').as_bytes())[..16];
        self.folder.join("registry").join(name)
    }

    pub fn settings_file(&self) -> PathBuf {
        self.folder.join("settings.toml")
    }
}

/// `settings.toml`
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Address or folder of the registry; the program's built-in one if absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub registry: Option<String>,
    /// Public keys of that registry.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub registry_keys: Vec<String>,
    /// The instance used last.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
    /// Settings of the launcher and of newer versions, kept as they are.
    #[serde(flatten)]
    pub other: toml::Table,
}

impl Settings {
    /// Defaults if there is no file yet.
    pub fn load(home: &Home) -> Result<Self, Diagnostic> {
        let path = home.settings_file();
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = String::from_utf8(files::read(&path)?).unwrap_or_default();
        toml::from_str(&text).map_err(|error| {
            Diagnostic::new(
                &codes::SETTINGS_FILE,
                format!("{} is damaged: {}", path.display(), error.message()),
            )
            .help("correct or delete the file; your mods are not affected")
        })
    }

    pub fn save(&self, home: &Home) -> Result<(), Diagnostic> {
        let text = toml::to_string_pretty(self).map_err(|error| {
            Diagnostic::new(
                &codes::SETTINGS_FILE,
                format!("the settings cannot be saved: {error}"),
            )
        })?;
        files::write_atomic(&home.settings_file(), text.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_and_keep_what_they_do_not_know() {
        let folder = tempfile::tempdir().unwrap();
        let home = Home::new(folder.path()).unwrap();
        assert_eq!(Settings::load(&home).unwrap(), Settings::default());
        std::fs::write(
            home.settings_file(),
            "instance = \"co-op\"\n[window]\nwidth = 900\n",
        )
        .unwrap();
        let mut settings = Settings::load(&home).unwrap();
        settings.registry = Some("https://mods.example/v1/".into());
        settings.save(&home).unwrap();
        let loaded = Settings::load(&home).unwrap();
        assert_eq!(loaded, settings);
        assert_eq!(loaded.instance.as_deref(), Some("co-op"));
        assert_eq!(loaded.other["window"]["width"].as_integer(), Some(900));

        std::fs::write(home.settings_file(), "instance = [").unwrap();
        assert_eq!(Settings::load(&home).unwrap_err().code.id, "PB6015");
    }

    #[test]
    fn the_home_folder_is_a_full_path() {
        assert_eq!(Home::new("relative").unwrap_err().code.id, "PB6014");
        assert_eq!(Home::new("C:\\a\nplan=x").unwrap_err().code.id, "PB6014");
    }

    #[test]
    fn every_version_of_patchbay_makes_its_own_bindings() {
        let home = Home::new("C:\\pb").unwrap();
        let bindings = home.bindings("build");
        assert_eq!(
            bindings.file_name().unwrap(),
            "StageTour.dll",
            "assemblies are found by name"
        );
        assert!(
            bindings
                .iter()
                .any(|part| part == env!("CARGO_PKG_VERSION"))
        );
        assert!(
            !home
                .game_index("build")
                .iter()
                .any(|part| part == env!("CARGO_PKG_VERSION"))
        );
    }

    #[test]
    fn registries_do_not_share_a_folder() {
        let home = Home::new("C:\\pb").unwrap();
        assert_eq!(
            home.registry("https://a.example/v1"),
            home.registry("https://a.example/v1/")
        );
        assert_ne!(
            home.registry("https://a.example/v1"),
            home.registry("https://b.example/v1")
        );
    }
}
