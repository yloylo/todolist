//! Turning raw (decrypted) timeline JSON into Inbox events. Pure functions, so
//! they are easy to test without a server.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use crate::vault::{Vault, LOCKED_BODY, SEALED_KEY};
use todo_core::{ImageRef, TaskEventContent, TASK_EVENT_TYPE};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MessageEvent {
    pub event_id: String,
    pub sender: String,
    /// Sent by this account (from any of your devices).
    pub own: bool,
    pub body: String,
    pub image: Option<ImageRef>,
    pub ts: u64,
    /// Sent by To-Do Chat itself (that device already made the tasks).
    /// Messages from other Matrix apps have this false.
    pub from_app: bool,
}

/// Marks a text message sent by To-Do Chat.
pub const FROM_APP_KEY: &str = "app.todochat.parsed";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskEvent {
    pub event_id: String,
    pub sender: String,
    pub content: TaskEventContent,
    pub ts: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum InboxEvent {
    Message(MessageEvent),
    Task(TaskEvent),
}

impl InboxEvent {
    pub fn event_id(&self) -> &str {
        match self {
            InboxEvent::Message(m) => &m.event_id,
            InboxEvent::Task(t) => &t.event_id,
        }
    }
}

/// Parses one timeline event. Returns `None` for events we do not show.
pub fn parse_timeline_event(ev: &Value, own_user: &str) -> Option<InboxEvent> {
    parse_timeline_event_with(ev, own_user, None)
}

/// Like [`parse_timeline_event`], and opens events sealed with the extra lock.
/// Sealed task events need the key; without it they are skipped. Sealed
/// messages show a "locked" line instead.
pub fn parse_timeline_event_with(ev: &Value, own_user: &str, vault: Option<&Vault>) -> Option<InboxEvent> {
    let kind = ev.get("type")?.as_str()?;
    let event_id = ev.get("event_id")?.as_str()?.to_string();
    let sender = ev.get("sender")?.as_str()?.to_string();
    let ts = ev.get("origin_server_ts").and_then(Value::as_u64).unwrap_or(0);
    let content = ev.get("content")?;
    // Redacted or edited events: keep it simple and skip.
    if content.as_object().is_some_and(|o| o.is_empty()) || content.get("m.new_content").is_some() {
        return None;
    }

    match kind {
        TASK_EVENT_TYPE => {
            let opened;
            let content = match content.get("sealed").and_then(Value::as_str) {
                Some(sealed) => {
                    opened = serde_json::from_slice::<Value>(&vault?.open(sealed)?).ok()?;
                    &opened
                }
                None => content,
            };
            let content = TaskEventContent::from_json(content).ok()?;
            Some(InboxEvent::Task(TaskEvent { event_id, sender, content, ts }))
        }
        "m.room.message" => {
            let msgtype = content.get("msgtype")?.as_str()?;
            let mut body = content.get("body").and_then(Value::as_str).unwrap_or("").to_string();
            if let Some(sealed) = content.get(SEALED_KEY).and_then(Value::as_str) {
                body = vault
                    .and_then(|v| v.open(sealed))
                    .and_then(|b| String::from_utf8(b).ok())
                    .unwrap_or_else(|| LOCKED_BODY.to_string());
            }
            let own = sender == own_user;
            let from_app = content.get(FROM_APP_KEY).and_then(Value::as_bool).unwrap_or(false);
            match msgtype {
                "m.text" | "m.notice" | "m.emote" => {
                    Some(InboxEvent::Message(MessageEvent { event_id, sender, own, body, image: None, ts, from_app }))
                }
                "m.image" => {
                    let image = image_ref(content);
                    // A caption is in `body` when `filename` is also set (Matrix 1.10).
                    let caption = match content.get("filename").and_then(Value::as_str) {
                        Some(f) if f != body => body,
                        _ => String::new(),
                    };
                    Some(InboxEvent::Message(MessageEvent { event_id, sender, own, body: caption, image, ts, from_app }))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

fn image_ref(content: &Value) -> Option<ImageRef> {
    let info = content.get("info");
    let dim = |k: &str| info.and_then(|i| i.get(k)).and_then(Value::as_u64).map(|v| v as u32);
    let thumb = info
        .and_then(|i| i.get("thumbnail_url").or_else(|| i.get("thumbnail_file").and_then(|f| f.get("url"))))
        .and_then(Value::as_str)
        .map(str::to_string);
    if let Some(file) = content.get("file") {
        Some(ImageRef {
            mxc: file.get("url")?.as_str()?.to_string(),
            thumbnail_mxc: thumb,
            width: dim("w"),
            height: dim("h"),
            encrypted_file: Some(file.clone()),
        })
    } else {
        Some(ImageRef {
            mxc: content.get("url")?.as_str()?.to_string(),
            thumbnail_mxc: thumb,
            width: dim("w"),
            height: dim("h"),
            encrypted_file: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use todo_core::{Column, TaskOp};

    #[test]
    fn text_message() {
        let ev = json!({"type":"m.room.message","event_id":"$1","sender":"@me:x","origin_server_ts":5,
            "content":{"msgtype":"m.text","body":"buy eggs"}});
        match parse_timeline_event(&ev, "@me:x").unwrap() {
            InboxEvent::Message(m) => {
                assert!(m.own);
                assert_eq!(m.body, "buy eggs");
                assert_eq!(m.ts, 5);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn sealed_events_open_only_with_the_key() {
        let (v, _) = crate::vault::Vault::create("correct horse battery").unwrap();
        let op = TaskEventContent::new(TaskOp::Delete { id: "t1".into() }).to_json();
        let task = json!({"type":TASK_EVENT_TYPE,"event_id":"$t","sender":"@me:x",
            "content":{"v":1,"sealed":v.seal(&serde_json::to_vec(&op).unwrap())}});
        assert!(parse_timeline_event(&task, "@me:x").is_none(), "no key: skipped");
        let Some(InboxEvent::Task(t)) = parse_timeline_event_with(&task, "@me:x", Some(&v)) else { panic!() };
        assert_eq!(t.content.op, TaskOp::Delete { id: "t1".into() });

        let msg = json!({"type":"m.room.message","event_id":"$m","sender":"@me:x",
            "content":{"msgtype":"m.text","body":LOCKED_BODY,"app.todochat.parsed":true,SEALED_KEY:v.seal(b"wifi is sunflower42")}});
        let InboxEvent::Message(locked) = parse_timeline_event(&msg, "@me:x").unwrap() else { panic!() };
        assert_eq!(locked.body, LOCKED_BODY);
        let InboxEvent::Message(open) = parse_timeline_event_with(&msg, "@me:x", Some(&v)).unwrap() else { panic!() };
        assert_eq!(open.body, "wifi is sunflower42");
    }

    #[test]
    fn marks_messages_from_this_app() {
        let ours = json!({"type":"m.room.message","event_id":"$1","sender":"@me:x",
            "content":{"msgtype":"m.text","body":"buy eggs","app.todochat.parsed":true}});
        let other = json!({"type":"m.room.message","event_id":"$2","sender":"@me:x",
            "content":{"msgtype":"m.text","body":"buy eggs"}});
        let InboxEvent::Message(a) = parse_timeline_event(&ours, "@me:x").unwrap() else { panic!() };
        let InboxEvent::Message(b) = parse_timeline_event(&other, "@me:x").unwrap() else { panic!() };
        assert!(a.from_app);
        assert!(!b.from_app);
    }

    #[test]
    fn encrypted_image_with_caption() {
        let ev = json!({"type":"m.room.message","event_id":"$2","sender":"@me:x",
            "content":{"msgtype":"m.image","body":"fix this lamp by sunday","filename":"lamp.jpg",
                "file":{"url":"mxc://x/abc","key":{"k":"secret"},"iv":"i","hashes":{},"v":"v2"},
                "info":{"w":800,"h":600}}});
        let InboxEvent::Message(m) = parse_timeline_event(&ev, "@me:x").unwrap() else { panic!() };
        assert_eq!(m.body, "fix this lamp by sunday");
        let img = m.image.unwrap();
        assert_eq!(img.mxc, "mxc://x/abc");
        assert_eq!(img.width, Some(800));
        assert!(img.encrypted_file.is_some());
    }

    #[test]
    fn task_event() {
        let ev = json!({"type":"app.todochat.task","event_id":"$3","sender":"@me:x",
            "content":{"v":1,"op":"move","id":"t1","column":"done"}});
        let InboxEvent::Task(t) = parse_timeline_event(&ev, "@me:x").unwrap() else { panic!() };
        assert_eq!(t.content.op, TaskOp::Move { id: "t1".into(), column: Column::Done, order: None, source_event: None });
    }

    #[test]
    fn skips_other_events() {
        let ev = json!({"type":"m.room.member","event_id":"$4","sender":"@me:x","content":{"membership":"join"}});
        assert!(parse_timeline_event(&ev, "@me:x").is_none());
        let ev = json!({"type":"app.todochat.task","event_id":"$5","sender":"@me:x","content":{"v":1,"op":"explode"}});
        assert!(parse_timeline_event(&ev, "@me:x").is_none());
    }
}
