//! Turning a chat message into board changes.
//!
//! A parser reads one message and returns [`Intent`]s. [`plan`] then turns the
//! intents into [`TaskOp`]s using the current board (for example to find which
//! task "done with the tax form" means). The rule-based [`LiteParser`] is always
//! available; the optional AI model (crate `todo-llm`) returns the same types.

mod lite;
mod style;

pub use lite::{categorize, LiteParser};
pub use style::{apply_style, emoji_for, tidy_title, Style};

use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};

use crate::board::Board;
use crate::event::TaskOp;
use crate::task::{Column, Due, ImageRef, Origin, Priority, Task};

/// A task the parser wants to add.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskDraft {
    pub title: String,
    #[serde(default)]
    pub priority: Priority,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<Due>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

/// What a message asks for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "intent", rename_all = "snake_case")]
pub enum Intent {
    Add(TaskDraft),
    /// "done with the tax form"
    Complete { query: String },
    /// "started on the brief"
    Start { query: String },
}

/// Everything a parser found in one message. Empty for small talk like "thanks".
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ParseOutput {
    pub intents: Vec<Intent>,
}

/// Anything that can read a message: the lite rules or an AI model.
pub trait MessageParser {
    fn parse(&self, text: &str, now: NaiveDateTime) -> ParseOutput;

    /// Parses and then applies the title [`Style`]. AI parsers override this
    /// to put the style (and the user's own rules) into the prompt.
    fn parse_styled(&self, text: &str, now: NaiveDateTime, style: &Style) -> ParseOutput {
        let mut out = self.parse(text, now);
        apply_style(&mut out, style);
        out
    }
}

/// Context for [`plan`].
#[derive(Debug, Clone, Default)]
pub struct PlanContext {
    pub origin: Origin,
    /// Event id of the chat message the intents came from.
    pub source_event: Option<String>,
    /// Image sent with the message. It goes on every task the message adds.
    pub image: Option<ImageRef>,
}

/// Something a message asked for that did not work, for the chat reply.
#[derive(Debug, Clone, PartialEq)]
pub enum PlanNote {
    NotFound { query: String },
}

/// The result of [`plan`]: board operations plus notes for the reply.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub ops: Vec<TaskOp>,
    pub notes: Vec<PlanNote>,
}

/// Turns intents into board operations.
pub fn plan(board: &Board, out: &ParseOutput, ctx: &PlanContext) -> Plan {
    let mut plan = Plan::default();
    let mut order = board.next_order(Column::Todo);
    let mut used: Vec<String> = Vec::new();
    for intent in &out.intents {
        match intent {
            Intent::Add(d) => {
                let mut t = Task::new(d.title.clone());
                t.priority = d.priority;
                t.due = d.due;
                t.tags = d.tags.clone();
                t.origin = ctx.origin.clone();
                t.source_event = ctx.source_event.clone();
                t.image = ctx.image.clone();
                t.order = order;
                order += 1.0;
                plan.ops.push(TaskOp::Create { task: t });
            }
            Intent::Complete { query } | Intent::Start { query } => {
                let column = if matches!(intent, Intent::Complete { .. }) { Column::Done } else { Column::Doing };
                let found = board.find_open(query).filter(|t| !used.contains(&t.id));
                match found {
                    Some(t) => {
                        used.push(t.id.clone());
                        plan.ops.push(TaskOp::Move { id: t.id.clone(), column, order: None, source_event: ctx.source_event.clone() });
                    }
                    None => plan.notes.push(PlanNote::NotFound { query: query.clone() }),
                }
            }
        }
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::TaskEventContent;
    use chrono::NaiveDate;

    fn now() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 9).unwrap().and_hms_opt(10, 0, 0).unwrap()
    }

    #[test]
    fn chat_to_board_end_to_end() {
        let p = LiteParser;
        let mut board = Board::new();
        for msg in ["buy oat milk and eggs tomorrow", "call dentist friday 3pm, its urgent", "fix bike brakes"] {
            let pl = plan(&board, &p.parse(msg, now()), &PlanContext::default());
            for op in pl.ops {
                board.apply(&TaskEventContent::new(op));
            }
        }
        assert_eq!(board.column(Column::Todo).len(), 4);

        let pl = plan(&board, &p.parse("done with the eggs", now()), &PlanContext::default());
        assert_eq!(pl.ops.len(), 1);
        let applied = board.apply(&TaskEventContent::new(pl.ops[0].clone()));
        assert!(applied.is_completion());
        assert_eq!(board.column(Column::Done)[0].title, "Buy eggs");

        let pl = plan(&board, &p.parse("finished walking the dog", now()), &PlanContext::default());
        assert!(pl.ops.is_empty());
        assert_eq!(pl.notes.len(), 1);
    }
}
