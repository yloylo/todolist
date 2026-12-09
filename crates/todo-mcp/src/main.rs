#![recursion_limit = "256"]
//! `todochat-mcp`: lets AI agents add and move tasks on your To-Do Chat board.
//!
//! Give agents their own Matrix account (a "bot"), invite it to your Inbox room,
//! then log it in once:
//!
//! ```text
//! TODOCHAT_PASSWORD=... todochat-mcp login --homeserver matrix.org --user @mytodo-bot:matrix.org
//! ```
//!
//! and add this to your agent's MCP config:
//!
//! ```json
//! { "command": "todochat-mcp", "args": ["serve"] }
//! ```
//!
//! `todochat-mcp serve --local board.json` runs without Matrix, for testing.

mod server;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::Context;
use server::{Backend, Server};
use todo_core::{Board, Task, TaskEventContent, TaskOp};
use todo_sync::{Inbox, InboxEvent};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

fn default_data_dir() -> PathBuf {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("todochat-mcp")
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    // Logs go to stderr: stdout is the MCP channel.
    let args: Vec<String> = std::env::args().skip(1).collect();
    let data_dir = arg(&args, "--data-dir").map(PathBuf::from).unwrap_or_else(default_data_dir);

    match args.first().map(String::as_str) {
        Some("login") => {
            let hs = arg(&args, "--homeserver").context("--homeserver is required")?;
            let user = arg(&args, "--user").context("--user is required")?;
            let password = std::env::var("TODOCHAT_PASSWORD").context("set TODOCHAT_PASSWORD")?;
            let inbox = Inbox::login(&hs, &user, &password, "todochat-mcp", &data_dir).await?.without_room_creation();
            inbox.sync_once().await?;
            let joined = inbox.join_invites().await?;
            if joined > 0 {
                eprintln!("Accepted {joined} room invite(s).");
            }
            let room = inbox.room().await?;
            eprintln!("Logged in as {}. Inbox room: {}", inbox.user_id(), room.room_id());
            Ok(())
        }
        Some("serve") | None => match arg(&args, "--local") {
            Some(file) => serve(LocalBackend::open(Path::new(&file))?).await,
            None => {
                let inbox = Inbox::restore(&data_dir).await?.context("not logged in: run `todochat-mcp login` first")?.without_room_creation();
                serve(MatrixBackend::start(inbox).await?).await
            }
        },
        Some(other) => anyhow::bail!("unknown command {other}: use login or serve"),
    }
}

async fn serve<B: Backend>(backend: B) -> anyhow::Result<()> {
    let mut server = Server::new(backend);
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut stdout = tokio::io::stdout();
    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<serde_json::Value>(&line) {
            Ok(msg) => server.handle(&msg).await,
            Err(e) => Some(serde_json::json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":e.to_string()}})),
        };
        if let Some(reply) = reply {
            stdout.write_all(reply.to_string().as_bytes()).await?;
            stdout.write_all(b"\n").await?;
            stdout.flush().await?;
        }
    }
    Ok(())
}

/// Board in a JSON file. For trying the MCP server without Matrix.
struct LocalBackend {
    file: PathBuf,
    board: Mutex<Board>,
}

impl LocalBackend {
    fn open(file: &Path) -> anyhow::Result<Self> {
        let mut board = Board::new();
        if file.exists() {
            let tasks: Vec<Task> = serde_json::from_slice(&std::fs::read(file)?)?;
            for task in tasks {
                board.apply(&TaskEventContent::new(TaskOp::Create { task }));
            }
        }
        Ok(LocalBackend { file: file.to_path_buf(), board: Mutex::new(board) })
    }
}

impl Backend for LocalBackend {
    async fn tasks(&self) -> anyhow::Result<Vec<Task>> {
        Ok(self.board.lock().unwrap().all().into_iter().cloned().collect())
    }
    async fn apply(&self, ops: Vec<TaskOp>) -> anyhow::Result<()> {
        let tasks: Vec<Task> = {
            let mut b = self.board.lock().unwrap();
            for op in ops {
                b.apply(&TaskEventContent::new(op));
            }
            b.all().into_iter().cloned().collect()
        };
        std::fs::write(&self.file, serde_json::to_vec_pretty(&tasks)?)?;
        Ok(())
    }
}

/// Board rebuilt from the Inbox room and kept live by sync.
struct MatrixBackend {
    inbox: Inbox,
    board: Arc<Mutex<Board>>,
    sent: Arc<Mutex<HashSet<String>>>,
}

impl MatrixBackend {
    async fn start(inbox: Inbox) -> anyhow::Result<Self> {
        inbox.sync_once().await?;
        inbox.join_invites().await?;
        // The optional extra lock: the agent needs the passphrase too.
        if let Some(info) = inbox.vault_info().await? {
            let pass = std::env::var("TODOCHAT_PASSPHRASE")
                .context("your Inbox has the extra lock on: set TODOCHAT_PASSPHRASE for this agent")?;
            let v = todo_sync::Vault::unlock(&pass, &info).map_err(|e| anyhow::anyhow!("extra lock: {e}"))?;
            inbox.set_vault(Some(v), info.on);
        }
        let board = Arc::new(Mutex::new(Board::new()));
        for ev in inbox.history(20_000).await? {
            if let InboxEvent::Task(t) = ev {
                board.lock().unwrap().apply(&t.content);
            }
        }
        let sent = Arc::new(Mutex::new(HashSet::new()));
        let mut rx = inbox.subscribe();
        {
            let (board, sent) = (board.clone(), sent.clone());
            tokio::spawn(async move {
                while let Ok(ev) = rx.recv().await {
                    if let InboxEvent::Task(t) = ev {
                        if !sent.lock().unwrap().remove(&t.event_id) {
                            board.lock().unwrap().apply(&t.content);
                        }
                    }
                }
            });
        }
        let runner = inbox.clone();
        tokio::spawn(async move {
            if let Err(e) = runner.run().await {
                eprintln!("sync stopped: {e}");
            }
        });
        Ok(MatrixBackend { inbox, board, sent })
    }
}

impl Backend for MatrixBackend {
    async fn tasks(&self) -> anyhow::Result<Vec<Task>> {
        Ok(self.board.lock().unwrap().all().into_iter().cloned().collect())
    }
    async fn apply(&self, ops: Vec<TaskOp>) -> anyhow::Result<()> {
        let ids = self.inbox.send_ops(ops.clone()).await?;
        self.sent.lock().unwrap().extend(ids.into_iter().map(|i| i.to_string()));
        let mut b = self.board.lock().unwrap();
        for op in ops {
            b.apply(&TaskEventContent::new(op));
        }
        Ok(())
    }
}
