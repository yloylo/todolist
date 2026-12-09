//! The app's view of the Inbox room: chat messages, the short replies under
//! them ("Added 2 tasks to To Do"), and the board. Every device builds the same
//! timeline from the same room events, so replies need no extra messages.

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use todo_core::{Applied, Board, Column, Due, ImageRef, Kind, Priority, TaskEventContent, TaskOp};

use crate::{InboxEvent, MessageEvent, TaskEvent};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReplyTask {
    /// The task id, so the UI can turn it into a note (or back).
    pub id: String,
    /// Task or note, as it was made. The UI checks the board for the current kind.
    pub kind: Kind,
    pub title: String,
    pub due: Option<Due>,
    pub priority: Priority,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReplyMove {
    pub title: String,
    pub column: Column,
}

/// What a message did to the board.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Reply {
    pub added: Vec<ReplyTask>,
    pub moved: Vec<ReplyMove>,
    /// Only known on the device that parsed the message.
    pub not_found: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChatMessage {
    pub id: String,
    pub body: String,
    pub own: bool,
    pub ts: u64,
    pub image: Option<ImageRef>,
    pub reply: Option<Reply>,
}

/// One thing the UI must update.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Message(ChatMessage),
    Board,
    Completed { id: String, title: String },
}

#[derive(Debug, Default)]
pub struct Timeline {
    pub board: Board,
    messages: Vec<ChatMessage>,
    index: HashMap<String, usize>,
    seen: HashSet<String>,
    /// Chat messages that some device has already turned into tasks.
    claimed: HashSet<String>,
}

impl Timeline {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn messages(&self) -> &[ChatMessage] {
        &self.messages
    }

    pub fn message(&self, id: &str) -> Option<&ChatMessage> {
        self.index.get(id).map(|&i| &self.messages[i])
    }

    /// Applies one room event. Events seen before (by id) are ignored, so a
    /// device can apply its own events right away and again when sync echoes them.
    pub fn apply(&mut self, ev: &InboxEvent) -> Vec<Change> {
        let id = match ev {
            InboxEvent::Message(m) => &m.event_id,
            InboxEvent::Task(t) => &t.event_id,
        };
        if !self.seen.insert(id.clone()) {
            return Vec::new();
        }
        match ev {
            InboxEvent::Message(m) => vec![Change::Message(self.add_message(m))],
            InboxEvent::Task(t) => self.apply_task(t),
        }
    }

    /// Applies a board operation this device just sent (before sync echoes it).
    pub fn apply_local(&mut self, event_id: &str, sender: &str, op: TaskOp) -> Vec<Change> {
        self.apply(&InboxEvent::Task(TaskEvent {
            event_id: event_id.to_string(),
            sender: sender.to_string(),
            content: TaskEventContent::new(op),
            ts: 0,
        }))
    }

    /// Marks a sent event as already applied, so its sync echo is skipped.
    /// Used after an op was applied locally under a temporary id.
    pub fn mark_seen(&mut self, event_id: &str) {
        self.seen.insert(event_id.to_string());
    }

    /// Notes queries that matched no task, on the message that asked.
    pub fn note_not_found(&mut self, message_id: &str, queries: Vec<String>) -> Option<Change> {
        if queries.is_empty() {
            return None;
        }
        let &i = self.index.get(message_id)?;
        let m = &mut self.messages[i];
        m.reply.get_or_insert_with(Reply::default).not_found.extend(queries);
        Some(Change::Message(m.clone()))
    }

    fn add_message(&mut self, m: &MessageEvent) -> ChatMessage {
        let msg = ChatMessage {
            id: m.event_id.clone(),
            body: m.body.clone(),
            own: m.own,
            ts: m.ts,
            image: m.image.clone(),
            reply: None,
        };
        self.index.insert(msg.id.clone(), self.messages.len());
        self.messages.push(msg.clone());
        msg
    }

    fn reply_for(&mut self, source: Option<&String>) -> Option<&mut ChatMessage> {
        let &i = self.index.get(source?)?;
        Some(&mut self.messages[i])
    }

    /// True when a device already handled this chat message (it sent a claim,
    /// or tasks point at the message).
    pub fn is_claimed(&self, message_id: &str) -> bool {
        self.claimed.contains(message_id)
    }

