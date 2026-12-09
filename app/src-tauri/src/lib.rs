#![recursion_limit = "256"]
//! The To-Do Chat app (macOS, Android, and Linux/Windows for free).
//!
//! The UI in `app/ui` talks to these commands. All real work lives in the
//! shared crates: `todo-core` (board + parser), `todo-sync` (Matrix) and
//! `todo-llm` (optional on-device model).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use todo_core::{plan, Column, ImageRef, Kind, Place, LiteParser, MessageParser, Origin, ParseOutput, PlanContext, PlanNote, Style, Task, TaskOp, TaskPatch};
use todo_sync::{Change, ChatMessage, Inbox, InboxEvent, MessageEvent, Timeline, Vault, VaultError};

type Parser = Arc<dyn MessageParser + Send + Sync>;
type CmdResult<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Prefs {
    smart: bool,
    /// Do not turn messages from other Matrix apps into tasks on this device.
    skip_external: bool,
    /// Messages from other apps older than this (ms) are left alone, so old
    /// history is not parsed again. Set the first time this version runs.
    external_since: Option<u64>,
    /// How task titles look: emojis, tidy titles, custom rules.
    style: Style,
}

struct AppState {
    data_dir: PathBuf,
    inbox: tokio::sync::RwLock<Option<Inbox>>,
    timeline: Arc<Mutex<Timeline>>,
    prefs: Mutex<Prefs>,
    #[cfg_attr(not(feature = "smart"), allow(dead_code))]
    smart_parser: OnceLock<Parser>,
    /// Board moves wait here a moment so a burst of drags is one send.
    outbox: Mutex<Outbox>,
    local_seq: AtomicU64,
    /// Messages from other apps this device is waiting to handle.
    pending_external: Mutex<std::collections::HashSet<String>>,
    /// The extra lock, as this device sees it.
    vault: Mutex<VaultState>,
    restore_error: Mutex<Option<String>>,
    /// Every Inbox event the timeline was built from, in order. Saved to
    /// disk as the local copy, so the next start is instant.
    log: Mutex<Vec<InboxEvent>>,
    log_dirty: AtomicBool,
    last_crash: Mutex<Option<String>>,
}

/// The optional extra lock ("double encryption") on this device.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum VaultState {
    /// Never turned on: Matrix encryption only.
    #[default]
    Off,
    /// On, and this device has the key.
    On,
    /// Paused: new events are not sealed; old ones still open with the key.
    Paused,
    /// On in the room, but this device needs the passphrase.
    Locked,
}

/// Ops that are applied on screen already and wait to go to Matrix.
/// Each key (a task's spot, a task's column, a view layout) keeps only its
/// latest op, so dragging a card 10 times sends it once.
#[derive(Default)]
struct Outbox {
    ops: Vec<(String, TaskOp)>,
    first: Option<Instant>,
    generation: u64,
}

/// Send after this much quiet time...
const OUTBOX_QUIET: Duration = Duration::from_millis(1500);
/// ...but never hold changes longer than this.
const OUTBOX_MAX_WAIT: Duration = Duration::from_secs(5);

impl Outbox {
    fn put(&mut self, key: String, op: TaskOp) {
        if let Some(slot) = self.ops.iter_mut().find(|(k, _)| *k == key) {
            // Two spot/progress updates for one task merge, newest wins per field.
            if let (TaskOp::Update { patch: old, .. }, TaskOp::Update { id, patch: new }) = (&slot.1, &op) {
                let mut patch = new.clone();
                patch.place = patch.place.or_else(|| old.place.clone());
                patch.progress = patch.progress.or(old.progress);
                slot.1 = TaskOp::Update { id: id.clone(), patch };
            } else {
                slot.1 = op;
            }
        } else {
            self.ops.push((key, op));
        }
        self.first.get_or_insert_with(Instant::now);
        self.generation += 1;
    }
}

impl AppState {
    fn prefs_file(&self) -> PathBuf {
        self.data_dir.join("prefs.json")
    }

    /// The extra-lock key, saved on this device only.
    fn cache_file(&self) -> PathBuf {
        self.data_dir.join("matrix").join("inbox.cache")
    }

    /// The extra-lock key saved on this device, if any.
    fn saved_vault_key(&self) -> Option<Vault> {
        std::fs::read(self.vault_file()).ok().and_then(|b| Vault::from_bytes(&b))
    }

    /// Writes the local copy: sealed with the extra-lock key when this device has it.
    fn save_cache(&self, user: &str) {
        if user.is_empty() {
            return;
        }
        self.log_dirty.store(false, Ordering::SeqCst);
        let events = self.log.lock().unwrap().clone();
        let key = self.saved_vault_key();
        if let Err(e) = todo_sync::cache::save(&self.cache_file(), user, &events, key.as_ref()) {
            tracing::warn!("could not save the local copy: {e}");
        }
    }

