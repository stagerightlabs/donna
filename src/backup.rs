//! The file that `export` writes and `import` reads.
//!
//! These types are separate from `Item`, so a change to the `--json` output can't break old
//! backups. When a release changes the fields, it raises `FORMAT` once, keeps the old types, and
//! converts each format to the next one.

use std::collections::{BTreeSet, HashSet};

use anyhow::{Context, Result, bail};
use jiff::Timestamp;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use crate::app::one_line;
use crate::item::{Attention, ItemRef, Project, Urgency};

const FORMAT: u32 = 3;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Backup {
    format: u32,
    /// Says which release wrote the file. Import ignores the value.
    donna_version: String,
    exported_at: Timestamp,
    pub tasks: Vec<TaskRecord>,
    pub docs: Vec<DocRecord>,
    pub attention: Vec<AttentionRecord>,
}

/// Everything in the database that a backup holds.
#[derive(Debug, Default, PartialEq)]
pub struct Records {
    pub tasks: Vec<TaskRecord>,
    pub docs: Vec<DocRecord>,
    pub attention: Vec<AttentionRecord>,
}

/// Formats 1 and 2 had no docs.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OldBackup<A> {
    #[serde(rename = "format")]
    _format: u32,
    donna_version: String,
    exported_at: Timestamp,
    tasks: Vec<OldTaskRecord>,
    attention: Vec<A>,
}

impl<A: Into<AttentionRecord>> From<OldBackup<A>> for Backup {
    fn from(old: OldBackup<A>) -> Self {
        let attention = old.attention.into_iter().map(Into::into).collect();
        Self {
            format: FORMAT,
            donna_version: old.donna_version,
            exported_at: old.exported_at,
            tasks: old.tasks.into_iter().map(Into::into).collect(),
            docs: Vec::new(),
            attention,
        }
    }
}

// Serde reads a missing `Option` as `None`. With `deserialize_with`, it is an error:
// an export always has every field, so a missing one means that the file is damaged.

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskRecord {
    pub id: i64,
    pub title: String,
    #[serde(deserialize_with = "Option::deserialize")]
    pub link: Option<String>,
    pub created_at: Timestamp,
    #[serde(deserialize_with = "Option::deserialize")]
    pub done_at: Option<Timestamp>,
    pub in_progress: bool,
    /// The number of the doc that it is attached to, which then has its attention record.
    #[serde(deserialize_with = "Option::deserialize")]
    pub doc: Option<i64>,
}

/// Formats 1 and 2 had no docs.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OldTaskRecord {
    id: i64,
    title: String,
    #[serde(deserialize_with = "Option::deserialize")]
    link: Option<String>,
    created_at: Timestamp,
    #[serde(deserialize_with = "Option::deserialize")]
    done_at: Option<Timestamp>,
    in_progress: bool,
}

impl From<OldTaskRecord> for TaskRecord {
    fn from(old: OldTaskRecord) -> Self {
        let OldTaskRecord { id, title, link, created_at, done_at, in_progress } = old;
        Self { id, title, link, created_at, done_at, in_progress, doc: None }
    }
}

/// A backup leaves out what identifies the files on this disk, because it means nothing on another.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocRecord {
    pub id: i64,
    pub path: String,
    pub title: String,
    pub created_at: Timestamp,
    #[serde(deserialize_with = "Option::deserialize")]
    pub done_at: Option<Timestamp>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub gone_at: Option<Timestamp>,
    pub in_progress: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttentionRecord {
    #[serde(rename = "ref")]
    pub item_ref: ItemRef,
    #[serde(deserialize_with = "Option::deserialize")]
    pub due: Option<Date>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub planned_for: Option<Date>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub attention_at: Option<Date>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub urgency: Option<Urgency>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub waiting_on: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub project: Option<Project>,
    pub last_touched: Timestamp,
    #[serde(deserialize_with = "Option::deserialize")]
    pub position: Option<i64>,
}

/// Format 1 had no projects and no order.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AttentionRecordV1 {
    #[serde(rename = "ref")]
    item_ref: ItemRef,
    #[serde(deserialize_with = "Option::deserialize")]
    due: Option<Date>,
    #[serde(deserialize_with = "Option::deserialize")]
    planned_for: Option<Date>,
    #[serde(deserialize_with = "Option::deserialize")]
    attention_at: Option<Date>,
    #[serde(deserialize_with = "Option::deserialize")]
    urgency: Option<Urgency>,
    #[serde(deserialize_with = "Option::deserialize")]
    waiting_on: Option<String>,
    last_touched: Timestamp,
}

