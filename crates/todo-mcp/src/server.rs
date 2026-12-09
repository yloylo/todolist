//! A small MCP server (JSON-RPC 2.0 over stdio). Agents use it to add, list
//! and move tasks. The protocol code is generic over a [`Backend`], so it is
//! tested with an in-memory board.

use serde_json::{json, Value};
use todo_core::{Column, Due, Intent, LiteParser, MessageParser, Origin, ParseOutput, Priority, Task, TaskDraft, TaskOp};

pub const PROTOCOL_VERSION: &str = "2025-06-18";

/// Where tasks live. The real one posts to Matrix; tests use memory.
#[allow(async_fn_in_trait)]
pub trait Backend {
    /// A snapshot of all tasks.
    async fn tasks(&self) -> anyhow::Result<Vec<Task>>;
    /// Applies operations (and publishes them to other devices).
    async fn apply(&self, ops: Vec<TaskOp>) -> anyhow::Result<()>;
}

pub struct Server<B: Backend> {
    backend: B,
    agent_name: String,
    now: fn() -> chrono::NaiveDateTime,
}

fn local_now() -> chrono::NaiveDateTime {
    chrono::Local::now().naive_local()
}

impl<B: Backend> Server<B> {
    pub fn new(backend: B) -> Self {
        Server { backend, agent_name: "agent".into(), now: local_now }
    }

    #[cfg(test)]
    pub fn with_clock(mut self, now: fn() -> chrono::NaiveDateTime) -> Self {
        self.now = now;
        self
    }

