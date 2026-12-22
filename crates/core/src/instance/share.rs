//! An instance as a small text that can be sent to a friend.

use super::{Instance, check_name};
use crate::diagnostic::{Diagnostic, codes};
use crate::manifest::ModId;
use crate::version::{Requirement, Version};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const FORMAT: u32 = 1;
const MAX_SIZE: usize = 256 * 1024;
const INTRODUCTION: &str = "\
# A set of STAGE TOUR mods. Import this file in Patchbay to install the same mods.
";

/// What the text contains. Mods from this computer cannot be shared and are left out, as are
/// settings and saves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shared {
    format: u32,
    /// A suggestion for the name of the new instance.
    pub name: String,
    #[serde(default)]
    pub mods: BTreeMap<ModId, SharedMod>,
    /// Exact versions of all mods, including those the others need. Used if they still fit.
    #[serde(default)]
    pub versions: BTreeMap<ModId, Version>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SharedMod {
    pub version: Requirement,
    pub enabled: bool,
}

impl Shared {
    pub fn parse(text: &str) -> Result<Self, Diagnostic> {
        #[derive(Deserialize)]
        struct Header {
            format: u32,
        }
        let fail = |problem: &str| {
            Diagnostic::new(
                &codes::SHARE_FILE,
                format!("this is not a shared set of mods: {}", problem.trim_end()),
            )
            .help("copy the complete text")
        };
        if text.len() > MAX_SIZE {
            return Err(fail("it is too long"));
        }
        let header: Header = toml::from_str(text).map_err(|error| fail(error.message()))?;
        if header.format != FORMAT {
            return Err(Diagnostic::new(
                &codes::SHARE_FILE,
                "this set of mods comes from a newer version of Patchbay",
            )
            .help("update Patchbay"));
        }
        let shared: Self = toml::from_str(text).map_err(|error| fail(error.message()))?;
        check_name(&shared.name)?;
        Ok(shared)
    }

    pub fn to_text(&self) -> String {
        let toml = toml::to_string_pretty(self).expect("only tables and texts");
        format!("{INTRODUCTION}{toml}")
    }
}

impl Instance {
    /// Returns the shared form, and the ids of local mods that are missing in it.
    pub fn share(&self) -> (Shared, Vec<ModId>) {
        let (local, public): (Vec<_>, Vec<_>) = self
            .wanted
            .iter()
            .partition(|(_, wanted)| wanted.local.is_some());
        let is_local = |id: &ModId| local.iter().any(|(other, _)| *other == id);
        let shared = Shared {
            format: FORMAT,
            name: self.name.clone(),
            mods: public
                .into_iter()
                .map(|(id, wanted)| {
                    let version = wanted.version.clone();
                    (
                        id.clone(),
                        SharedMod {
                            version,
                            enabled: wanted.enabled,
                        },
                    )
                })
                .collect(),
            versions: self
                .locked
                .iter()
                .filter(|locked| !is_local(&locked.id))
                .map(|locked| (locked.id.clone(), locked.version.clone()))
                .collect(),
        };
        let missing = local.iter().map(|(id, _)| (*id).clone()).collect();
        (shared, missing)
    }
}