impl From<AttentionRecordV1> for AttentionRecord {
    fn from(old: AttentionRecordV1) -> Self {
        let AttentionRecordV1 {
            item_ref,
            due,
            planned_for,
            attention_at,
            urgency,
            waiting_on,
            last_touched,
        } = old;
        // `parse` sets the position, which depends on the other tasks.
        let (project, position) = (None, None);
        Self {
            item_ref,
            due,
            planned_for,
            attention_at,
            urgency,
            waiting_on,
            project,
            last_touched,
            position,
        }
    }
}

impl AttentionRecord {
    pub fn new(item_ref: ItemRef, attention: Attention) -> Self {
        // Naming every field makes a new one a compile error here.
        let Attention {
            due,
            planned_for,
            attention_at,
            urgency,
            waiting_on,
            project,
            last_touched,
            position,
        } = attention;
        Self {
            item_ref,
            due,
            planned_for,
            attention_at,
            urgency,
            waiting_on,
            project,
            last_touched,
            position,
        }
    }

    pub fn attention(&self) -> Attention {
        Attention {
            due: self.due,
            planned_for: self.planned_for,
            attention_at: self.attention_at,
            urgency: self.urgency,
            waiting_on: self.waiting_on.clone(),
            project: self.project.clone(),
            last_touched: self.last_touched,
            position: self.position,
        }
    }
}

impl Backup {
    pub fn new(exported_at: Timestamp, records: Records) -> Self {
        let donna_version = env!("CARGO_PKG_VERSION").into();
        let Records { tasks, docs, attention } = records;
        Self { format: FORMAT, donna_version, exported_at, tasks, docs, attention }
    }

    /// Reads an export, and refuses one that is damaged or that this version can't read whole.
    pub fn parse(text: &str) -> Result<Self> {
        #[derive(Deserialize)]
        struct Header {
            format: u32,
        }
        // Read the format by itself, or a newer file would fail on its first new field.
        let header: Header = serde_json::from_str(text).context("not a complete Donna export")?;
        const DAMAGED: &str = "the export is damaged";
        let backup: Self = match header.format {
            1 => {
                let old: OldBackup<AttentionRecordV1> =
                    serde_json::from_str(text).context(DAMAGED)?;
                let mut backup = Self::from(old);
                backup.put_in_order();
                backup
            }
            2 => {
                let old: OldBackup<AttentionRecord> =
                    serde_json::from_str(text).context(DAMAGED)?;
                old.into()
            }
            FORMAT => serde_json::from_str(text).context(DAMAGED)?,
            newer if newer > FORMAT => {
                bail!("the export is from a newer Donna (format {newer}, this one knows {FORMAT})")
            }
            unknown => bail!("the export has an unknown format: {unknown}"),
        };
        backup.check().context(DAMAGED)?;
        Ok(backup)
    }

    /// Orders the open tasks as the database migration does: by deadline, then age.
    fn put_in_order(&mut self) {
        let open = self.open_refs();
        let mut records: Vec<_> =
            self.attention.iter_mut().filter(|record| open.contains(&record.item_ref)).collect();
        records.sort_by_key(|record| (record.due.is_none(), record.due, record.item_ref.clone()));
        for (record, position) in records.into_iter().zip(1..) {
            record.position = Some(position);
        }
    }

    fn open_refs(&self) -> BTreeSet<ItemRef> {
        let open = self.tasks.iter().filter(|task| task.done_at.is_none() && task.doc.is_none());
        let docs = self.docs.iter().filter(|doc| doc.done_at.is_none());
        open.map(|task| ItemRef::Task(task.id))
            .chain(docs.map(|doc| ItemRef::Doc(doc.id)))
            .collect()
    }

