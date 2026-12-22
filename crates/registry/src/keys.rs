//! The file with the secret key.

use crate::refused;
use patchbay_core::diagnostic::Diagnostic;
use patchbay_core::files;
use patchbay_core::registry::{PublicKey, SecretKey};
use std::fs::File;
use std::io::Write;
use std::path::Path;

const WARNING: &str = "\
# SECRET KEY OF A PATCHBAY REGISTRY
# Whoever has this file can publish mods to everybody who uses the registry.
# Never put it into a Git repository, a chat or an e-mail. Keep one copy offline.
# If it was seen by anybody else, make a new one and tell your users at once.
";

/// Makes a new key pair. An existing file is never replaced, because that would lock everybody out
/// who knows its public key.
pub fn create_key(path: &Path) -> Result<PublicKey, Diagnostic> {
    let key = SecretKey::generate()?;
    let fail = |error: std::io::Error| files::access_error("write", path, &error);
    let mut file = File::create_new(path).map_err(|error| match error.kind() {
        std::io::ErrorKind::AlreadyExists => refused(format!(
            "{} exists already and was not changed",
            path.display()
        ))
        .help("choose another name, or delete the file if you are sure that nobody uses this key"),
        _ => fail(error),
    })?;
    file.write_all(format!("{WARNING}{}\n", key.to_hex()).as_bytes())
        .map_err(fail)?;
    Ok(key.public())
}

pub fn read_key(path: &Path) -> Result<SecretKey, Diagnostic> {
    parse_key(&String::from_utf8_lossy(&files::read(path)?))
}

/// The text of a key file, or only the digits, as in a secret of GitHub.
pub fn parse_key(text: &str) -> Result<SecretKey, Diagnostic> {
    let digits: String = text
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect();
    digits.parse().map_err(refused)
}
