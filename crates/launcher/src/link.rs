//! `patchbay://` links. They come from web pages and chats, so they are read strictly, and all they
//! can do is open a question.
//!
//! ```text
//! patchbay://install?id=ann.skins&version=1.2.0        version is optional
//! ```

use patchbay_core::diagnostic::{Diagnostic, codes};
use patchbay_core::version::parse_version;
use patchbay_core::{ModId, Version};

pub const SCHEME: &str = "patchbay";
const MAX_LENGTH: usize = 8 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    Install { id: ModId, version: Option<Version> },
}

impl Link {
    pub fn parse(text: &str) -> Result<Self, Diagnostic> {
        let refuse = |problem: &str| {
            Diagnostic::new(
                &codes::SHARE_FILE,
                format!("this Patchbay link cannot be used: {problem}"),
            )
            .help("ask whoever made the link for a new one")
        };
        let text = text.trim();
        if text.len() > MAX_LENGTH {
            return Err(refuse("it is too long"));
        }
        let rest = text
            .split_once("://")
            .filter(|(scheme, _)| scheme.eq_ignore_ascii_case(SCHEME))
            .map(|(_, rest)| rest)
            .ok_or_else(|| refuse("it does not start with patchbay://"))?;
        let (action, _) = rest.split_once(['/', '?']).unwrap_or((rest, ""));
        if !action.eq_ignore_ascii_case("install") {
            return Err(refuse("this Patchbay does not know what it asks for"));
        }
        // Windows and some browsers add the slash of an empty path before it.
        let (_, query) = rest
            .split_once('?')
            .ok_or_else(|| refuse("it is incomplete"))?;

        let mut id = None;
        let mut version = None;
        for pair in query.split('&') {
            let (key, value) = pair
                .split_once('=')
                .ok_or_else(|| refuse("it is damaged"))?;
            let place = match key {
                "id" => &mut id,
                "version" => &mut version,
                _ => return Err(refuse(&format!("`{}` is unknown", shorten(key)))),
            };
            if place.replace(value).is_some() {
                return Err(refuse(&format!("`{key}` appears twice")));
            }
        }
        // None of the values can contain a character that would have to be escaped.
        let id = id.ok_or_else(|| refuse("it is incomplete"))?;
        let version = version.map(parse_version).transpose();
        Ok(Self::Install {
            id: id.parse().map_err(|_| refuse("the mod id is wrong"))?,
            version: version.map_err(|_| refuse("the version is wrong"))?,
        })
    }
}

fn shorten(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(24).collect()
}

/// The entry in the Windows registry that makes `patchbay://` links open this program. It belongs
/// to the current user, so no administrator is needed.
pub mod scheme {
    use super::SCHEME;
    use patchbay_core::diagnostic::{Diagnostic, codes};
    use std::path::Path;
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW,
    };

    fn key() -> String {
        format!("Software\\Classes\\{SCHEME}")
    }

    fn command_key() -> String {
        format!("{}\\shell\\open\\command", key())
    }

    fn command(program: &Path) -> String {
        format!("\"{}\" --link \"%1\"", program.display())
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    pub fn register(program: &Path) -> Result<(), Diagnostic> {
        set(&key(), "", "URL:Patchbay")?;
        // Its presence marks the key as a link scheme.
        set(&key(), "URL Protocol", "")?;
        set(&command_key(), "", &command(program))
    }

    pub fn unregister() -> Result<(), Diagnostic> {
        let key = wide(&key());
        match unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) } {
            ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
            status => Err(failed(status)),
        }
    }

    /// Whether links open this very program, not another copy of it.
    pub fn is_registered(program: &Path) -> bool {
        get(&command_key()).is_some_and(|found| found == command(program))
    }

    fn set(key: &str, name: &str, value: &str) -> Result<(), Diagnostic> {
        let (key, name, value) = (wide(key), wide(name), wide(value));
        let status = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                REG_SZ,
                value.as_ptr().cast(),
                size_of_val(value.as_slice()) as u32,
            )
        };
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(failed(status))
        }
    }

    fn get(key: &str) -> Option<String> {
        let key = wide(key);
        let mut buffer = [0u16; 2048];
        let mut size = size_of_val(&buffer) as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                std::ptr::null(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buffer.as_mut_ptr().cast(),
                &mut size,
            )
        };
        let end = buffer.iter().position(|unit| *unit == 0)?;
        (status == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&buffer[..end]))
    }

    fn failed(status: u32) -> Diagnostic {
        Diagnostic::new(
            &codes::FILE_ACCESS,
            format!("Windows refused to change the entry for patchbay:// links (error {status})"),
        )
        .help("check whether a security program protects the Windows registry")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_read_as_windows_passes_them_on() {
        let version = |text: &str| Some(text.parse().unwrap());
        let id: ModId = "ann.skins".parse().unwrap();
        for (text, version) in [
            ("patchbay://install?id=ann.skins", None),
            (
                "patchbay://install?id=ann.skins&version=1.2.0-beta.1",
                version("1.2.0-beta.1"),
            ),
            (
                " PATCHBAY://Install/?version=1.0.0&id=ann.skins\r\n",
                version("1.0.0"),
            ),
        ] {
            assert_eq!(
                Link::parse(text).unwrap(),
                Link::Install {
                    id: id.clone(),
                    version
                }
            );
        }
    }

    #[test]
    fn everything_else_is_refused() {
        for text in [
            "",
            "https://install?id=ann.skins",
            "patchbay://",
            "patchbay://install",
            "patchbay://install?version=1.0.0",
            "patchbay://install?id=../../evil",
            "patchbay://install?id=ann.skins&version=latest",
            "patchbay://install?id=ann.skins&id=zoe.base",
            "patchbay://install?id=ann.skins&run=calc.exe",
            "patchbay://remove?id=ann.skins",
            &"patchbay://install?id=a".repeat(1000),
        ] {
            assert!(Link::parse(text).is_err(), "{text}");
        }
    }
}