    /// Finds what the database would hide or accept in silence.
    fn check(&self) -> Result<()> {
        let mut items = HashSet::new();
        for task in &self.tasks {
            let item_ref = ItemRef::Task(task.id);
            if task.id <= 0 {
                bail!("{item_ref} is not a valid task number");
            }
            if !is_clean_line(&task.title) {
                bail!("the title of {item_ref} is not one line of text");
            }
            if task.link.as_ref().is_some_and(|l| l.is_empty() || l.contains(char::is_control)) {
                bail!("the link of {item_ref} is not one line of text");
            }
            if !items.insert(item_ref.to_string()) {
                bail!("{item_ref} is there twice");
            }
        }
        for doc in &self.docs {
            let item_ref = ItemRef::Doc(doc.id);
            if doc.id <= 0 {
                bail!("{item_ref} is not a valid doc number");
            }
            if !is_clean_line(&doc.title) {
                bail!("the title of {item_ref} is not one line of text");
            }
            if !doc.path.starts_with('/') || doc.path.contains(char::is_control) {
                bail!("the path of {item_ref} is not a full path");
            }
            if doc.gone_at.is_some() && doc.done_at.is_none() {
                bail!("{item_ref} is open but has no files");
            }
            if !items.insert(item_ref.to_string()) {
                bail!("{item_ref} is there twice");
            }
        }
        let (mut attached, mut with_task) = (HashSet::new(), HashSet::new());
        for (task, doc) in self.tasks.iter().filter_map(|task| Some((task, task.doc?))) {
            let (task, doc) = (ItemRef::Task(task.id), ItemRef::Doc(doc));
            if !items.contains(&doc.to_string()) {
                bail!("{task} is attached to {doc}, which is not there");
            }
            if !with_task.insert(doc.to_string()) {
                bail!("{doc} has two tasks");
            }
            attached.insert(task);
        }
        let mut attention = HashSet::new();
        for record in &self.attention {
            let item_ref = &record.item_ref;
            if record.waiting_on.as_ref().is_some_and(|who| !is_clean_line(who)) {
                bail!("what {item_ref} waits on is not one line of text");
            }
            if !items.contains(&item_ref.to_string()) {
                bail!("{item_ref} has an attention record but no item");
            }
            if !attention.insert(item_ref.to_string()) {
                bail!("{item_ref} has two attention records");
            }
        }
        // An item without a record would never be listed.
        if let Some(item_ref) = items.difference(&attention).min() {
            bail!("{item_ref} has no attention record");
        }
        let open = self.open_refs();
        let mut positions = HashSet::new();
        for AttentionRecord { item_ref, position, .. } in &self.attention {
            match position {
                // An open doc with no position is hidden, because its folder is not a source.
                None if open.contains(item_ref) && matches!(item_ref, ItemRef::Task(_)) => {
                    bail!("{item_ref} has no position")
                }
                Some(_) if attached.contains(item_ref) => {
                    bail!("{item_ref} is attached to a doc but has a position")
                }
                Some(_) if !open.contains(item_ref) => {
                    bail!("{item_ref} is finished but has a position")
                }
                Some(position) if !positions.insert(position) => {
                    bail!("{item_ref} has the same position as another item")
                }
                _ => {}
            }
        }
        Ok(())
    }
}