    /// Opens the local copy into the timeline. True if there was one.
    fn load_cache(&self, user: &str) -> bool {
        let Some(events) = todo_sync::cache::load(&self.cache_file(), user, self.saved_vault_key().as_ref()) else {
            return false;
        };
        let mut tl = Timeline::new();
        for ev in &events {
            tl.apply(ev);
        }
        *self.timeline.lock().unwrap() = tl;
        *self.log.lock().unwrap() = events;
        true
    }

    fn vault_file(&self) -> PathBuf {
        self.data_dir.join("vault.key")
    }

    fn save_vault_key(&self, v: &Vault) -> CmdResult<()> {
        let path = self.vault_file();
        std::fs::write(&path, v.to_bytes()).map_err(err)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).map_err(err)?;
        }
        Ok(())
    }

    fn model_file(&self) -> PathBuf {
        self.data_dir.join("models").join("model.gguf")
    }

    async fn inbox(&self) -> CmdResult<Inbox> {
        self.inbox.read().await.clone().ok_or_else(|| "Not logged in".to_string())
    }

    /// The smart parser if it is on, built in, and the model is downloaded.
    /// Otherwise the lite rules. The model itself loads only while parsing.
    fn parser(&self) -> Parser {
        let smart = self.prefs.lock().unwrap().smart;
        if smart && cfg!(feature = "smart") && self.model_file().exists() {
            #[cfg(feature = "smart")]
            {
                let path = self.model_file();
                return self
                    .smart_parser
                    .get_or_init(|| {
                        let loader = todo_llm::llama::LlamaLoader::new(path);
                        let model = todo_llm::LazyModel::new(loader, std::time::Duration::from_secs(30));
                        Arc::new(todo_llm::LlmParser::new(model))
                    })
                    .clone();
            }
        }
        Arc::new(LiteParser)
    }

    fn save_prefs(&self, prefs: &Prefs) -> CmdResult<()> {
        std::fs::create_dir_all(&self.data_dir).map_err(err)?;
        std::fs::write(self.prefs_file(), serde_json::to_vec(prefs).map_err(err)?).map_err(err)
    }

    /// Parses on a worker thread with the user's title style.
    async fn parse(&self, text: String) -> CmdResult<ParseOutput> {
        let parser = self.parser();
        let style = self.prefs.lock().unwrap().style.clone();
        let now = chrono::Local::now().naive_local();
        tauri::async_runtime::spawn_blocking(move || parser.parse_styled(&text, now, &style)).await.map_err(err)
    }

    fn status(&self, inbox: Option<&Inbox>) -> Status {
        let prefs = self.prefs.lock().unwrap().clone();
        Status {
            logged_in: inbox.is_some(),
            user: inbox.map(|i| i.user_id()),
            device: inbox.and_then(|i| i.client().device_id().map(|d| format!("{} ({d})", device_name()))),
            smart: Smart { enabled: prefs.smart, available: cfg!(feature = "smart") && self.model_file().exists(), built_in: cfg!(feature = "smart") },
            style: prefs.style,
            external: !prefs.skip_external,
            vault: *self.vault.lock().unwrap(),
            restore_error: if inbox.is_none() { self.restore_error.lock().unwrap().clone() } else { None },
            last_crash: self.last_crash.lock().unwrap().take(),
        }
    }
}

#[derive(Serialize)]
struct Smart {
    enabled: bool,
    available: bool,
    built_in: bool,
}

#[derive(Serialize)]
struct Status {
    vault: VaultState,
    /// Why the saved login could not be opened, if it failed at start.
    restore_error: Option<String>,
    /// The last crash, shown once after the app starts again.
    last_crash: Option<String>,
    /// Turn messages from other Matrix apps into tasks on this device.
    external: bool,
    logged_in: bool,
    user: Option<String>,
    device: Option<String>,
    smart: Smart,
    style: Style,
}

/// Tells the UI which real event id a message it showed early now has.
#[derive(Clone, Serialize)]
struct ChatAck {
    local_id: String,
    id: String,
}

#[derive(Serialize)]
struct LoadResult {
    messages: Vec<ChatMessage>,
    tasks: Vec<Task>,
    layouts: std::collections::BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Serialize)]
struct Completed {
    id: String,
    title: String,
}

#[derive(Clone, Serialize)]
struct SyncState {
    online: bool,
}

