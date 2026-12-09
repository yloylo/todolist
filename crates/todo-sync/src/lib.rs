//! Matrix sync for To-Do Chat.
//!
//! One Matrix account, one private end-to-end encrypted room called "Inbox".
//! Your Mac and your phone log in to the same account as two devices.
//!
//! - Chat messages are normal `m.room.message` events (text or image).
//! - Board changes are `app.todochat.task` events (see `todo_core::event`).
//! - The room carries an `app.todochat.inbox` state event, so every device
//!   finds the same room.
//!
//! The device that sends a message is the device that parses it, so a task
//! is never created twice. See [`Inbox::send_text`].

mod parse;
pub mod vault;
pub mod cache;
pub mod timeline;

pub use parse::{parse_timeline_event, parse_timeline_event_with, InboxEvent, MessageEvent, TaskEvent, FROM_APP_KEY};
pub use vault::{Vault, VaultError, VaultInfo, VAULT_STATE_TYPE};
pub use timeline::{Change, ChatMessage, Reply, Timeline};

use std::path::{Path, PathBuf};
use std::sync::Arc;

use matrix_sdk::authentication::matrix::MatrixSession;
use matrix_sdk::config::SyncSettings;
use matrix_sdk::room::MessagesOptions;
use matrix_sdk::ruma::api::client::room::create_room::v3::{Request as CreateRoomRequest, RoomPreset};
use matrix_sdk::ruma::events::room::message::{RoomMessageEventContent, TextMessageEventContent};
use matrix_sdk::ruma::events::{AnyInitialStateEvent, AnySyncTimelineEvent, StateEventType};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::OwnedEventId;
use matrix_sdk::store::RoomLoadSettings;
use matrix_sdk::{attachment::AttachmentConfig, Client, Room};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;
use todo_core::{TaskEventContent, TaskOp, INBOX_STATE_TYPE, TASK_EVENT_TYPE};

pub use matrix_sdk;

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error(transparent)]
    Matrix(#[from] matrix_sdk::Error),
    #[error(transparent)]
    Http(#[from] matrix_sdk::HttpError),
    #[error(transparent)]
    Build(#[from] matrix_sdk::ClientBuildError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Other(String),
}

pub type Result<T, E = SyncError> = std::result::Result<T, E>;

/// What we save on disk to log in again without a password.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedSession {
    homeserver: String,
    session: MatrixSession,
}

/// A logged-in device.
#[derive(Clone)]
pub struct Inbox {
    client: Client,
    data_dir: PathBuf,
    events: broadcast::Sender<InboxEvent>,
    room: Arc<tokio::sync::OnceCell<Room>>,
    online: Arc<tokio::sync::watch::Sender<bool>>,
    listening: Arc<std::sync::atomic::AtomicBool>,
    create_room: bool,
    /// The extra lock: the key, and whether new events are sealed with it.
    vault: Arc<std::sync::RwLock<Option<(Vault, bool)>>>,
}

/// On Android the default certificate check asks the Java side, which this
/// app does not set up, and the app crashes. So check servers against the
/// Mozilla root list built into the app instead.
#[cfg(target_os = "android")]
fn android_http_client() -> Result<reqwest::Client> {
    let roots = webpki_root_certs::TLS_SERVER_ROOT_CERTS
        .iter()
        .filter_map(|c| reqwest::Certificate::from_der(c.as_ref()).ok());
    Ok(reqwest::Client::builder()
        .tls_certs_only(roots)
        .connect_timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| std::io::Error::other(e.to_string()))?)
}

impl Inbox {
    fn session_file(data_dir: &Path) -> PathBuf {
        data_dir.join("session.json")
    }

    /// `known_url`: the homeserver URL saved at login. Then no network is
    /// needed to open the client, so the app starts offline too. Without it
    /// the server name is looked up (needs the network).
    async fn build_client(homeserver: &str, data_dir: &Path, known_url: bool) -> Result<Client> {
        std::fs::create_dir_all(data_dir)?;
        let builder = Client::builder();
        let builder = if known_url { builder.homeserver_url(homeserver) } else { builder.server_name_or_homeserver_url(homeserver) };
        let builder = builder.sqlite_store(data_dir.join("store"), None);
        #[cfg(target_os = "android")]
        let builder = builder.http_client(android_http_client()?);
        Ok(builder.build().await?)
    }

    fn wrap(client: Client, data_dir: &Path) -> Self {
        let (events, _) = broadcast::channel(256);
        let (online, _) = tokio::sync::watch::channel(false);
        Inbox {
            client,
            data_dir: data_dir.to_path_buf(),
            events,
            room: Arc::new(tokio::sync::OnceCell::new()),
            online: Arc::new(online),
            listening: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            create_room: true,
            vault: Arc::new(std::sync::RwLock::new(None)),
        }
    }

