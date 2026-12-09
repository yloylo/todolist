//! Core of To-Do Chat: the task model, the board, the Matrix event schema and
//! the message parser. It has no network or UI code, so it is shared by the
//! desktop app, the Android app, the sync layer and the MCP server.

pub mod board;
pub mod event;
pub mod matching;
pub mod parse;
pub mod task;

pub use board::{Applied, Board};
pub use event::{Place, TaskEventContent, TaskOp, TaskPatch, INBOX_STATE_TYPE, TASK_EVENT_TYPE};
pub use parse::{apply_style, plan, NoteDraft, Style, Intent, LiteParser, MessageParser, ParseOutput, Plan, PlanContext, PlanNote, TaskDraft};
pub use task::{Column, Due, ImageRef, Kind, Origin, Priority, Task, TaskId};
