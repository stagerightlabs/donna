//! Finds the task or doc that an item waits on, and whether it is done. The wait itself is plain
//! text, so this is worked out each time, and nothing is saved when a task is finished.

use crate::item::{Item, ItemRef};
use crate::print::is_row_id;

/// What a wait needs to know about a task or a doc.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskState {
    pub item_ref: ItemRef,
    /// The task that is attached to a doc. A wait can name either.
    pub task: Option<ItemRef>,
    /// The link of the task. `None` for a doc with no task.
    pub link: Option<String>,
    /// The row IDs in the names of a doc's files.
    pub rows: Vec<String>,
    pub waiting_on: Option<String>,
    pub is_done: bool,
}

/// How a wait on a task ended.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Release {
    Done,
    Deleted,
}

/// Every task and doc, the finished ones too.
pub struct Blockers(Vec<TaskState>);

impl TaskState {
    pub fn has_row(&self, row_id: &str) -> bool {
        self.link.as_deref() == Some(row_id) || self.rows.iter().any(|row| row == row_id)
    }
}

impl Blockers {
    pub fn new(tasks: Vec<TaskState>) -> Self {
        Self(tasks)
    }

    pub fn get(&self, item_ref: &ItemRef) -> Option<&TaskState> {
        self.0
            .iter()
            .find(|task| task.item_ref == *item_ref || task.task.as_ref() == Some(item_ref))
    }

    /// Every item that a row ID can mean.
    pub fn with_row(&self, row_id: &str) -> impl Iterator<Item = &TaskState> {
        self.0.iter().filter(move |task| task.has_row(row_id))
    }

    /// The item that `text` names: a ref such as `task:3`, or a row ID that the task links to or
    /// that is in the name of the doc. Returns `None` for a person or event, and for a row ID that several open tasks have.
    pub fn find(&self, waiting: &ItemRef, text: &str) -> Option<&TaskState> {
        if let Some(blocker) = saved_ref(text) {
            return self.get(&blocker).filter(|task| task.item_ref != *waiting);
        }
        if !is_row_id(text) {
            return None;
        }
        let linked = |task: &&TaskState| task.has_row(text) && task.item_ref != *waiting;
        let mut open = self.0.iter().filter(linked).filter(|task| !task.is_done);
        match (open.next(), open.next()) {
            (Some(task), None) => Some(task),
            (Some(_), Some(_)) => None,
            // The newest one, when the same work was added again.
            (None, _) => self.0.iter().rfind(linked),
        }
    }

    /// The row ID that `text` means, when an item has it. Capital letters don't matter.
    pub fn row_id(&self, text: &str) -> Option<String> {
        let row_id = text.to_uppercase();
        let is_linked = self.0.iter().any(|task| task.has_row(&row_id));
        (is_row_id(&row_id) && is_linked).then_some(row_id)
    }

    /// Says why a wait on a row ID will never end by itself, or `None` when it can.
    pub fn warning(&self, item: &Item) -> Option<String> {
        let row_id = item.attention.waiting_on.as_deref().filter(|text| is_row_id(text))?;
        if self.find(&item.item_ref, row_id).is_some() {
            return None;
        }
        let is_linked = self
            .0
            .iter()
            .any(|task| !task.is_done && task.item_ref != item.item_ref && task.has_row(row_id));
        Some(if is_linked {
            let id = item.item_ref.short();
            format!(
                "several open tasks link to {row_id}, so none of them ends this wait. \
                 To choose one, use its number: donna wait {id} <number>"
            )
        } else {
            format!("no other task links to {row_id}, so this wait will not end by itself")
        })
    }

    /// How the item's wait on a task ended, or `None` while it goes on.
    pub fn release(&self, item: &Item) -> Option<Release> {
        let text = item.attention.waiting_on.as_deref()?;
        if let Some(task) = self.find(&item.item_ref, text) {
            return task.is_done.then_some(Release::Done);
        }
        // A wait on a task that never existed is refused, and no number is used twice.
        let is_gone = saved_ref(text).is_some_and(|blocker| self.get(&blocker).is_none());
        is_gone.then_some(Release::Deleted)
    }

    /// Whether `task` waits on `target`, directly or through other tasks.
    pub fn waits_on(&self, task: &TaskState, target: &ItemRef) -> bool {
        let mut task = task;
        // The limit ends the walk when a saved chain is already a loop.
        for _ in 0..self.0.len() {
            let text = task.waiting_on.as_deref();
            match text.and_then(|text| self.find(&task.item_ref, text)) {
                Some(next) if next.item_ref == *target => return true,
                Some(next) => task = next,
                None => return false,
            }
        }
        false
    }
}

/// The task that a saved wait names by its ref. A bare number is a note, because `wait` saves
/// a ref in full.
pub fn saved_ref(text: &str) -> Option<ItemRef> {
    ["task:", "doc:"].iter().any(|kind| text.starts_with(kind)).then(|| text.parse().ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(id: i64, link: Option<&str>, waiting_on: Option<&str>, is_done: bool) -> TaskState {
        TaskState {
            item_ref: ItemRef::Task(id),
            task: None,
            link: link.map(Into::into),
            rows: Vec::new(),
            waiting_on: waiting_on.map(Into::into),
            is_done,
        }
    }

    fn found(blockers: &Blockers, text: &str) -> Option<ItemRef> {
        blockers.find(&ItemRef::Task(1), text).map(|task| task.item_ref.clone())
    }

    #[test]
    fn a_blocker_is_a_ref_or_a_linked_row() {
        let blockers = Blockers::new(vec![
            task(1, Some("ENG-1"), None, false),
            task(2, Some("ENG-2"), None, true),
            task(3, Some("ENG-2"), None, false),
            task(4, Some("ENG-4"), None, false),
            task(5, Some("ENG-4"), None, false),
            task(6, Some("ENG-6"), None, true),
        ]);
        assert_eq!(found(&blockers, "task:2"), Some(ItemRef::Task(2)));
        // An open task counts before a finished one.
        assert_eq!(found(&blockers, "ENG-2"), Some(ItemRef::Task(3)));
        assert_eq!(found(&blockers, "ENG-6"), Some(ItemRef::Task(6)));
        // Itself, two open tasks, no such task, and people or events.
        for text in ["task:1", "ENG-1", "ENG-4", "ENG-9", "task:9", "3", "Sam", "task: x"] {
            assert_eq!(found(&blockers, text), None, "{text}");
        }
    }

    #[test]
    fn a_chain_is_followed_and_a_loop_ends() {
        let blockers = Blockers::new(vec![
            task(1, None, None, false),
            task(2, None, Some("task:1"), false),
            task(3, None, Some("task:2"), false),
            task(4, None, Some("task:5"), false),
            task(5, None, Some("task:4"), false),
        ]);
        let waits = |from, to| {
            blockers.waits_on(blockers.get(&ItemRef::Task(from)).unwrap(), &ItemRef::Task(to))
        };
        assert!(waits(2, 1) && waits(3, 1));
        assert!(!waits(1, 3) && !waits(4, 1));
    }
}