fn device_name() -> &'static str {
    match std::env::consts::OS {
        "macos" => "Mac",
        "android" => "Android phone",
        "ios" => "iPhone",
        "windows" => "Windows PC",
        _ => "Linux PC",
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Sends UI updates. The board goes before "completed" so the animation
/// plays on the new layout.
fn emit_changes(app: &AppHandle, timeline: &Mutex<Timeline>, changes: Vec<Change>) {
    let mut board = false;
    let mut completed = Vec::new();
    for c in changes {
        match c {
            Change::Message(m) => {
                let _ = app.emit("chat", m);
            }
            Change::Board => board = true,
            Change::Completed { id, title } => completed.push(Completed { id, title }),
        }
    }
    if board {
        let (tasks, layouts) = {
            let tl = timeline.lock().unwrap();
            (tl.board.all().into_iter().cloned().collect::<Vec<Task>>(), tl.board.layouts.clone())
        };
        let _ = app.emit("board", tasks);
        let _ = app.emit("layouts", layouts);
    }
    for c in completed {
        let _ = app.emit("completed", c);
    }
}

/// After login or restore: load history, then keep syncing in the background.
async fn start_session(app: AppHandle, inbox: Inbox) -> CmdResult<()> {
    let state = app.state::<AppState>();
    inbox.sync_once().await.map_err(err)?;
    setup_vault(&state, &inbox).await;
    let known: std::collections::HashSet<String> = state.log.lock().unwrap().iter().map(|e| e.event_id().to_string()).collect();
    let history = if known.is_empty() {
        // No local copy: read the whole Inbox.
        let history = inbox.history(20_000).await.map_err(err)?;
        let mut tl = Timeline::new();
        for ev in &history {
            tl.apply(ev);
        }
        *state.timeline.lock().unwrap() = tl;
        *state.log.lock().unwrap() = history.clone();
        history
    } else {
        // The local copy is already on screen: add only the newer events.
        let new = inbox.history_since(&known, 20_000).await.map_err(err)?;
        let mut changes = Vec::new();
        {
            let mut tl = state.timeline.lock().unwrap();
            for ev in &new {
                changes.extend(tl.apply(ev));
            }
        }
        state.log.lock().unwrap().extend(new.iter().cloned());
        emit_changes(&app, &state.timeline, changes);
        new
    };
    state.save_cache(&inbox.user_id());
    *state.inbox.write().await = Some(inbox.clone());
    // Messages sent from other Matrix apps while no device was open.
    for ev in &history {
        consider_external(&app, ev);
    }

    let mut rx = inbox.subscribe();
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(ev) => {
                    let state = app2.state::<AppState>();
                    let changes = state.timeline.lock().unwrap().apply(&ev);
                    state.log.lock().unwrap().push(ev.clone());
                    state.log_dirty.store(true, Ordering::SeqCst);
                    emit_changes(&app2, &state.timeline, changes);
                    consider_external(&app2, &ev);
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => break,
            }
        }
    });
    let mut online = inbox.online();
    let app3 = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let _ = app3.emit("sync", SyncState { online: *online.borrow() });
            if online.changed().await.is_err() {
                break;
            }
        }
    });
    let app4 = app.clone();
    let user = inbox.user_id();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(10)).await;
            let state = app4.state::<AppState>();
            if state.inbox.read().await.is_none() {
                break;
            }
            if state.log_dirty.load(Ordering::SeqCst) {
                state.save_cache(&user);
            }
        }
    });
    tauri::async_runtime::spawn(async move {
        let _ = inbox.run().await;
    });
    Ok(())
}

#[tauri::command]
async fn status(state: State<'_, AppState>) -> CmdResult<Status> {
    let inbox = state.inbox.read().await.clone();
    Ok(state.status(inbox.as_ref()))
}

#[tauri::command]
async fn login(app: AppHandle, state: State<'_, AppState>, homeserver: String, user: String, password: String) -> CmdResult<Status> {
    let dir = state.data_dir.join("matrix");
    let inbox = Inbox::login(&homeserver, &user, &password, device_name(), &dir).await.map_err(err)?;
    start_session(app, inbox.clone()).await?;
    Ok(state.status(Some(&inbox)))
}

#[tauri::command]
async fn logout(state: State<'_, AppState>) -> CmdResult<()> {
    if let Some(inbox) = state.inbox.write().await.take() {
        inbox.logout().await.map_err(err)?;
    }
    *state.timeline.lock().unwrap() = Timeline::new();
    state.log.lock().unwrap().clear();
    let _ = std::fs::remove_file(state.cache_file());
    let _ = std::fs::remove_file(state.vault_file());
    *state.vault.lock().unwrap() = VaultState::Off;
    Ok(())
}

#[tauri::command]
async fn load(state: State<'_, AppState>) -> CmdResult<LoadResult> {
    let tl = state.timeline.lock().unwrap();
    Ok(LoadResult { messages: tl.messages().to_vec(), tasks: tl.board.all().into_iter().cloned().collect(), layouts: tl.board.layouts.clone() })
}

