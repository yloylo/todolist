//! Board state, rebuilt by replaying task events in timeline order.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use crate::event::{TaskEventContent, TaskOp};
use crate::matching::best_match;
use crate::task::{is_hex_color, Column, Kind, Task, TaskId};

#[derive(Debug, Clone, Default, Serialize)]
pub struct Board {
    tasks: HashMap<TaskId, Task>,
    /// Shared view layouts (House rooms…), by view name.
    pub layouts: BTreeMap<String, serde_json::Value>,
}

/// Names of views that may store places and layouts: short and simple.
fn view_name_ok(v: &str) -> bool {
    !v.is_empty() && v.len() <= 24 && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// What an applied event did. The UI uses this to play the "done" animation.
#[derive(Debug, Clone, PartialEq)]
pub enum Applied {
    Created(TaskId),
    Updated(TaskId),
    Moved { id: TaskId, from: Column, to: Column },
    Deleted(TaskId),
    /// A view layout changed.
    Layout(String),
    /// The event was ignored (unknown task, duplicate create, bad data).
    Ignored,
}

impl Applied {
    /// True when a task just moved into Done.
    pub fn is_completion(&self) -> bool {
        matches!(self, Applied::Moved { from, to: Column::Done, .. } if *from != Column::Done)
    }
}

impl Board {
    pub fn new() -> Self {
        Self::default()
    }

    /// Applies one event. Events must be applied in timeline order.
    pub fn apply(&mut self, ev: &TaskEventContent) -> Applied {
        match &ev.op {
            TaskOp::Create { task } => {
                if self.tasks.contains_key(&task.id) || task.title.trim().is_empty() {
                    return Applied::Ignored;
                }
                let mut task = task.clone();
                if task.color.as_deref().is_some_and(|c| !is_hex_color(c)) {
                    task.color = None;
                }
                if task.order == 0.0 {
                    task.order = self.next_order(task.column);
                }
                let id = task.id.clone();
                self.tasks.insert(id.clone(), task);
                Applied::Created(id)
            }
            TaskOp::Update { id, patch } => {
                let Some(t) = self.tasks.get_mut(id) else { return Applied::Ignored };
                if let Some(title) = &patch.title {
                    if !title.trim().is_empty() {
                        t.title = title.clone();
                    }
                }
                if let Some(p) = patch.priority {
                    t.priority = p;
                }
                if let Some(due) = patch.due {
                    t.due = due;
                }
                if let Some(tags) = &patch.tags {
                    t.tags = tags.clone();
                }
                if let Some(color) = &patch.color {
                    match color {
                        Some(c) if is_hex_color(c) => t.color = Some(c.clone()),
                        Some(_) => {}
                        None => t.color = None,
                    }
                }
                if let Some(image) = &patch.image {
                    t.image = image.clone();
                }
                if let Some(kind) = patch.kind {
                    t.kind = kind;
                }
                if let Some(archived) = patch.archived {
                    t.archived = archived;
                }
                if let Some(p) = patch.progress {
                    t.progress = p.min(100);
                }
                if let Some(p) = &patch.place {
                    let [x, y] = p.at;
                    if view_name_ok(&p.view) && x.is_finite() && y.is_finite() {
                        t.places.insert(p.view.clone(), [x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)]);
                    }
                }
                Applied::Updated(id.clone())
            }
            TaskOp::Move { id, column, order, .. } => {
                let next = order.unwrap_or_else(|| self.next_order(*column));
                let Some(t) = self.tasks.get_mut(id) else { return Applied::Ignored };
                let from = t.column;
                t.column = *column;
                t.order = next;
                Applied::Moved { id: id.clone(), from, to: *column }
            }
            TaskOp::Layout { view, layout } => {
                // Keep layouts small: they are replayed on every device.
                if !view_name_ok(view) || layout.to_string().len() > 32 * 1024 {
                    return Applied::Ignored;
                }
                self.layouts.insert(view.clone(), layout.clone());
                Applied::Layout(view.clone())
            }
            TaskOp::Delete { id } => match self.tasks.remove(id) {
                Some(_) => Applied::Deleted(id.clone()),
                None => Applied::Ignored,
            },
            // Claims only matter to the timeline (see todo-sync).
            TaskOp::Claim { .. } => Applied::Ignored,
        }
    }

    pub fn get(&self, id: &str) -> Option<&Task> {
        self.tasks.get(id)
    }

    pub fn len(&self) -> usize {
        self.tasks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tasks.is_empty()
    }

    /// Tasks in one column, in board order.
    pub fn column(&self, column: Column) -> Vec<&Task> {
        let mut v: Vec<&Task> = self.tasks.values().filter(|t| t.column == column).collect();
        v.sort_by(|a, b| a.order.total_cmp(&b.order).then_with(|| a.id.cmp(&b.id)));
        v
    }

    /// All tasks, column by column.
    pub fn all(&self) -> Vec<&Task> {
        Column::ALL.iter().flat_map(|c| self.column(*c)).collect()
    }

    /// Finds the open task (not Done) that best matches a phrase like "the tax form".
    pub fn find_open(&self, query: &str) -> Option<&Task> {
        let open: Vec<&Task> = self.tasks.values().filter(|t| t.column != Column::Done && !t.archived && t.kind == Kind::Task).collect();
        best_match(query, &open)
    }

    /// Finds any task that best matches a phrase.
    pub fn find(&self, query: &str) -> Option<&Task> {
        let all: Vec<&Task> = self.tasks.values().collect();
        best_match(query, &all)
    }

    /// Order value that puts a task at the end of a column.
    pub fn next_order(&self, column: Column) -> f64 {
        self.tasks
            .values()
            .filter(|t| t.column == column)
            .map(|t| t.order)
            .fold(0.0_f64, f64::max)
            + 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::TaskPatch;

    fn create(b: &mut Board, title: &str) -> TaskId {
        let t = Task::new(title);
        let id = t.id.clone();
        b.apply(&TaskEventContent::new(TaskOp::Create { task: t }));
        id
    }

    #[test]
    fn create_move_delete() {
        let mut b = Board::new();
        let a = create(&mut b, "Buy eggs");
        let c = create(&mut b, "Call dentist");
        assert_eq!(b.column(Column::Todo).len(), 2);
        assert_eq!(b.column(Column::Todo)[0].id, a, "insertion order kept");

        let r = b.apply(&TaskEventContent::new(TaskOp::Move { id: a.clone(), column: Column::Done, order: None, source_event: None }));
        assert!(r.is_completion());
        assert_eq!(b.column(Column::Done).len(), 1);

        assert_eq!(b.apply(&TaskEventContent::new(TaskOp::Delete { id: c.clone() })), Applied::Deleted(c));
        assert_eq!(b.len(), 1);
    }

    #[test]
    fn duplicate_create_is_ignored() {
        let mut b = Board::new();
        let t = Task::new("Buy eggs");
        let ev = TaskEventContent::new(TaskOp::Create { task: t });
        assert!(matches!(b.apply(&ev), Applied::Created(_)));
        assert_eq!(b.apply(&ev), Applied::Ignored);
        assert_eq!(b.len(), 1);
    }

    #[test]
    fn bad_color_is_rejected() {
        let mut b = Board::new();
        let id = create(&mut b, "Brief");
        let patch = TaskPatch { color: Some(Some("red; background:url(x)".into())), ..Default::default() };
        b.apply(&TaskEventContent::new(TaskOp::Update { id: id.clone(), patch }));
        assert_eq!(b.get(&id).unwrap().color, None);
        let patch = TaskPatch { color: Some(Some("#C3B5FF".into())), ..Default::default() };
        b.apply(&TaskEventContent::new(TaskOp::Update { id: id.clone(), patch }));
        assert_eq!(b.get(&id).unwrap().tile_color(), "#C3B5FF");
    }

    #[test]
    fn finds_open_task_by_words() {
        let mut b = Board::new();
        create(&mut b, "Tax form");
        create(&mut b, "Buy eggs");
        assert_eq!(b.find_open("the tax form").unwrap().title, "Tax form");
        assert!(b.find_open("walk the dog").is_none());
    }

    #[test]
    fn progress_and_places_are_checked() {
        let mut b = Board::new();
        let t = crate::task::Task::new("Fix bike");
        let id = t.id.clone();
        b.apply(&TaskEventContent::new(TaskOp::Create { task: t }));
        let place = crate::event::Place { view: "desk".into(), at: [1.5, -0.2] };
        let patch = crate::event::TaskPatch { progress: Some(250), place: Some(place), ..Default::default() };
        b.apply(&TaskEventContent::new(TaskOp::Update { id: id.clone(), patch }));
        let t = b.get(&id).unwrap();
        assert_eq!(t.progress, 100);
        assert_eq!(t.places["desk"], [1.0, 0.0]);
        let bad = crate::event::Place { view: "no spaces".into(), at: [0.5, 0.5] };
        b.apply(&TaskEventContent::new(TaskOp::Update { id: id.clone(), patch: crate::event::TaskPatch { place: Some(bad), ..Default::default() } }));
        assert_eq!(b.get(&id).unwrap().places.len(), 1);
        let rooms = serde_json::json!({"rooms":[{"name":"Office","x":0,"y":0,"w":0.5,"h":0.5}]});
        let r = b.apply(&TaskEventContent::new(TaskOp::Layout { view: "house".into(), layout: rooms.clone() }));
        assert_eq!(r, Applied::Layout("house".into()));
        assert_eq!(b.layouts["house"], rooms);
    }
}