fn is_clean_line(text: &str) -> bool {
    !text.is_empty() && one_line(text) == text
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn sample() -> Value {
        serde_json::from_str(include_str!("../tests/data/export-v3.json")).unwrap()
    }

    /// The error after `change` damages a good export.
    fn error(change: impl FnOnce(&mut Value)) -> String {
        let mut value = sample();
        change(&mut value);
        format!("{:#}", Backup::parse(&value.to_string()).unwrap_err())
    }

    fn remove(value: &mut Value, field: &str) {
        value.as_object_mut().unwrap().remove(field).unwrap();
    }

    #[test]
    fn refuses_formats_it_does_not_know() {
        let newer = error(|v| {
            v["format"] = json!(99);
            v["projects"] = json!([]);
        });
        assert!(newer.contains("newer Donna (format 99"), "{newer}");
        assert!(error(|v| v["format"] = json!(0)).contains("unknown format"));
        assert!(error(|v| remove(v, "format")).contains("not a complete Donna export"));
    }

    #[test]
    fn format_1_has_no_projects_and_no_order() {
        let text = include_str!("../tests/data/export-v1.json");
        let backup = Backup::parse(text).unwrap();
        assert_eq!((backup.format, backup.tasks.len(), backup.attention.len()), (FORMAT, 3, 3));
        assert!(backup.attention.iter().all(|record| record.project.is_none()));
        let positions: Vec<_> = backup.attention.iter().map(|record| record.position).collect();
        assert_eq!(positions, [Some(1), None, Some(2)]);
        assert!(backup.attention[0].due.is_some() && backup.attention[0].waiting_on.is_some());

        let mut mixed = sample();
        mixed["format"] = json!(1);
        let error = format!("{:#}", Backup::parse(&mixed.to_string()).unwrap_err());
        assert!(error.contains("unknown field"), "{error}");
    }

    #[test]
    fn format_2_has_no_docs() {
        let text = include_str!("../tests/data/export-v2.json");
        let backup = Backup::parse(text).unwrap();
        assert_eq!((backup.format, backup.tasks.len(), backup.docs.len()), (FORMAT, 3, 0));
        assert_eq!(backup.attention[0].position, Some(2));
        let mut mixed = sample();
        mixed["format"] = json!(2);
        let error = format!("{:#}", Backup::parse(&mixed.to_string()).unwrap_err());
        assert!(error.contains("unknown field `docs`"), "{error}");
    }

    #[test]
    fn refuses_a_file_that_is_not_whole() {
        let text = sample().to_string();
        for text in ["", "[]", &text[..text.len() - 1]] {
            let error = format!("{:#}", Backup::parse(text).unwrap_err());
            assert!(error.contains("not a complete Donna export"), "{error}");
        }
    }

    #[test]
    fn refuses_missing_and_unknown_fields() {
        for list in ["tasks", "docs", "attention"] {
            let fields: Vec<_> = sample()[list][0].as_object().unwrap().keys().cloned().collect();
            for field in fields {
                let error = error(|v| remove(&mut v[list][0], &field));
                assert!(error.contains(&format!("missing field `{field}`")), "{error}");
            }
            assert!(error(|v| v[list][0]["dew"] = json!(null)).contains("unknown field `dew`"));
        }
        assert!(error(|v| remove(v, "donna_version")).contains("missing field"));
    }

    #[test]
    fn names_the_task_at_fault() {
        let copy_first = |v: &mut Value, list: &str| {
            let first = v[list][0].clone();
            v[list].as_array_mut().unwrap().push(first);
        };
        let cases = [
            (error(|v| v["tasks"][0]["id"] = json!(0)), "task:0 is not a valid task number"),
            (error(|v| v["tasks"][0]["title"] = json!("")), "the title of task:1 "),
            (error(|v| v["tasks"][0]["title"] = json!("a\nb")), "the title of task:1 "),
            (error(|v| v["tasks"][0]["link"] = json!("a\u{1b}")), "the link of task:1 "),
            (error(|v| v["attention"][0]["waiting_on"] = json!(" ")), "what task:1 waits on"),
            (error(|v| v["attention"][0]["position"] = json!(null)), "task:1 has no position"),
            (error(|v| v["attention"][1]["position"] = json!(3)), "task:2 is finished but"),
            (error(|v| v["attention"][0]["position"] = json!(1)), "same position as another"),
            (error(|v| v["docs"][0]["id"] = json!(-1)), "doc:-1 is not a valid doc number"),
            (error(|v| v["docs"][0]["title"] = json!("")), "the title of doc:1 "),
            (error(|v| v["docs"][0]["path"] = json!("kite.md")), "the path of doc:1 "),
            (error(|v| v["docs"][1]["done_at"] = json!(null)), "doc:2 is open but has no files"),
            (error(|v| v["tasks"][3]["doc"] = json!(9)), "attached to doc:9, which is not there"),
            (error(|v| v["tasks"][0]["doc"] = json!(4)), "doc:4 has two tasks"),
            (error(|v| copy_first(v, "docs")), "doc:1 is there twice"),
            (error(|v| copy_first(v, "tasks")), "task:1 is there twice"),
            (error(|v| copy_first(v, "attention")), "task:1 has two attention records"),
            (error(|v| _ = v["tasks"].as_array_mut().unwrap().remove(0)), "task:1 has an att"),
            (error(|v| _ = v["attention"].as_array_mut().unwrap().remove(0)), "task:1 has no att"),
        ];
        for (error, expected) in cases {
            assert!(error.contains(expected), "{expected}: {error}");
        }
    }
}
