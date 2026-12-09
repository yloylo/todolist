//! A local copy of the Inbox, so the app opens at once with your messages
//! and board, then downloads only what is new.
//!
//! With the extra lock key on this device, the file is sealed with that key
//! (the same XChaCha20-Poly1305 as the room events). Without it, the file is
//! plain JSON, like the Matrix SDK's own local store. Either way it is only
//! readable by this user (mode 0600 on Unix).

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::parse::InboxEvent;
use crate::vault::Vault;

const VERSION: u32 = 1;
const SEALED_PREFIX: &[u8] = b"sealed:";

#[derive(Serialize, Deserialize)]
struct CacheFile {
    v: u32,
    /// The Matrix user this copy belongs to.
    user: String,
    events: Vec<InboxEvent>,
}

/// Saves the events. Sealed with `vault` when given.
pub fn save(path: &Path, user: &str, events: &[InboxEvent], vault: Option<&Vault>) -> std::io::Result<()> {
    let json = serde_json::to_vec(&CacheFile { v: VERSION, user: user.to_string(), events: events.to_vec() })?;
    let bytes = match vault {
        Some(v) => [SEALED_PREFIX, v.seal(&json).as_bytes()].concat(),
        None => json,
    };
    // Write to a new file, then swap it in, so a crash never leaves half a file.
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, path)
}

/// Loads the events for `user`. `None` if there is no copy, it is for
/// another account, or it is sealed and `vault` is missing or wrong.
pub fn load(path: &Path, user: &str, vault: Option<&Vault>) -> Option<Vec<InboxEvent>> {
    let bytes = std::fs::read(path).ok()?;
    let json = match bytes.strip_prefix(SEALED_PREFIX) {
        Some(sealed) => vault?.open(std::str::from_utf8(sealed).ok()?)?,
        None => bytes,
    };
    let file: CacheFile = serde_json::from_slice(&json).ok()?;
    (file.v == VERSION && file.user == user).then_some(file.events)
}

/// True if the copy on disk is sealed.
pub fn is_sealed(path: &Path) -> bool {
    std::fs::read(path).map(|b| b.starts_with(SEALED_PREFIX)).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::MessageEvent;

    fn msg(id: &str) -> InboxEvent {
        InboxEvent::Message(MessageEvent {
            event_id: id.into(),
            sender: "@me:x".into(),
            own: true,
            body: "buy milk".into(),
            image: None,
            ts: 1,
            from_app: true,
        })
    }

    #[test]
    fn plain_and_sealed_copies_round_trip() {
        let dir = std::env::temp_dir().join(format!("todochat-cache-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("inbox.cache");
        let events = vec![msg("$a"), msg("$b")];

        save(&path, "@me:x", &events, None).unwrap();
        assert_eq!(load(&path, "@me:x", None).unwrap(), events);
        assert!(load(&path, "@other:x", None).is_none());

        let (v, _) = Vault::create("correct horse battery").unwrap();
        save(&path, "@me:x", &events, Some(&v)).unwrap();
        assert!(is_sealed(&path));
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(!raw.contains("buy milk"));
        assert!(load(&path, "@me:x", None).is_none());
        assert_eq!(load(&path, "@me:x", Some(&v)).unwrap(), events);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