/// Posts the board changes for a message this device just sent and parsed.
async fn apply_parsed(app: &AppHandle, state: &AppState, inbox: &Inbox, event_id: String, out: ParseOutput, image: Option<ImageRef>) -> CmdResult<()> {
    let p = {
        let tl = state.timeline.lock().unwrap();
        plan(&tl.board, &out, &PlanContext { origin: Origin::Chat, source_event: Some(event_id.clone()), image })
    };
    let ids = if p.ops.is_empty() { Vec::new() } else { inbox.send_ops(p.ops.clone()).await.map_err(err)? };
    let me = inbox.user_id();
    let mut changes = Vec::new();
    {
        let mut tl = state.timeline.lock().unwrap();
        for (id, op) in ids.iter().zip(p.ops) {
            changes.extend(tl.apply_local(id.as_str(), &me, op));
        }
        let missing = p.notes.into_iter().map(|PlanNote::NotFound { query }| query).collect();
        changes.extend(tl.note_not_found(&event_id, missing));
    }
    emit_changes(app, &state.timeline, changes);
    Ok(())
}

/// Reads the room's extra-lock settings and this device's saved key.
async fn setup_vault(state: &AppState, inbox: &Inbox) {
    let info = match inbox.vault_info().await {
        Ok(info) => info,
        Err(e) => {
            tracing::warn!("could not read the extra-lock settings: {e}");
            None
        }
    };
    let saved = std::fs::read(state.vault_file()).ok().and_then(|b| Vault::from_bytes(&b));
    let vs = match (&info, saved) {
        (None, _) => {
            inbox.set_vault(None, false);
            VaultState::Off
        }
        (Some(info), Some(v)) if v.matches(info) => {
            inbox.set_vault(Some(v), info.on);
            if info.on { VaultState::On } else { VaultState::Paused }
        }
        (Some(_), _) => {
            inbox.set_vault(None, false);
            VaultState::Locked
        }
    };
    *state.vault.lock().unwrap() = vs;
}

/// Reads the history again (after unlocking) and tells the window to reload.
async fn reload_history(app: &AppHandle, state: &AppState, inbox: &Inbox) -> CmdResult<()> {
    let history = inbox.history(20_000).await.map_err(err)?;
    let mut tl = Timeline::new();
    for ev in &history {
        tl.apply(ev);
    }
    *state.timeline.lock().unwrap() = tl;
    *state.log.lock().unwrap() = history;
    state.save_cache(&inbox.user_id());
    let _ = app.emit("reload", ());
    Ok(())
}

/// Turns the extra lock on with a new passphrase (or resumes a paused lock
/// when the passphrase matches).
#[tauri::command]
async fn vault_enable(state: State<'_, AppState>, passphrase: String) -> CmdResult<Status> {
    let inbox = state.inbox().await?;
    let info = inbox.vault_info().await.map_err(err)?;
    let (v, info) = match info {
        Some(mut info) => {
            // Already set up once: the same passphrase must be used.
            let v = Vault::unlock(&passphrase, &info).map_err(vault_err)?;
            info.on = true;
            (v, info)
        }
        None => Vault::create(&passphrase).map_err(vault_err)?,
    };
    state.save_vault_key(&v)?;
    inbox.set_vault_info(&info).await.map_err(err)?;
    inbox.set_vault(Some(v), true);
    *state.vault.lock().unwrap() = VaultState::On;
    Ok(state.status(Some(&inbox)))
}

/// Unlocks this device with the passphrase, then reads the history again.
#[tauri::command]
async fn vault_unlock(app: AppHandle, state: State<'_, AppState>, passphrase: String) -> CmdResult<Status> {
    let inbox = state.inbox().await?;
    let info = inbox.vault_info().await.map_err(err)?.ok_or("The extra lock is not on")?;
    let v = Vault::unlock(&passphrase, &info).map_err(vault_err)?;
    state.save_vault_key(&v)?;
    inbox.set_vault(Some(v), info.on);
    *state.vault.lock().unwrap() = if info.on { VaultState::On } else { VaultState::Paused };
    reload_history(&app, &state, &inbox).await?;
    Ok(state.status(Some(&inbox)))
}

/// Pauses the extra lock: new events use Matrix encryption only. Old sealed
/// events still need the key, so it stays on this device.
#[tauri::command]
async fn vault_pause(state: State<'_, AppState>) -> CmdResult<Status> {
    let inbox = state.inbox().await?;
    let mut info = inbox.vault_info().await.map_err(err)?.ok_or("The extra lock is not on")?;
    if *state.vault.lock().unwrap() != VaultState::On {
        return Err("Unlock this device first".into());
    }
    info.on = false;
    inbox.set_vault_info(&info).await.map_err(err)?;
    let key = std::fs::read(state.vault_file()).ok().and_then(|b| Vault::from_bytes(&b));
    inbox.set_vault(key, false);
    *state.vault.lock().unwrap() = VaultState::Paused;
    Ok(state.status(Some(&inbox)))
}

