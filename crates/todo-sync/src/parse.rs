//! Turning raw (decrypted) timeline JSON into Inbox events. Pure functions, so
//! they are easy to test without a server.

use serde_json::Value;
use todo_core::{ImageRef, TaskEventContent, TASK_EVENT_TYPE};

#[derive(Debug, Clone, PartialEq)]
pub struct MessageEvent {
    pub event_id: String,
    pub sender: String,
    /// Sent by this account (from any of your devices).
    pub own: bool,
    pub body: String,
    pub image: Option<ImageRef>,
    pub ts: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TaskEvent {
    pub event_id: String,
    pub sender: String,
    pub content: TaskEventContent,
    pub ts: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum InboxEvent {
    Message(MessageEvent),
    Task(TaskEvent),
}

/// Parses one timeline event. Returns `None` for events we do not show.
pub fn parse_timeline_event(ev: &Value, own_user: &str) -> Option<InboxEvent> {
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
            let content = TaskEventContent::from_json(content).ok()?;
            Some(InboxEvent::Task(TaskEvent { event_id, sender, content, ts }))
        }
        "m.room.message" => {
            let msgtype = content.get("msgtype")?.as_str()?;
            let body = content.get("body").and_then(Value::as_str).unwrap_or("").to_string();
            let own = sender == own_user;
            match msgtype {
                "m.text" | "m.notice" | "m.emote" => {
                    Some(InboxEvent::Message(MessageEvent { event_id, sender, own, body, image: None, ts }))
                }
                "m.image" => {
                    let image = image_ref(content);
                    // A caption is in `body` when `filename` is also set (Matrix 1.10).
                    let caption = match content.get("filename").and_then(Value::as_str) {
                        Some(f) if f != body => body,
                        _ => String::new(),
                    };
                    Some(InboxEvent::Message(MessageEvent { event_id, sender, own, body: caption, image, ts }))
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