    /// Logs in with a password and saves the session in `data_dir`.
    ///
    /// `device_name` is what other devices see, for example "Mac" or "Pixel".
    pub async fn login(homeserver: &str, user: &str, password: &str, device_name: &str, data_dir: &Path) -> Result<Self> {
        // A new login is a new device. Keys left from an earlier device (for
        // example after a crash) would not match it, so start clean.
        let _ = std::fs::remove_file(Self::session_file(data_dir));
        let _ = std::fs::remove_dir_all(data_dir.join("store"));
        let client = Self::build_client(homeserver, data_dir, false).await?;
        client.matrix_auth().login_username(user, password).initial_device_display_name(device_name).send().await?;
        let session = client.matrix_auth().session().ok_or_else(|| SyncError::Other("no session after login".into()))?;
        let saved = SavedSession { homeserver: client.homeserver().to_string(), session };
        std::fs::write(Self::session_file(data_dir), serde_json::to_vec(&saved)?)?;
        Ok(Self::wrap(client, data_dir))
    }

    /// Logs in again from the saved session. `None` if there is no saved session.
    pub async fn restore(data_dir: &Path) -> Result<Option<Self>> {
        let file = Self::session_file(data_dir);
        if !file.exists() {
            return Ok(None);
        }
        let saved: SavedSession = serde_json::from_slice(&std::fs::read(file)?)?;
        let client = Self::build_client(&saved.homeserver, data_dir, true).await?;
        client.matrix_auth().restore_session(saved.session, RoomLoadSettings::default()).await?;
        Ok(Some(Self::wrap(client, data_dir)))
    }

    /// Logs out this device and deletes local data.
    pub async fn logout(self) -> Result<()> {
        self.client.logout().await?;
        let _ = std::fs::remove_dir_all(&self.data_dir);
        Ok(())
    }

    pub fn client(&self) -> &Client {
        &self.client
    }

    pub fn user_id(&self) -> String {
        self.client.user_id().map(|u| u.to_string()).unwrap_or_default()
    }

    /// A stream of new events in the Inbox room. Subscribe before [`Inbox::run`].
    pub fn subscribe(&self) -> broadcast::Receiver<InboxEvent> {
        self.events.subscribe()
    }

    /// For a bot account: never make a room, only use the one it was invited to.
    pub fn without_room_creation(mut self) -> Self {
        self.create_room = false;
        self
    }

    /// Accepts all pending room invites. Used by the agents' bot account.
    pub async fn join_invites(&self) -> Result<usize> {
        let mut n = 0;
        for room in self.client.invited_rooms() {
            room.join().await?;
            n += 1;
        }
        if n > 0 {
            self.sync_once().await?;
        }
        Ok(n)
    }

    /// Uses this key for the extra lock. `seal` says whether new events are
    /// sealed (false while the lock is paused; old events still open).
    pub fn set_vault(&self, vault: Option<Vault>, seal: bool) {
        *self.vault.write().unwrap() = vault.map(|v| (v, seal));
    }

    fn vault_key(&self) -> Option<Vault> {
        self.vault.read().unwrap().as_ref().map(|(v, _)| v.clone())
    }

    fn sealing(&self) -> Option<Vault> {
        self.vault.read().unwrap().as_ref().filter(|(_, seal)| *seal).map(|(v, _)| v.clone())
    }

    /// The room's extra-lock settings, if the lock was ever turned on.
    pub async fn vault_info(&self) -> Result<Option<VaultInfo>> {
        let room = self.room().await?;
        let Some(raw) = room.get_state_event(StateEventType::from(VAULT_STATE_TYPE), "").await? else {
            return Ok(None);
        };
        let json = match raw {
            matrix_sdk::deserialized_responses::RawAnySyncOrStrippedState::Sync(r) => r.deserialize_as::<serde_json::Value>()?,
            matrix_sdk::deserialized_responses::RawAnySyncOrStrippedState::Stripped(r) => r.deserialize_as::<serde_json::Value>()?,
        };
        Ok(json.get("content").and_then(|c| serde_json::from_value(c.clone()).ok()))
    }

    /// Saves the extra-lock settings in the room (salt and check only, no secret).
    pub async fn set_vault_info(&self, info: &VaultInfo) -> Result<()> {
        let room = self.room().await?;
        room.send_state_event_raw(VAULT_STATE_TYPE, "", serde_json::to_value(info)?).await?;
        Ok(())
    }

