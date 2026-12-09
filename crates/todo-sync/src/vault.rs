//! The optional extra lock ("double encryption").
//!
//! Matrix already encrypts the Inbox room end to end. With the extra lock on,
//! To-Do Chat also seals its own events with a key made from a passphrase
//! that only your devices know. Even someone who gets the room keys (or the
//! server and a device backup) then sees only random text.
//!
//! - Key: Argon2id(passphrase, salt). The salt and a check value live in the
//!   room as an `app.todochat.vault` state event; the passphrase never leaves
//!   your devices.
//! - Sealing: XChaCha20-Poly1305 with a random 24-byte nonce per event.
//! - Task events become `{"v":1,"sealed":"x1:…"}`. Text messages keep a short
//!   "locked" body for other Matrix apps and carry the real text sealed.
//! - Messages sent from other Matrix apps are not sealed (those apps do not
//!   know the key). Photos are protected by Matrix encryption only.

use argon2::{Algorithm, Argon2, Params, Version};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use chacha20poly1305::aead::rand_core::RngCore;
use chacha20poly1305::aead::{Aead, AeadCore, KeyInit, OsRng};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};

/// Room state event that turns the extra lock on (or pauses it).
pub const VAULT_STATE_TYPE: &str = "app.todochat.vault";
/// Field of a text message that holds the sealed text.
pub const SEALED_KEY: &str = "app.todochat.sealed";
/// What other Matrix apps (and locked devices) show for a sealed message.
pub const LOCKED_BODY: &str = "🔒 Locked message. Open To-Do Chat to read it.";
/// Shortest passphrase we accept.
pub const MIN_PASSPHRASE: usize = 8;

const PREFIX: &str = "x1:";
const CHECK: &[u8] = b"todochat vault check v1";

/// Content of the `app.todochat.vault` state event. Holds no secret.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VaultInfo {
    pub v: u32,
    /// Base64 salt for the key.
    pub salt: String,
    /// The text `CHECK`, sealed with the key: tells a right passphrase from a wrong one.
    pub check: String,
    /// False when the lock is paused: new events are not sealed, old ones
    /// still need the key.
    #[serde(default = "yes")]
    pub on: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    #[error("the passphrase needs at least {MIN_PASSPHRASE} characters")]
    TooShort,
    #[error("wrong passphrase")]
    WrongPassphrase,
    #[error("key error: {0}")]
    Key(String),
}

/// A key made from the passphrase. Keep it on the device only.
#[derive(Clone)]
pub struct Vault {
    key: [u8; 32],
}

impl std::fmt::Debug for Vault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Vault(…)")
    }
}

impl Vault {
    /// Makes the key. Slow on purpose (about a quarter second), so guessing
    /// passphrases is slow too.
    pub fn derive(passphrase: &str, salt: &[u8]) -> Result<Self, VaultError> {
        if passphrase.chars().count() < MIN_PASSPHRASE {
            return Err(VaultError::TooShort);
        }
        let params = Params::new(19 * 1024, 2, 1, Some(32)).map_err(|e| VaultError::Key(e.to_string()))?;
        let mut key = [0u8; 32];
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(passphrase.as_bytes(), salt, &mut key)
            .map_err(|e| VaultError::Key(e.to_string()))?;
        Ok(Vault { key })
    }

    /// Turns the lock on for the first time: a new salt and check value.
    pub fn create(passphrase: &str) -> Result<(Self, VaultInfo), VaultError> {
        let mut salt = [0u8; 16];
        OsRng.fill_bytes(&mut salt);
        let vault = Self::derive(passphrase, &salt)?;
        let info = VaultInfo { v: 1, salt: B64.encode(salt), check: vault.seal(CHECK), on: true };
        Ok((vault, info))
    }

    /// Unlocks with the passphrase, checking it against the room's check value.
    pub fn unlock(passphrase: &str, info: &VaultInfo) -> Result<Self, VaultError> {
        let salt = B64.decode(&info.salt).map_err(|e| VaultError::Key(e.to_string()))?;
        let vault = Self::derive(passphrase, &salt)?;
        if vault.matches(info) {
            Ok(vault)
        } else {
            Err(VaultError::WrongPassphrase)
        }
    }

    /// True if this key belongs to the room's lock.
    pub fn matches(&self, info: &VaultInfo) -> bool {
        self.open(&info.check).as_deref() == Some(CHECK)
    }

    /// The saved form of the key (for the device's own key file).
    pub fn to_bytes(&self) -> [u8; 32] {
        self.key
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        Some(Vault { key: bytes.try_into().ok()? })
    }

    pub fn seal(&self, plain: &[u8]) -> String {
        let cipher = XChaCha20Poly1305::new((&self.key).into());
        let nonce = XChaCha20Poly1305::generate_nonce(&mut OsRng);
        let mut out = nonce.to_vec();
        out.extend(cipher.encrypt(&nonce, plain).expect("encrypting in memory cannot fail"));
        format!("{PREFIX}{}", B64.encode(out))
    }

    /// The plain bytes, or `None` for a wrong key or damaged text.
    pub fn open(&self, sealed: &str) -> Option<Vec<u8>> {
        let raw = B64.decode(sealed.strip_prefix(PREFIX)?).ok()?;
        if raw.len() < 24 {
            return None;
        }
        let (nonce, ct) = raw.split_at(24);
        XChaCha20Poly1305::new((&self.key).into()).decrypt(XNonce::from_slice(nonce), ct).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_and_open() {
        let (v, info) = Vault::create("correct horse battery").unwrap();
        let s = v.seal(b"buy eggs");
        assert!(s.starts_with("x1:"));
        assert!(!s.contains("eggs"));
        assert_eq!(v.open(&s).unwrap(), b"buy eggs");
        assert_ne!(v.seal(b"buy eggs"), s, "a new nonce every time");
        assert!(v.matches(&info));
    }

    #[test]
    fn wrong_passphrase_and_tampering() {
        let (v, info) = Vault::create("correct horse battery").unwrap();
        assert!(matches!(Vault::unlock("wrong horse battery", &info), Err(VaultError::WrongPassphrase)));
        let again = Vault::unlock("correct horse battery", &info).unwrap();
        assert_eq!(again.to_bytes(), v.to_bytes());
        let mut s = v.seal(b"secret");
        s.pop();
        s.push(if s.ends_with('A') { 'B' } else { 'A' });
        assert!(v.open(&s).is_none());
        assert!(matches!(Vault::create("short"), Err(VaultError::TooShort)));
    }
}
