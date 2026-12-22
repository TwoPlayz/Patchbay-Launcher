//! Ed25519 keys and signatures, all written as hexadecimal text.

use crate::diagnostic::{Diagnostic, codes};
use crate::files::{from_hex, hex};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use std::fmt;
use std::str::FromStr;

/// Built into the launcher, or given for a registry of your own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicKey(VerifyingKey);

impl PublicKey {
    /// `signature` is the text of a `.sig` file.
    pub(super) fn verifies(&self, content: &[u8], signature: &str) -> bool {
        from_hex::<64>(signature.trim())
            .map(|bytes| Signature::from_bytes(&bytes))
            .is_some_and(|signature| self.0.verify_strict(content, &signature).is_ok())
    }
}

impl FromStr for PublicKey {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        from_hex::<32>(text.trim())
            .and_then(|bytes| VerifyingKey::from_bytes(&bytes).ok())
            .filter(|key| !key.is_weak())
            .map(Self)
            .ok_or_else(|| "a registry key has 64 hexadecimal digits".to_owned())
    }
}

impl fmt::Display for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hex(self.0.as_bytes()))
    }
}

/// Whoever has it can publish mods to every user of the registry.
pub struct SecretKey(SigningKey);

impl SecretKey {
    pub fn generate() -> Result<Self, Diagnostic> {
        let mut seed = [0; 32];
        getrandom::fill(&mut seed).map_err(|error| {
            Diagnostic::new(
                &codes::FILE_ACCESS,
                format!("the system gives no random numbers: {error}"),
            )
        })?;
        Ok(Self(SigningKey::from_bytes(&seed)))
    }

    pub fn public(&self) -> PublicKey {
        PublicKey(self.0.verifying_key())
    }

    /// For storing it in a safe place.
    pub fn to_hex(&self) -> String {
        hex(self.0.as_bytes())
    }

    pub(super) fn sign(&self, content: &[u8]) -> String {
        hex(&self.0.sign(content).to_bytes())
    }
}

impl FromStr for SecretKey {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        from_hex::<32>(text.trim())
            .map(|seed| Self(SigningKey::from_bytes(&seed)))
            .ok_or_else(|| "a secret key has 64 hexadecimal digits".to_owned())
    }
}

/// Keys end up in logs through debug output, so there is none.
impl fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SecretKey(for {})", self.public())
    }
}