    /// Finds the Inbox room, or makes it on first use.
    ///
    /// Call after at least one sync (see [`Inbox::sync_once`]) so known rooms are loaded.
    pub async fn room(&self) -> Result<Room> {
        self.room
            .get_or_try_init(|| async {
                for room in self.client.joined_rooms() {
                    if room.get_state_event(StateEventType::from(INBOX_STATE_TYPE), "").await?.is_some() {
                        return Ok(room);
                    }
                }
                if !self.create_room {
                    return Err(SyncError::Other("no Inbox room yet: invite this account to your Inbox room".into()));
                }
                self.create_room().await
            })
            .await
            .cloned()
    }

    async fn create_room(&self) -> Result<Room> {
        let mut req = CreateRoomRequest::new();
        req.name = Some("Inbox".to_owned());
        req.preset = Some(RoomPreset::PrivateChat);
        let encryption = serde_json::json!({
            "type": "m.room.encryption", "state_key": "",
            "content": { "algorithm": "m.megolm.v1.aes-sha2" }
        });
        let marker = serde_json::json!({
            "type": INBOX_STATE_TYPE, "state_key": "",
            "content": { "v": todo_core::event::SCHEMA_VERSION }
        });
        req.initial_state = vec![raw_state(&encryption)?, raw_state(&marker)?];
        Ok(self.client.create_room(req).await?)
    }

    /// One sync. Use it at start-up before [`Inbox::room`].
    pub async fn sync_once(&self) -> Result<()> {
        self.client.sync_once(SyncSettings::default()).await?;
        Ok(())
    }

    /// True while sync works. Changes when the network drops or comes back.
    pub fn online(&self) -> tokio::sync::watch::Receiver<bool> {
        self.online.subscribe()
    }

    /// Syncs forever and sends Inbox events to subscribers. Retries with a
    /// growing pause (up to one minute) when the network is down.
    ///
    /// On a phone, run this only while the app is in the foreground. In the
    /// background a push notification wakes the app instead (no open socket).
    pub async fn run(&self) -> Result<()> {
        let room_id = self.room().await?.room_id().to_owned();
        if !self.listening.swap(true, std::sync::atomic::Ordering::SeqCst) {
            let tx = self.events.clone();
            let me = self.user_id();
            let vault = self.vault.clone();
            self.client.add_event_handler(move |ev: Raw<AnySyncTimelineEvent>, room: Room| {
                let tx = tx.clone();
                let me = me.clone();
                let key = vault.read().unwrap().as_ref().map(|(v, _)| v.clone());
                let room_id = room_id.clone();
                async move {
                    if room.room_id() != room_id {
                        return;
                    }
                    if let Ok(json) = ev.deserialize_as::<serde_json::Value>() {
                        if let Some(e) = parse_timeline_event_with(&json, &me, key.as_ref()) {
                            let _ = tx.send(e);
                        }
                    }
                }
            });
        }
        let mut pause = std::time::Duration::from_secs(1);
        loop {
            let online = self.online.clone();
            let result = self
                .client
                .sync_with_callback(SyncSettings::default(), move |_| {
                    let online = online.clone();
                    async move {
                        online.send_if_modified(|v| !std::mem::replace(v, true));
                        matrix_sdk::LoopCtrl::Continue
                    }
                })
                .await;
            let was_online = *self.online.borrow();
            self.online.send_if_modified(|v| std::mem::replace(v, false));
            if was_online {
                pause = std::time::Duration::from_secs(1);
            }
            if let Err(e) = result {
                tracing::warn!("sync failed, retrying in {pause:?}: {e}");
            }
            tokio::time::sleep(pause).await;
            pause = (pause * 2).min(std::time::Duration::from_secs(60));
        }
    }

    /// Reads the whole room history, oldest first. Used to rebuild the board.
    pub async fn history(&self, max_events: usize) -> Result<Vec<InboxEvent>> {
        let room = self.room().await?;
        let me = self.user_id();
        let key = self.vault_key();
        let mut out = Vec::new();
        let mut from: Option<String> = None;
        loop {
            let mut opts = MessagesOptions::backward();
            opts.from = from.clone();
            let page = room.messages(opts).await?;
            for ev in &page.chunk {
                if let Ok(json) = ev.raw().deserialize_as::<serde_json::Value>() {
                    if let Some(e) = parse_timeline_event_with(&json, &me, key.as_ref()) {
                        out.push(e);
                    }
                }
            }
            match page.end {
                Some(end) if !page.chunk.is_empty() && out.len() < max_events => from = Some(end),
                _ => break,
            }
        }
        out.reverse();
        Ok(out)
    }

