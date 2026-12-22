//! The launch plan: one JSON file the launcher writes before it starts the game.
//!
//! The launcher has already resolved versions, checked compatibility and picked the load order.
//! The loader inside the game does exactly what the plan says and decides nothing itself, so what
//! the launcher checked is what runs. Every code file is listed with its SHA-256 and the loader
//! compares it again right before loading.

pub mod request;

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Changes whenever an older loader could misread a newer plan.
pub const FORMAT: u32 = 2;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub format: u32,
    /// Name of the instance, for logs and window titles.
    pub instance: String,
    pub mode: Mode,
    /// The log file of this session. Replaced at every start.
    pub log: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Mode {
    /// Write an index of every type and method in the game, then exit before the game starts.
    Index {
        /// Where to write the index.
        output: PathBuf,
    },
    /// Load mods and play.
    Play(Box<Play>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Play {
    /// Folder with `coreclr.dll` and the .NET base library.
    pub dotnet: PathBuf,
    /// Base library files (names without folder) that code in the game may use. Anything that is
    /// not listed cannot be loaded, not even by a mod that was built against it.
    pub framework: Vec<String>,
    /// `Patchbay.Runtime.dll`, the managed half of the loader.
    pub runtime: CodeFile,
    /// Assemblies every mod can use: `Patchbay.dll` and the generated `StageTour.dll`.
    pub shared: Vec<CodeFile>,
    /// Status file the launcher watches while the game runs.
    pub session: PathBuf,
    /// Where mods keep settings and saved data, one folder per mod.
    pub data: PathBuf,
    /// In load order: a mod always comes after everything it depends on.
    pub mods: Vec<ModEntry>,
    /// Installed, but switched off. The player can switch them on in the game.
    pub off: Vec<OffMod>,
    /// Who changes mods while the game runs. Without it that is only possible before the start.
    pub helper: Option<Helper>,
}

/// The launcher, started again by the runtime for one [`request`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Helper {
    pub program: PathBuf,
    /// The Patchbay folder, which the program needs to know.
    pub home: PathBuf,
}

/// What the menu in the game shows of a mod that is not loaded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OffMod {
    pub id: String,
    pub name: String,
    pub version: String,
    pub folder: PathBuf,
    /// Whether everybody in a party needs it.
    pub is_lobby: bool,
}

/// A file that will be executed, pinned to exact content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CodeFile {
    pub path: PathBuf,
    /// Lower-case hexadecimal SHA-256.
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModEntry {
    /// `author.name`
    pub id: String,
    pub name: String,
    pub version: String,
    /// The mod's own folder with its assets. Read-only by convention.
    pub folder: PathBuf,
    /// The mod's code. Mods that only contain content have none.
    pub code: Option<ModCode>,
    /// Ids of the mods this one may use, already in `mods` before this entry.
    pub uses: Vec<String>,
    /// Always empty: mods get nothing beyond the game.
    pub capabilities: Vec<String>,
    /// The only sites it may connect to, exactly as written here.
    pub hosts: Vec<String>,
    /// Ids of the mods that everybody in a party must have in the same version for this one to be
    /// active. Empty for mods that only concern their own player.
    pub party: Vec<String>,
    /// Names of the mods that need this one, if the player did not ask for it. It goes on and off
    /// together with them.
    pub needed_by: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModCode {
    pub main: CodeFile,
    /// Further assemblies shipped with the mod.
    pub libraries: Vec<CodeFile>,
}

impl Plan {
    pub fn read(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("cannot read the plan {}: {error}", path.display()))?;
        Self::parse(&text)
            .map_err(|error| format!("the plan {} is invalid: {error}", path.display()))
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        // Look at the version first: a newer plan should say "update", not "unknown field".
        #[derive(Deserialize)]
        struct Header {
            format: u32,
        }
        let header: Header = serde_json::from_str(text).map_err(|error| error.to_string())?;
        if header.format != FORMAT {
            return Err(format!(
                "it has format {}, but this loader understands format {FORMAT}",
                header.format
            ));
        }
        serde_json::from_str(text).map_err(|error| error.to_string())
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("a plan is always valid JSON")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Plan {
        let file = |name: &str| CodeFile {
            path: PathBuf::from(name),
            sha256: "00".repeat(32),
        };
        Plan {
            format: FORMAT,
            instance: "default".into(),
            mode: Mode::Play(Box::new(Play {
                dotnet: "C:\\pb\\dotnet".into(),
                framework: vec!["System.Runtime.dll".into()],
                runtime: file("C:\\pb\\Patchbay.Runtime.dll"),
                shared: vec![file("C:\\pb\\Patchbay.dll")],
                session: "C:\\pb\\session.json".into(),
                data: "C:\\pb\\data".into(),
                mods: vec![ModEntry {
                    id: "someone.fancy_highway".into(),
                    name: "Fancy Highway".into(),
                    version: "1.2.0".into(),
                    folder: "C:\\pb\\mods\\fancy".into(),
                    code: Some(ModCode {
                        main: file("C:\\pb\\mods\\fancy\\Fancy.dll"),
                        libraries: vec![],
                    }),
                    uses: vec![],
                    capabilities: Vec::new(),
                    hosts: vec!["api.twitch.tv".into()],
                    party: vec![],
                    needed_by: vec!["Another Mod".into()],
                }],
                off: vec![OffMod {
                    id: "someone.calm_crowd".into(),
                    name: "Calm Crowd".into(),
                    version: "0.3.0".into(),
                    folder: "C:\\pb\\mods\\calm".into(),
                    is_lobby: false,
                }],
                helper: Some(Helper {
                    program: "C:\\pb\\Patchbay.exe".into(),
                    home: "C:\\pb".into(),
                }),
            })),
            log: "C:\\pb\\logs\\latest.log".into(),
        }
    }

    #[test]
    fn survives_a_round_trip() {
        let plan = sample();
        assert_eq!(Plan::parse(&plan.to_json()).unwrap(), plan);
        let index = Plan {
            mode: Mode::Index {
                output: "C:\\x.pbapi".into(),
            },
            ..plan
        };
        assert_eq!(Plan::parse(&index.to_json()).unwrap(), index);
    }

    #[test]
    fn a_newer_format_is_named_in_the_error() {
        let error = Plan::parse(r#"{"format": 9, "something": "new"}"#).unwrap_err();
        assert!(error.contains("format 9"), "{error}");
    }

    #[test]
    fn unknown_fields_are_refused() {
        let text = sample()
            .to_json()
            .replacen("\"instance\"", "\"surprise\": 1, \"instance\"", 1);
        assert!(Plan::parse(&text).unwrap_err().contains("surprise"));
    }
}