    /// Handles one JSON-RPC message. Returns the response, or `None` for notifications.
    pub async fn handle(&mut self, msg: &Value) -> Option<Value> {
        let id = msg.get("id").cloned();
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or(json!({}));
        let id = id?; // notifications get no answer

        let result = match method {
            "initialize" => {
                if let Some(name) = params.pointer("/clientInfo/name").and_then(Value::as_str) {
                    self.agent_name = name.chars().take(40).collect();
                }
                Ok(json!({
                    "protocolVersion": params.get("protocolVersion").and_then(Value::as_str).unwrap_or(PROTOCOL_VERSION),
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "todochat", "version": env!("CARGO_PKG_VERSION") },
                    "instructions": "Tools for the user's To-Do Chat board. Prefer add_task with plain text like 'call dentist friday 3pm'."
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tool_list() })),
            "tools/call" => {
                let name = params.get("name").and_then(Value::as_str).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                Ok(match self.call(name, &args).await {
                    Ok(text) => json!({ "content": [{ "type": "text", "text": text }], "isError": false }),
                    Err(e) => json!({ "content": [{ "type": "text", "text": e.to_string() }], "isError": true }),
                })
            }
            _ => Err((-32601, format!("method not found: {method}"))),
        };
        Some(match result {
            Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
            Err((code, message)) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }),
        })
    }

    async fn call(&self, name: &str, args: &Value) -> anyhow::Result<String> {
        match name {
            "add_task" => self.add_task(args).await,
            "list_tasks" => {
                let column = args.get("column").and_then(Value::as_str).map(parse_column).transpose()?;
                let tasks = self.backend.tasks().await?;
                let list: Vec<Value> = tasks
                    .iter()
                    .filter(|t| !t.archived && t.kind.is_task() && column.is_none_or(|c| t.column == c))
                    .map(task_json)
                    .collect();
                Ok(serde_json::to_string_pretty(&json!({ "tasks": list }))?)
            }
            "move_task" | "complete_task" => {
                let query = args.get("task").and_then(Value::as_str).ok_or_else(|| anyhow::anyhow!("'task' is required"))?;
                let column = if name == "complete_task" {
                    Column::Done
                } else {
                    parse_column(args.get("column").and_then(Value::as_str).ok_or_else(|| anyhow::anyhow!("'column' is required"))?)?
                };
                let task = self.find(query).await?;
                self.backend.apply(vec![TaskOp::Move { id: task.id.clone(), column, order: None, source_event: None }]).await?;
                Ok(format!("Moved \"{}\" to {}.", task.title, column.label()))
            }
            _ => anyhow::bail!("unknown tool: {name}"),
        }
    }

    async fn find(&self, query: &str) -> anyhow::Result<Task> {
        let tasks = self.backend.tasks().await?;
        if let Some(t) = tasks.iter().find(|t| t.id == query) {
            return Ok(t.clone());
        }
        let mut board = todo_core::Board::new();
        for t in &tasks {
            board.apply(&todo_core::TaskEventContent::new(TaskOp::Create { task: t.clone() }));
        }
        board.find(query).cloned().ok_or_else(|| anyhow::anyhow!("no task matches \"{query}\""))
    }

    async fn add_task(&self, args: &Value) -> anyhow::Result<String> {
        let now = (self.now)();
        let out = if let Some(text) = args.get("text").and_then(Value::as_str) {
            let parsed = LiteParser.parse(text, now);
            let adds: Vec<Intent> = parsed.intents.into_iter().filter(|i| matches!(i, Intent::Add(_))).collect();
            if adds.is_empty() {
                anyhow::bail!("no task found in the text");
            }
            ParseOutput { intents: adds }
        } else {
            let title = args.get("title").and_then(Value::as_str).filter(|s| !s.trim().is_empty());
            let title = title.ok_or_else(|| anyhow::anyhow!("give 'text' or 'title'"))?;
            let priority = match args.get("priority").and_then(Value::as_str) {
                Some("high") => Priority::High,
                Some("medium") => Priority::Medium,
                Some("low") | None => Priority::Low,
                Some(other) => anyhow::bail!("bad priority {other}"),
            };
            let date = args.get("due_date").and_then(Value::as_str).map(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")).transpose()?;
            let time = args.get("due_time").and_then(Value::as_str).map(|s| chrono::NaiveTime::parse_from_str(s, "%H:%M")).transpose()?;
            let due = date.map(|date| Due { date, time });
            let tags = args
                .get("tags")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                .unwrap_or_default();
            ParseOutput { intents: vec![Intent::Add(TaskDraft { title: title.trim().to_string(), priority, due, tags })] }
        };

        let board = {
            let mut b = todo_core::Board::new();
            for t in self.backend.tasks().await? {
                b.apply(&todo_core::TaskEventContent::new(TaskOp::Create { task: t }));
            }
            b
        };
        let ctx = todo_core::PlanContext { origin: Origin::Agent { name: self.agent_name.clone() }, ..Default::default() };
        let plan = todo_core::plan(&board, &out, &ctx);
        let titles: Vec<String> = plan
            .ops
            .iter()
            .filter_map(|op| match op {
                TaskOp::Create { task } => Some(format!("\"{}\" (id {})", task.title, task.id)),
                _ => None,
            })
            .collect();
        self.backend.apply(plan.ops).await?;
        Ok(format!("Added {}.", titles.join(", ")))
    }
}

fn parse_column(s: &str) -> anyhow::Result<Column> {
    Ok(match s.to_lowercase().replace([' ', '_', '-'], "").as_str() {
        "todo" => Column::Todo,
        "doing" | "inprogress" => Column::Doing,
        "done" => Column::Done,
        other => anyhow::bail!("unknown column {other} (use todo, doing or done)"),
    })
}

fn task_json(t: &Task) -> Value {
    json!({
        "id": t.id,
        "title": t.title,
        "column": t.column,
        "priority": t.priority,
        "due": t.due.map(|d| match d.time { Some(tm) => format!("{} {}", d.date, tm.format("%H:%M")), None => d.date.to_string() }),
        "tags": t.tags,
        "has_image": t.image.is_some(),
    })
}