fn vault_err(e: VaultError) -> String {
    match e {
        VaultError::WrongPassphrase => "That passphrase is not right".into(),
        other => {
            let s = other.to_string();
            let mut c = s.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
        }
    }
}

/// A message sent from another Matrix app (Element on a phone, say) has no
/// tasks yet, so an open To-Do Chat device makes them. The device with the
/// smart model waits less, so it usually wins; a claim event keeps a second
/// open device from adding the same tasks again.
fn consider_external(app: &AppHandle, ev: &InboxEvent) {
    let InboxEvent::Message(m) = ev else { return };
    if !m.own || m.from_app || m.body.trim().is_empty() {
        return;
    }
    let state = app.state::<AppState>();
    let (skip, since, smart) = {
        let p = state.prefs.lock().unwrap();
        (p.skip_external, p.external_since.unwrap_or(u64::MAX), p.smart)
    };
    if skip || m.ts < since || state.timeline.lock().unwrap().is_claimed(&m.event_id) {
        return;
    }
    if !state.pending_external.lock().unwrap().insert(m.event_id.clone()) {
        return; // already waiting on it
    }
    let smart = smart && cfg!(feature = "smart") && state.model_file().exists();
    let jitter = now_ms() % 1000;
    let wait = if smart { 300 + jitter } else { 2500 + jitter * 3 };
    let app = app.clone();
    let m = m.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(wait)).await;
        let state = app.state::<AppState>();
        let res = handle_external(&app, &state, &m).await;
        state.pending_external.lock().unwrap().remove(&m.event_id);
        if let Err(e) = res {
            tracing::warn!("could not handle a message from another app: {e}");
        }
    });
}

async fn handle_external(app: &AppHandle, state: &AppState, m: &MessageEvent) -> CmdResult<()> {
    if state.timeline.lock().unwrap().is_claimed(&m.event_id) {
        return Ok(()); // another device got there first
    }
    send_op(app, state, TaskOp::Claim { message: m.event_id.clone() }).await?;
    let out = state.parse(m.body.clone()).await?;
    let inbox = state.inbox().await?;
    apply_parsed(app, state, &inbox, m.event_id.clone(), out, m.image.clone()).await
}

#[tauri::command]
async fn set_external(state: State<'_, AppState>, on: bool) -> CmdResult<Status> {
    {
        let mut prefs = state.prefs.lock().unwrap();
        prefs.skip_external = !on;
        state.save_prefs(&prefs)?;
    }
    let inbox = state.inbox.read().await.clone();
    Ok(state.status(inbox.as_ref()))
}

/// Adds our own message to the timeline and tells the UI its real id.
fn record_sent(app: &AppHandle, state: &AppState, inbox: &Inbox, local_id: Option<String>, event_id: &str, body: String, image: Option<ImageRef>) {
    if let Some(local_id) = local_id {
        let _ = app.emit("chat-ack", ChatAck { local_id, id: event_id.to_string() });
    }
    let ev = InboxEvent::Message(MessageEvent { event_id: event_id.to_string(), sender: inbox.user_id(), own: true, body, image, ts: now_ms(), from_app: true });
    let changes = state.timeline.lock().unwrap().apply(&ev);
    emit_changes(app, &state.timeline, changes);
}

/// Sends a message. The UI already shows it (under `local_id`); sending and
/// parsing run at the same time, and the command ends when the board is updated.
#[tauri::command]
async fn send_text(app: AppHandle, state: State<'_, AppState>, text: String, local_id: Option<String>) -> CmdResult<String> {
    let text = text.trim().to_string();
    if text.is_empty() {
        return Ok(String::new());
    }
    let inbox = state.inbox().await?;
    let (sent, parsed) = tokio::join!(inbox.send_text(&text), state.parse(text.clone()));
    let event_id = sent.map_err(err)?.to_string();
    record_sent(&app, &state, &inbox, local_id, &event_id, text, None);
    apply_parsed(&app, &state, &inbox, event_id.clone(), parsed?, None).await?;
    Ok(event_id)
}

