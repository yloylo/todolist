//! The Matrix event schema.
//!
//! Chat messages are normal `m.room.message` events. Board changes are custom
//! timeline events of type [`TASK_EVENT_TYPE`]. Every device rebuilds the board
//! by replaying these events in timeline order, so all devices end up with the
//! same board.
//!
//! Only the device that *sent* a chat message parses it. That device posts the
//! resulting `create` events, so a task is never added twice.

use serde::{Deserialize, Serialize};

use crate::task::{Column, Due, ImageRef, Kind, Priority, Task, TaskId};

/// Custom Matrix event type for board changes.
pub const TASK_EVENT_TYPE: &str = "app.todochat.task";

/// Room state event type that marks a room as the to-do inbox.
pub const INBOX_STATE_TYPE: &str = "app.todochat.inbox";

/// Schema version written into every event.
pub const SCHEMA_VERSION: u32 = 1;

/// A change to one task. Partial fields: `None` means "no change".
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TaskPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    /// `Some(None)` clears the due date.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "double_option")]
    pub due: Option<Option<Due>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    /// `Some(None)` goes back to the priority color.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "double_option")]
    pub color: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "double_option")]
    pub image: Option<Option<ImageRef>>,
    /// Turn a task into a note, or back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<Kind>,
    /// Archive (hide but keep) or restore.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<u8>,
    /// Puts the item somewhere in one free-form view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
}

/// A spot in a free-form view, like the Desk or the House.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub view: String,
    /// x and y, each 0–1.
    pub at: [f32; 2],
}

impl TaskPatch {
    pub fn is_empty(&self) -> bool {
        *self == TaskPatch::default()
    }
}

/// One board operation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum TaskOp {
    Create { task: Task },
    /// The shared layout of a view, like the rooms of the House. The UI owns
    /// its shape; the newest layout wins.
    Layout { view: String, layout: serde_json::Value },
    Update { id: TaskId, patch: TaskPatch },
    Move {
        id: TaskId,
        column: Column,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        order: Option<f64>,
        /// The chat message that asked for this move ("done with the tax form").
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source_event: Option<String>,
    },
    Delete { id: TaskId },
    /// "This device is turning that chat message into tasks." Sent before
    /// parsing a message that came from another Matrix app, so two open
    /// devices do not both add the same tasks.
    Claim { message: String },
}

/// The content of an `app.todochat.task` event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskEventContent {
    pub v: u32,
    #[serde(flatten)]
    pub op: TaskOp,
}

impl TaskEventContent {
    pub fn new(op: TaskOp) -> Self {
        TaskEventContent { v: SCHEMA_VERSION, op }
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self).expect("task event serializes")
    }

    pub fn from_json(v: &serde_json::Value) -> Result<Self, serde_json::Error> {
        serde_json::from_value(v.clone())
    }
}

/// serde helper so `Option<Option<T>>` can tell "absent" from "null".
mod double_option {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<T: Serialize, S: Serializer>(v: &Option<Option<T>>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(inner) => inner.serialize(s),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
        Option::<T>::deserialize(d).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_json() {
        let ev = TaskEventContent::new(TaskOp::Move { id: "a".into(), column: Column::Done, order: None, source_event: None });
        let json = ev.to_json();
        assert_eq!(json["op"], "move");
        assert_eq!(json["column"], "done");
        assert_eq!(json["v"], 1);
        assert_eq!(TaskEventContent::from_json(&json).unwrap(), ev);
    }

    #[test]
    fn patch_tells_null_from_absent() {
        let p: TaskPatch = serde_json::from_str(r#"{"color":null}"#).unwrap();
        assert_eq!(p.color, Some(None));
        let p: TaskPatch = serde_json::from_str(r#"{}"#).unwrap();
        assert_eq!(p.color, None);
        assert!(p.is_empty());
    }
}