    fn apply_task(&mut self, t: &TaskEvent) -> Vec<Change> {
        match &t.content.op {
            TaskOp::Claim { message } => {
                self.claimed.insert(message.clone());
            }
            TaskOp::Create { task } => {
                if let Some(m) = &task.source_event {
                    self.claimed.insert(m.clone());
                }
            }
            TaskOp::Move { source_event: Some(m), .. } => {
                self.claimed.insert(m.clone());
            }
            _ => {}
        }
        let applied = self.board.apply(&t.content);
        let mut changes = Vec::new();
        match (&t.content.op, &applied) {
            (TaskOp::Create { task }, Applied::Created(_)) => {
                if let Some(m) = self.reply_for(task.source_event.as_ref()) {
                    m.reply.get_or_insert_with(Reply::default).added.push(ReplyTask {
                        id: task.id.clone(),
                        kind: task.kind,
                        title: task.title.clone(),
                        due: task.due,
                        priority: task.priority,
                    });
                    changes.push(Change::Message(m.clone()));
                }
            }
            (TaskOp::Move { source_event, .. }, Applied::Moved { id, to, .. }) => {
                let title = self.board.get(id).map(|t| t.title.clone()).unwrap_or_default();
                if let Some(m) = self.reply_for(source_event.as_ref()) {
                    m.reply.get_or_insert_with(Reply::default).moved.push(ReplyMove { title: title.clone(), column: *to });
                    changes.push(Change::Message(m.clone()));
                }
            }
            _ => {}
        }
        if applied != Applied::Ignored {
            changes.push(Change::Board);
        }
        if applied.is_completion() {
            if let Applied::Moved { id, .. } = &applied {
                let title = self.board.get(id).map(|t| t.title.clone()).unwrap_or_default();
                changes.push(Change::Completed { id: id.clone(), title });
            }
        }
        changes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use todo_core::{plan, LiteParser, MessageParser, PlanContext};

    fn msg(id: &str, body: &str) -> InboxEvent {
        InboxEvent::Message(MessageEvent { event_id: id.into(), sender: "@me:x".into(), own: true, body: body.into(), image: None, ts: 1, from_app: true })
    }

    fn send(tl: &mut Timeline, id: &str, body: &str) -> Vec<Change> {
        let mut changes = tl.apply(&msg(id, body));
        let now = chrono::NaiveDate::from_ymd_opt(2026, 12, 9).unwrap().and_hms_opt(10, 0, 0).unwrap();
        let out = LiteParser.parse(body, now);
        let p = plan(&tl.board, &out, &PlanContext { source_event: Some(id.into()), ..Default::default() });
        for (n, op) in p.ops.into_iter().enumerate() {
            changes.extend(tl.apply_local(&format!("{id}-op{n}"), "@me:x", op));
        }
        changes
    }

    #[test]
    fn replies_are_built_from_task_events() {
        let mut tl = Timeline::new();
        send(&mut tl, "$a", "buy oat milk and eggs tomorrow");
        let r = tl.message("$a").unwrap().reply.clone().unwrap();
        assert_eq!(r.added.iter().map(|a| a.title.as_str()).collect::<Vec<_>>(), ["Buy oat milk", "Buy eggs"]);

        let changes = send(&mut tl, "$b", "done with the eggs");
        assert!(changes.iter().any(|c| matches!(c, Change::Completed { title, .. } if title == "Buy eggs")));
        let r = tl.message("$b").unwrap().reply.clone().unwrap();
        assert_eq!(r.moved, vec![ReplyMove { title: "Buy eggs".into(), column: Column::Done }]);
        assert_eq!(tl.board.column(Column::Done).len(), 1);
    }

    #[test]
    fn claims_and_task_links_mark_messages_handled() {
        let mut tl = Timeline::new();
        send(&mut tl, "$a", "fix bike");
        assert!(tl.is_claimed("$a")); // a task points at it
        tl.apply(&msg("$b", "hello there"));
        assert!(!tl.is_claimed("$b"));
        tl.apply_local("$c", "@me:x", TaskOp::Claim { message: "$b".into() });
        assert!(tl.is_claimed("$b"));
        assert_eq!(tl.board.len(), 1); // a claim changes no tasks
    }

    #[test]
    fn echoes_are_ignored() {
        let mut tl = Timeline::new();
        send(&mut tl, "$a", "fix bike");
        let before = tl.board.len();
        assert!(tl.apply(&msg("$a", "fix bike")).is_empty());
        assert_eq!(tl.board.len(), before);
        assert_eq!(tl.messages().len(), 1);
    }

    #[test]
    fn not_found_note() {
        let mut tl = Timeline::new();
        tl.apply(&msg("$a", "done with dog walk"));
        let c = tl.note_not_found("$a", vec!["dog walk".into()]).unwrap();
        match c {
            Change::Message(m) => assert_eq!(m.reply.unwrap().not_found, vec!["dog walk"]),
            other => panic!("{other:?}"),
        }
    }
}