#[tauri::command]
async fn send_image(app: AppHandle, state: State<'_, AppState>, name: String, mime: String, bytes_b64: String, caption: Option<String>, local_id: Option<String>) -> CmdResult<String> {
    if !mime.starts_with("image/") {
        return Err("Only images can be attached".into());
    }
    let data = base64::engine::general_purpose::STANDARD.decode(bytes_b64).map_err(err)?;
    if data.len() > 25 * 1024 * 1024 {
        return Err("Image is too big (25 MB max)".into());
    }
    let inbox = state.inbox().await?;
    let caption = caption.map(|c| c.trim().to_string()).filter(|c| !c.is_empty());
    let parse = async {
        match &caption {
            Some(text) => state.parse(text.clone()).await.map(Some),
            None => Ok(None),
        }
    };
    let (sent, parsed) = tokio::join!(inbox.send_image(&name, &mime, data, caption.as_deref()), parse);
    let (event_id, image) = sent.map_err(err)?;
    let event_id = event_id.to_string();
    record_sent(&app, &state, &inbox, local_id, &event_id, caption.clone().unwrap_or_default(), image.clone());
    if caption.is_some() {
        // Photos cannot carry our "already parsed" mark, so claim the caption.
        send_op(&app, &state, TaskOp::Claim { message: event_id.clone() }).await?;
    }
    if let Some(out) = parsed? {
        apply_parsed(&app, &state, &inbox, event_id.clone(), out, image).await?;
    }
    Ok(event_id)
}

async fn send_op(app: &AppHandle, state: &AppState, op: TaskOp) -> CmdResult<()> {
    send_ops(app, state, vec![op]).await
}

async fn send_ops(app: &AppHandle, state: &AppState, ops: Vec<TaskOp>) -> CmdResult<()> {
    if ops.is_empty() {
        return Ok(());
    }
    let inbox = state.inbox().await?;
    let ids = inbox.send_ops(ops.clone()).await.map_err(err)?;
    let me = inbox.user_id();
    let mut changes = Vec::new();
    {
        let mut tl = state.timeline.lock().unwrap();
        for (id, op) in ids.iter().zip(ops) {
            changes.extend(tl.apply_local(id.as_str(), &me, op));
        }
    }
    emit_changes(app, &state.timeline, changes);
    Ok(())
}

/// Applies ops on this device right away, then sends them a moment later in
/// one batch. Drags feel instant and do not flood the server.
async fn queue_ops(app: &AppHandle, state: &AppState, ops: Vec<(String, TaskOp)>) -> CmdResult<()> {
    if ops.is_empty() {
        return Ok(());
    }
    let me = state.inbox().await?.user_id();
    let mut changes = Vec::new();
    {
        let mut tl = state.timeline.lock().unwrap();
        for (_, op) in &ops {
            let n = state.local_seq.fetch_add(1, Ordering::Relaxed);
            changes.extend(tl.apply_local(&format!("local:{n}"), &me, op.clone()));
        }
    }
    emit_changes(app, &state.timeline, changes);
    let generation = {
        let mut out = state.outbox.lock().unwrap();
        for (key, op) in ops {
            out.put(key, op);
        }
        out.generation
    };
    schedule_flush(app.clone(), generation, OUTBOX_QUIET);
    Ok(())
}

fn schedule_flush(app: AppHandle, generation: u64, wait: Duration) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(wait).await;
        let state = app.state::<AppState>();
        let due = {
            let out = state.outbox.lock().unwrap();
            out.generation == generation || out.first.is_some_and(|f| f.elapsed() >= OUTBOX_MAX_WAIT)
        };
        if due {
            flush_outbox(&app, &state).await;
        }
    });
}

async fn flush_outbox(app: &AppHandle, state: &AppState) {
    let ops = {
        let mut out = state.outbox.lock().unwrap();
        out.first = None;
        std::mem::take(&mut out.ops)
    };
    if ops.is_empty() {
        return;
    }
    let Ok(inbox) = state.inbox().await else { return };
    let to_send: Vec<TaskOp> = ops.iter().map(|(_, op)| op.clone()).collect();
    match inbox.send_ops(to_send).await {
        Ok(ids) => {
            let mut tl = state.timeline.lock().unwrap();
            for id in ids {
                tl.mark_seen(id.as_str());
            }
        }
        Err(e) => {
            // Keep them (newer changes for the same key win) and try again.
            tracing::warn!("sending board changes failed, will retry: {e}");
            let generation = {
                let mut out = state.outbox.lock().unwrap();
                let newer = std::mem::take(&mut out.ops);
                out.ops = ops;
                for (k, op) in newer {
                    out.put(k, op);
                }
                out.first.get_or_insert_with(Instant::now);
                out.generation
            };
            schedule_flush(app.clone(), generation, OUTBOX_MAX_WAIT);
        }
    }
}

#[tauri::command]
async fn move_task(app: AppHandle, state: State<'_, AppState>, id: String, column: Column, order: Option<f64>) -> CmdResult<()> {
    let order = order.filter(|o| o.is_finite());
    queue_ops(&app, &state, vec![(format!("move:{id}"), TaskOp::Move { id, column, order, source_event: None })]).await
}