    /// Like [`Inbox::history`], but stops at the first event in `known`
    /// (for example from the local copy) and returns only the newer ones.
    pub async fn history_since(&self, known: &std::collections::HashSet<String>, max_events: usize) -> Result<Vec<InboxEvent>> {
        let room = self.room().await?;
        let me = self.user_id();
        let key = self.vault_key();
        let mut out = Vec::new();
        let mut from: Option<String> = None;
        'pages: loop {
            let mut opts = MessagesOptions::backward();
            opts.from = from.clone();
            let page = room.messages(opts).await?;
            for ev in &page.chunk {
                if let Ok(json) = ev.raw().deserialize_as::<serde_json::Value>() {
                    if json.get("event_id").and_then(|v| v.as_str()).is_some_and(|id| known.contains(id)) {
                        break 'pages;
                    }
                    if let Some(e) = parse_timeline_event_with(&json, &me, key.as_ref()) {
                        out.push(e);
                    }
                }
            }
            match page.end {
                Some(end) if !page.chunk.is_empty() && out.len() < max_events => from = Some(end),
                _ => break,
            }
        }
        out.reverse();
        Ok(out)
    }

    /// Sends a chat message. Returns its event id; the caller then parses the
    /// text and sends the task events with [`Inbox::send_ops`].
    pub async fn send_text(&self, text: &str) -> Result<OwnedEventId> {
        let room = self.room().await?;
        // A normal text message, plus a mark that says "To-Do Chat already
        // made the tasks for this one". Other Matrix apps show it as usual.
        let mut content = match self.sealing() {
            // Extra lock on: other apps see only a "locked" line.
            Some(v) => {
                let mut c = serde_json::to_value(RoomMessageEventContent::text_plain(vault::LOCKED_BODY))?;
                c[vault::SEALED_KEY] = serde_json::Value::String(v.seal(text.as_bytes()));
                c
            }
            None => serde_json::to_value(RoomMessageEventContent::text_plain(text))?,
        };
        content[parse::FROM_APP_KEY] = serde_json::Value::Bool(true);
        let res = room.send_raw("m.room.message", content).await?;
        Ok(res.response.event_id)
    }

    /// Sends a photo (with optional text). Returns the event and the image
    /// reference to put on task cards.
    pub async fn send_image(
        &self,
        filename: &str,
        mime: &str,
        data: Vec<u8>,
        caption: Option<&str>,
    ) -> Result<(OwnedEventId, Option<todo_core::ImageRef>)> {
        let room = self.room().await?;
        let mime: mime::Mime = mime.parse().map_err(|_| SyncError::Other(format!("bad mime type {mime}")))?;
        let config = AttachmentConfig::new().caption(caption.map(TextMessageEventContent::plain));
        let res = room.send_attachment(filename, &mime, data, config).await?;
        // Read the sent event back to get the (encrypted) media reference.
        let ev = room.event(&res.event_id, None).await?;
        let json = ev.raw().deserialize_as::<serde_json::Value>()?;
        let image = match parse_timeline_event(&json, &self.user_id()) {
            Some(InboxEvent::Message(m)) => m.image,
            _ => None,
        };
        Ok((res.event_id, image))
    }

    /// Sends board operations, one event each, in order.
    pub async fn send_ops(&self, ops: impl IntoIterator<Item = TaskOp>) -> Result<Vec<OwnedEventId>> {
        let room = self.room().await?;
        let mut ids = Vec::new();
        let seal = self.sealing();
        for op in ops {
            let mut content = TaskEventContent::new(op).to_json();
            if let Some(v) = &seal {
                let plain = serde_json::to_vec(&content)?;
                content = serde_json::json!({ "v": todo_core::event::SCHEMA_VERSION, "sealed": v.seal(&plain) });
            }
            let res = room.send_raw(TASK_EVENT_TYPE, content).await?;
            ids.push(res.response.event_id);
        }
        Ok(ids)
    }

    /// Downloads (and decrypts) an image for a task card.
    pub async fn download_image(&self, image: &todo_core::ImageRef) -> Result<Vec<u8>> {
        use matrix_sdk::media::{MediaFormat, MediaRequestParameters};
        use matrix_sdk::ruma::events::room::MediaSource;
        let source: MediaSource = match &image.encrypted_file {
            Some(file) => MediaSource::Encrypted(Box::new(serde_json::from_value(file.clone())?)),
            None => MediaSource::Plain(image.mxc.clone().into()),
        };
        let req = MediaRequestParameters { source, format: MediaFormat::File };
        Ok(self.client.media().get_media_content(&req, true).await?)
    }
}

fn raw_state(v: &serde_json::Value) -> Result<Raw<AnyInitialStateEvent>> {
    Ok(Raw::from_json(serde_json::value::to_raw_value(v)?))
}
