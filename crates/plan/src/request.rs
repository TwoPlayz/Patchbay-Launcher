//! What the runtime asks the launcher for while the game runs.
//!
//! The runtime writes a [`Request`] and starts the launcher with `--from-game`. It has no window
//! then, does what was asked with the same checks as always, writes an [`Answer`] and ends. Only the
//! launcher resolves, downloads and checks mods, so there is one place that knows how.

use crate::{ModEntry, OffMod};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Of both files.
pub const FORMAT: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub format: u32,
    /// Repeated in the answer, so that an old one is never taken for a new one.
    pub id: String,
    pub ask: Ask,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Ask {
    /// What it takes to have the mods of a party, by id and version. Changes nothing. The list comes
    /// from another player, so nothing in it is trusted.
    Look { mods: BTreeMap<String, String> },
    /// Installs them, or switches them on.
    Get { mods: BTreeMap<String, String> },
    /// Asks the player whether to install or switch on a mod that another one would like to have, and
    /// does it after a yes. The id and the reason come from that mod, so they are not trusted.
    Suggest {
        #[serde(rename = "mod")]
        id: String,
        /// Name of the mod that asks.
        by: String,
        /// In its words. Can be empty.
        reason: String,
    },
    /// Asks the player whether to open a page for a mod, and does it after a yes.
    Open {
        address: String,
        by: String,
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    pub format: u32,
    pub id: String,
    /// Why it is not possible, for the player. Nothing was changed then.
    pub problem: Option<String>,
    /// For the mods of a `look` or `get`. What no party needs is left out.
    pub offers: Vec<Offer>,
    /// What happens to other mods, one sentence each.
    pub also: Vec<String>,
    /// Bytes to download for all of them.
    pub download_size: u64,
    /// Whether the player has said yes, if there was a question.
    pub agreed: bool,
    /// The instance after a change.
    pub now: Option<Now>,
}

/// A mod another player has, and how to get it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    pub id: String,
    pub version: String,
    /// The id if nothing else is known.
    pub name: String,
    pub state: OfferState,
    /// Why it cannot be used, for the player.
    pub reason: Option<String>,
    /// What the player should know before it comes, one sentence each.
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OfferState {
    /// Installed in this version and on.
    Here,
    /// Installed in this version, but switched off.
    Off,
    /// It can be installed.
    Store,
    /// No registry has it, so it is a file on the computer of the other player.
    Unknown,
    /// It must not be used, or cannot.
    Refused,
}

/// What a plan would say now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Now {
    /// As in [`crate::Play::framework`]. More than at the start needs a new start.
    pub framework: Vec<String>,
    pub mods: Vec<ModEntry>,
    pub off: Vec<OffMod>,
}

impl Request {
    pub fn parse(text: &str) -> Result<Self, String> {
        let request: Self = serde_json::from_str(text).map_err(|error| error.to_string())?;
        if request.format != FORMAT {
            return Err(format!(
                "it has format {}, but this is format {FORMAT}",
                request.format
            ));
        }
        Ok(request)
    }
}

impl Answer {
    pub fn new(request: &Request) -> Self {
        Self {
            format: FORMAT,
            id: request.id.clone(),
            problem: None,
            offers: Vec::new(),
            also: Vec::new(),
            download_size: 0,
            agreed: false,
            now: None,
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("an answer is always valid JSON")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The runtime writes these texts.
    #[test]
    fn requests_look_like_this() {
        let parse =
            |ask: &str| Request::parse(&format!(r#"{{"format":1,"id":"ab12","ask":{ask}}}"#));
        let mods = BTreeMap::from([("ann.skins".to_owned(), "1.2.0".to_owned())]);
        let ask = |kind: &str| {
            parse(&format!(
                r#"{{"kind":"{kind}","mods":{{"ann.skins":"1.2.0"}}}}"#
            ))
            .unwrap()
            .ask
        };
        assert_eq!(ask("look"), Ask::Look { mods: mods.clone() });
        assert_eq!(ask("get"), Ask::Get { mods });
        let (by, reason) = ("Hits".to_owned(), "it is good".to_owned());
        let ask = r#"{"kind":"suggest","mod":"ann.skins","by":"Hits","reason":"it is good"}"#;
        let suggest = Ask::Suggest {
            id: "ann.skins".into(),
            by: by.clone(),
            reason: reason.clone(),
        };
        assert_eq!(parse(ask).unwrap().ask, suggest);
        let ask = r#"{"kind":"open","address":"https://a.org","by":"Hits","reason":"it is good"}"#;
        let open = Ask::Open {
            address: "https://a.org".into(),
            by,
            reason,
        };
        assert_eq!(parse(ask).unwrap().ask, open);
        // Mods are switched and removed in the launcher only.
        assert!(parse(r#"{"kind":"switch","mod":"ann.skins","on":true}"#).is_err());
        assert!(parse(r#"{"kind":"remove","mod":"ann.skins"}"#).is_err());
        assert!(Request::parse(r#"{"format":2,"id":"","ask":{"kind":"look","mods":{}}}"#).is_err());
    }
}