#[tauri::command]
async fn set_color(app: AppHandle, state: State<'_, AppState>, id: String, color: Option<String>) -> CmdResult<()> {
    if color.as_deref().is_some_and(|c| !todo_core::task::is_hex_color(c)) {
        return Err("Color must look like #RRGGBB".into());
    }
    let patch = TaskPatch { color: Some(color), ..Default::default() };
    send_op(&app, &state, TaskOp::Update { id, patch }).await
}

/// Archive (hide but keep) or restore a task or note.
#[tauri::command]
async fn set_archived(app: AppHandle, state: State<'_, AppState>, id: String, archived: bool) -> CmdResult<()> {
    let patch = TaskPatch { archived: Some(archived), ..Default::default() };
    send_op(&app, &state, TaskOp::Update { id, patch }).await
}

/// Deletes a task or note for good (the chat message stays).
#[tauri::command]
async fn delete_task(app: AppHandle, state: State<'_, AppState>, id: String) -> CmdResult<()> {
    send_op(&app, &state, TaskOp::Delete { id }).await
}

/// Turns a task into a note, or a note into a task.
#[tauri::command]
async fn set_kind(app: AppHandle, state: State<'_, AppState>, id: String, kind: Kind) -> CmdResult<()> {
    let patch = TaskPatch { kind: Some(kind), ..Default::default() };
    send_op(&app, &state, TaskOp::Update { id, patch }).await
}

/// Drops an item somewhere in a free-form view (Desk, Orbit, House): its
/// spot, how far along it is, and (if it changed) its column.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn place_task(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    view: Option<String>,
    at: Option<[f32; 2]>,
    progress: Option<u8>,
    column: Option<Column>,
    order: Option<f64>,
) -> CmdResult<()> {
    let current = state.timeline.lock().unwrap().board.get(&id).map(|t| t.column).ok_or("Unknown task")?;
    let mut ops = Vec::new();
    let place = view.zip(at).map(|(view, at)| Place { view, at });
    if place.is_some() || progress.is_some() {
        ops.push((format!("spot:{id}"), TaskOp::Update { id: id.clone(), patch: TaskPatch { place, progress, ..Default::default() } }));
    }
    if let Some(column) = column.filter(|c| *c != current) {
        ops.push((format!("move:{id}"), TaskOp::Move { id, column, order: order.filter(|o| o.is_finite()), source_event: None }));
    }
    queue_ops(&app, &state, ops).await
}

/// Saves the shared layout of a view, like the House rooms.
#[tauri::command]
async fn set_layout(app: AppHandle, state: State<'_, AppState>, view: String, layout: serde_json::Value) -> CmdResult<()> {
    queue_ops(&app, &state, vec![(format!("layout:{view}"), TaskOp::Layout { view, layout })]).await
}

