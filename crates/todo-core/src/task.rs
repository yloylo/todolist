//! The task model shared by every device and by agents.

use chrono::{NaiveDate, NaiveTime};
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Stable id of a task. A UUID v4 string, created by the device that made the task.
pub type TaskId = String;

/// Creates a new random task id.
pub fn new_task_id() -> TaskId {
    uuid::Uuid::new_v4().to_string()
}

/// The kanban column a task is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Column {
    #[default]
    Todo,
    Doing,
    Done,
}

impl Column {
    pub const ALL: [Column; 3] = [Column::Todo, Column::Doing, Column::Done];

    pub fn label(self) -> &'static str {
        match self {
            Column::Todo => "To Do",
            Column::Doing => "Doing",
            Column::Done => "Done",
        }
    }
}

/// Priority. It also picks the tile color on the board.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    #[default]
    Low,
    Medium,
    High,
}

impl Priority {
    /// Default tile color (the UI shows it at 25% strength).
    pub fn color(self) -> &'static str {
        match self {
            Priority::High => "#FF9F8A",
            Priority::Medium => "#FFE27A",
            Priority::Low => "#9EEBC0",
        }
    }
}

/// When a task is due. The time is optional ("tomorrow" vs "friday 3pm").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Due {
    pub date: NaiveDate,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<NaiveTime>,
}

/// An image on a task card. `mxc` is the Matrix content URI of the (encrypted) upload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageRef {
    pub mxc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail_mxc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// Encryption info for E2EE media, stored as the raw Matrix `file` JSON.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encrypted_file: Option<serde_json::Value>,
}

/// Who made a task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Origin {
    /// Parsed from one of the user's chat messages.
    #[default]
    Chat,
    /// Made directly on the board.
    Board,
    /// Added by an AI agent through MCP.
    Agent { name: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub id: TaskId,
    pub title: String,
    #[serde(default)]
    pub column: Column,
    #[serde(default)]
    pub priority: Priority,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<Due>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// A custom tile color (`#RRGGBB`). Overrides the priority color.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<ImageRef>,
    #[serde(default)]
    pub origin: Origin,
    /// The Matrix event id of the chat message this task came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_event: Option<String>,
    /// Position inside its column. Lower comes first.
    #[serde(default)]
    pub order: f64,
    /// A to-do or a note you sent yourself.
    #[serde(default, skip_serializing_if = "Kind::is_task")]
    pub kind: Kind,
    /// The full text of a note (the title is its first line).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// Hidden from the board and notes, but kept (the chat still shows it).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
    /// How far along it is, 0–100. Set by dragging on the Desk or Orbit.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub progress: u8,
    /// Where the item sits in each free-form view ("desk", "orbit", "house"…):
    /// x and y, each 0–1. Views read their own key, so new views need no change here.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub places: BTreeMap<String, [f32; 2]>,
}

fn is_zero(v: &u8) -> bool {
    *v == 0
}

/// What an item on the board is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Task,
    Note,
}

impl Kind {
    pub fn is_task(&self) -> bool {
        *self == Kind::Task
    }
}

impl Task {
    pub fn new(title: impl Into<String>) -> Self {
        Task {
            id: new_task_id(),
            title: title.into(),
            column: Column::Todo,
            priority: Priority::Low,
            due: None,
            tags: Vec::new(),
            color: None,
            image: None,
            origin: Origin::Chat,
            source_event: None,
            order: 0.0,
            kind: Kind::Task,
            body: None,
            archived: false,
            progress: 0,
            places: BTreeMap::new(),
        }
    }

    /// The tile color: the custom color if set, else the priority color.
    pub fn tile_color(&self) -> &str {
        self.color.as_deref().unwrap_or(self.priority.color())
    }
}

/// Returns true for a `#RRGGBB` color string.
pub fn is_hex_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}