fn tool_list() -> Value {
    json!([
        {
            "name": "add_task",
            "description": "Add tasks to the user's board. Give 'text' in plain words (it can hold several tasks, dates and 'urgent'), or give 'title' with optional fields.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "text": { "type": "string", "description": "e.g. 'buy oat milk and eggs tomorrow'" },
                    "title": { "type": "string" },
                    "priority": { "type": "string", "enum": ["low", "medium", "high"] },
                    "due_date": { "type": "string", "description": "YYYY-MM-DD" },
                    "due_time": { "type": "string", "description": "HH:MM, 24 hour" },
                    "tags": { "type": "array", "items": { "type": "string" } }
                }
            }
        },
        {
            "name": "list_tasks",
            "description": "List tasks on the board, optionally only one column.",
            "inputSchema": { "type": "object", "properties": { "column": { "type": "string", "enum": ["todo", "doing", "done"] } } }
        },
        {
            "name": "move_task",
            "description": "Move a task to another column. 'task' is its id or words from its title.",
            "inputSchema": {
                "type": "object",
                "properties": { "task": { "type": "string" }, "column": { "type": "string", "enum": ["todo", "doing", "done"] } },
                "required": ["task", "column"]
            }
        },
        {
            "name": "complete_task",
            "description": "Mark a task as done. 'task' is its id or words from its title.",
            "inputSchema": { "type": "object", "properties": { "task": { "type": "string" } }, "required": ["task"] }
        }
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use todo_core::{Board, TaskEventContent};

    #[derive(Default)]
    struct Mem(Mutex<Board>);
    impl Backend for &Mem {
        async fn tasks(&self) -> anyhow::Result<Vec<Task>> {
            Ok(self.0.lock().unwrap().all().into_iter().cloned().collect())
        }
        async fn apply(&self, ops: Vec<TaskOp>) -> anyhow::Result<()> {
            let mut b = self.0.lock().unwrap();
            for op in ops {
                b.apply(&TaskEventContent::new(op));
            }
            Ok(())
        }
    }

    fn now() -> chrono::NaiveDateTime {
        chrono::NaiveDate::from_ymd_opt(2026, 12, 9).unwrap().and_hms_opt(10, 0, 0).unwrap()
    }

    async fn call(s: &mut Server<&Mem>, name: &str, args: Value) -> Value {
        s.handle(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}})).await.unwrap()
    }

    #[tokio::test]
    async fn full_flow() {
        let mem = Mem::default();
        let mut s = Server::new(&mem).with_clock(now);

        let init = s.handle(&json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","clientInfo":{"name":"Claude"}}})).await.unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "todochat");
        assert!(s.handle(&json!({"jsonrpc":"2.0","method":"notifications/initialized"})).await.is_none());

        let tools = s.handle(&json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})).await.unwrap();
        assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 4);

        let r = call(&mut s, "add_task", json!({"text":"buy oat milk and eggs tomorrow"})).await;
        assert_eq!(r["result"]["isError"], false, "{r}");
        let r = call(&mut s, "add_task", json!({"title":"Ship v1","priority":"high","due_date":"2026-12-20"})).await;
        assert_eq!(r["result"]["isError"], false, "{r}");
        assert_eq!(mem.0.lock().unwrap().len(), 3);
        assert!(matches!(mem.0.lock().unwrap().find("ship").unwrap().origin, Origin::Agent { ref name } if name == "Claude"));

        let r = call(&mut s, "complete_task", json!({"task":"eggs"})).await;
        assert!(r["result"]["content"][0]["text"].as_str().unwrap().contains("Buy eggs"));

        let r = call(&mut s, "list_tasks", json!({"column":"done"})).await;
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        let v: Value = serde_json::from_str(text).unwrap();
        assert_eq!(v["tasks"].as_array().unwrap().len(), 1);

        let r = call(&mut s, "move_task", json!({"task":"walk the dog","column":"doing"})).await;
        assert_eq!(r["result"]["isError"], true);

        let r = s.handle(&json!({"jsonrpc":"2.0","id":9,"method":"nope"})).await.unwrap();
        assert_eq!(r["error"]["code"], -32601);
    }
}