/// Downloads (and decrypts) an image and returns it as a data URL.
#[tauri::command]
async fn image(state: State<'_, AppState>, mxc: String) -> CmdResult<String> {
    let found = {
        let tl = state.timeline.lock().unwrap();
        tl.messages()
            .iter()
            .filter_map(|m| m.image.clone())
            .chain(tl.board.all().into_iter().filter_map(|t| t.image.clone()))
            .find(|i| i.mxc == mxc)
    };
    let image = found.ok_or("Unknown image")?;
    let inbox = state.inbox().await?;
    let bytes = inbox.download_image(&image).await.map_err(err)?;
    let mime = match bytes.get(..4) {
        Some([0x89, b'P', b'N', b'G']) => "image/png",
        Some([b'G', b'I', b'F', _]) => "image/gif",
        Some([b'R', b'I', b'F', b'F']) => "image/webp",
        _ => "image/jpeg",
    };
    Ok(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

#[tauri::command]
async fn set_smart(state: State<'_, AppState>, enabled: bool) -> CmdResult<Status> {
    {
        let mut prefs = state.prefs.lock().unwrap();
        prefs.smart = enabled;
        state.save_prefs(&prefs)?;
    }
    let inbox = state.inbox.read().await.clone();
    Ok(state.status(inbox.as_ref()))
}

/// Saves the title style (emojis, tidy titles, custom rules).
#[tauri::command]
async fn set_style(state: State<'_, AppState>, style: Style) -> CmdResult<Status> {
    {
        let mut prefs = state.prefs.lock().unwrap();
        prefs.style = Style { custom: style.custom.chars().take(500).collect(), ..style };
        state.save_prefs(&prefs)?;
    }
    let inbox = state.inbox.read().await.clone();
    Ok(state.status(inbox.as_ref()))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            // Keep the last crash in a file, and show it once on the next start.
            let crash_file = data_dir.join("crash.log");
            let last_crash = std::fs::read_to_string(&crash_file).ok().filter(|t| !t.trim().is_empty());
            let _ = std::fs::remove_file(&crash_file);
            let default_hook = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                let at = info.location().map(|l| format!(" at {}:{}", l.file(), l.line())).unwrap_or_default();
                let _ = std::fs::write(&crash_file, format!("{}{at}", info.payload_as_str().unwrap_or("unknown error")));
                default_hook(info);
            }));
            let prefs: Prefs = std::fs::read(data_dir.join("prefs.json"))
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default();
            let mut prefs = prefs;
            if prefs.external_since.is_none() {
                prefs.external_since = Some(now_ms());
                if let Ok(json) = serde_json::to_vec_pretty(&prefs) {
                    let _ = std::fs::write(data_dir.join("prefs.json"), json);
                }
            }
            app.manage(AppState {
                data_dir: data_dir.clone(),
                inbox: tokio::sync::RwLock::new(None),
                timeline: Arc::new(Mutex::new(Timeline::new())),
                prefs: Mutex::new(prefs),
                smart_parser: OnceLock::new(),
                outbox: Mutex::new(Outbox::default()),
                local_seq: AtomicU64::new(0),
                pending_external: Mutex::new(Default::default()),
                vault: Mutex::new(VaultState::Off),
                restore_error: Mutex::new(None),
                log: Mutex::new(Vec::new()),
                log_dirty: AtomicBool::new(false),
                last_crash: Mutex::new(last_crash),
            });
            // Log in again from the saved session, without blocking the window.
            let handle = app.handle().clone();
            tauri::async_runtime::block_on(async move {
                let restored = match Inbox::restore(&data_dir.join("matrix")).await {
                    Ok(r) => r,
                    Err(e) => {
                        tracing::warn!("could not open the saved login: {e}");
                        *handle.state::<AppState>().restore_error.lock().unwrap() = Some(e.to_string());
                        None
                    }
                };
                if let Some(inbox) = restored {
                    let h = handle.clone();
                    // Show the local copy at once; start_session adds what is new.
                    h.state::<AppState>().load_cache(&inbox.user_id());
                    // Mark as logged in now; history loads in the background.
                    *h.state::<AppState>().inbox.write().await = Some(inbox.clone());
                    tauri::async_runtime::spawn(async move {
                        if let Err(e) = start_session(h.clone(), inbox).await {
                            tracing::warn!("session start failed: {e}");
                            let _ = h.emit("sync", SyncState { online: false });
                        } else {
                            let state = h.state::<AppState>();
                            let changes = vec![Change::Board];
                            emit_changes(&h, &state.timeline, changes);
                            let msgs = state.timeline.lock().unwrap().messages().to_vec();
                            for m in msgs {
                                let _ = h.emit("chat", m);
                            }
                        }
                    });
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![status, login, logout, load, send_text, send_image, move_task, set_color, image, set_smart, set_style, set_archived, set_kind, place_task, set_layout, delete_task, set_external, vault_enable, vault_unlock, vault_pause])
        .build(tauri::generate_context!())
        .expect("error while building To-Do Chat")
        .run(|app, event| {
            // Send any waiting board moves before the app quits.
            if let tauri::RunEvent::ExitRequested { .. } = event {
                let app = app.clone();
                tauri::async_runtime::block_on(async move {
                    let state = app.state::<AppState>();
                    let _ = tokio::time::timeout(Duration::from_secs(4), flush_outbox(&app, &state)).await;
                    let user = state.inbox.read().await.as_ref().map(|i| i.user_id());
                    if let Some(user) = user {
                        state.save_cache(&user);
                    }
                });
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outbox_keeps_latest_per_key_and_merges_spots() {
        let mut out = Outbox::default();
        let spot = |at: Option<[f32; 2]>, progress: Option<u8>| TaskOp::Update {
            id: "a".into(),
            patch: TaskPatch { place: at.map(|at| Place { view: "desk".into(), at }), progress, ..Default::default() },
        };
        out.put("spot:a".into(), spot(Some([0.1, 0.1]), Some(40)));
        out.put("spot:a".into(), spot(Some([0.5, 0.2]), None));
        out.put("move:a".into(), TaskOp::Move { id: "a".into(), column: Column::Doing, order: None, source_event: None });
        out.put("move:a".into(), TaskOp::Move { id: "a".into(), column: Column::Done, order: None, source_event: None });
        assert_eq!(out.ops.len(), 2);
        match &out.ops[0].1 {
            TaskOp::Update { patch, .. } => {
                assert_eq!(patch.place.as_ref().unwrap().at, [0.5, 0.2]);
                assert_eq!(patch.progress, Some(40));
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(matches!(&out.ops[1].1, TaskOp::Move { column: Column::Done, .. }));
        assert_eq!(out.generation, 4);
    }
}
