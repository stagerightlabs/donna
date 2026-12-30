//! The types that every source and command shares.

use std::fmt;
use std::str::FromStr;

use crate::print::is_row_id;
use clap::ValueEnum;
use jiff::Timestamp;
use jiff::civil::Date;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The key of an item, such as `task:12`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ItemRef {
    Task(i64),
    /// A markdown plan. The number belongs to the item, so it survives a rename of the file.
    Doc(i64),
    /// A row ID such as `ENG-245`, as typed. The store finds the item that it means, so an item
    /// never has this ref.
    Row(String),
}

impl ItemRef {
    /// The form that lists print. The commands accept it too.
    pub fn short(&self) -> String {
        match self {
            Self::Task(id) => id.to_string(),
            Self::Doc(_) | Self::Row(_) => self.to_string(),
        }
    }
}

impl fmt::Display for ItemRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Task(id) => write!(f, "task:{id}"),
            Self::Doc(id) => write!(f, "doc:{id}"),
            Self::Row(row_id) => f.write_str(row_id),
        }
    }
}

impl FromStr for ItemRef {
    type Err = String;

    /// Accepts `task:12`, or `12` as a short form, `doc:12`, and a row ID in any case.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if text.parse::<Place>().is_ok() {
            return Err(format!(
                "{text} is a place in the order, not a task. \
                 Use the number at the start of the row."
            ));
        }
        let row_id = text.to_uppercase();
        if is_row_id(&row_id) {
            return Ok(Self::Row(row_id));
        }
        let (kind, digits): (fn(i64) -> Self, _) = match text.strip_prefix("doc:") {
            Some(digits) => (Self::Doc, digits),
            None => (Self::Task, text.strip_prefix("task:").unwrap_or(text)),
        };
        match digits.parse::<i64>() {
            Ok(id) if id > 0 && digits.bytes().all(|b| b.is_ascii_digit()) => Ok(kind(id)),
            _ => {
                Err("expected a task number, such as 12, a doc, such as doc:12, or a row ID".into())
            }
        }
    }
}

impl Serialize for ItemRef {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for ItemRef {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?.parse().map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Urgency {
    Soon,
    Later,
}

impl Urgency {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Soon => "soon",
            Self::Later => "later",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Progress {
    NotStarted,
    InProgress,
    InQa,
}

/// A place in the order of a list, such as `p1` for the first one. It never names an item,
/// because the item in a place changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place(pub usize);

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "P{}", self.0)
    }
}

impl FromStr for Place {
    type Err = String;

    /// The `p` is required, so a place can't be mixed up with a ref.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let digits = text.strip_prefix(['p', 'P']).unwrap_or_default();
        match digits.parse() {
            Ok(place) if place > 0 && digits.bytes().all(|b| b.is_ascii_digit()) => Ok(Self(place)),
            _ => Err("expected a place such as p1".into()),
        }
    }
}

/// The name of a project, in lowercase. A project exists while an item has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Project(String);

impl Project {
    const MAX_LENGTH: usize = 20;
}

impl fmt::Display for Project {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for Project {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let name = text.trim().to_lowercase();
        let is_valid = name.chars().count() <= Self::MAX_LENGTH
            && name.starts_with(char::is_alphabetic)
            && name.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_');
        if is_valid {
            Ok(Self(name))
        } else {
            Err(format!(
                "a project is one word of up to {} letters, digits, - or _, \
                 and starts with a letter",
                Self::MAX_LENGTH
            ))
        }
    }
}

impl<'de> Deserialize<'de> for Project {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?.parse().map_err(serde::de::Error::custom)
    }
}

/// What Donna knows about an item beyond its source.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Attention {
    pub due: Option<Date>,
    /// The day it was chosen for. An unfinished item keeps the day, which shows it is left over.
    pub planned_for: Option<Date>,
    /// The day the item should come back. A future day is a snooze.
    pub attention_at: Option<Date>,
    pub urgency: Option<Urgency>,
    /// A person or event.
    pub waiting_on: Option<String>,
    pub project: Option<Project>,
    pub last_touched: Timestamp,
    /// The place in the one order that all open items share. A finished item has none.
    /// Lists number their own items from 1, so this number means nothing to a reader.
    #[serde(skip)]
    pub position: Option<i64>,
}

impl Attention {
    /// The record of an item that nobody has triaged.
    pub fn new(last_touched: Timestamp) -> Self {
        Self {
            due: None,
            planned_for: None,
            attention_at: None,
            urgency: None,
            waiting_on: None,
            project: None,
            last_touched,
            position: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AttachedTask {
    #[serde(rename = "ref")]
    pub item_ref: ItemRef,
    /// What names the doc: a path or a row ID.
    pub link: Option<String>,
}

impl Item {
    /// The row ID that the item, or its task, links to.
    pub fn row_id(&self) -> Option<&str> {
        let link = self.task.as_ref().map_or(&self.link, |task| &task.link);
        link.as_deref().filter(|link| is_row_id(link))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Item {
    #[serde(rename = "ref")]
    pub item_ref: ItemRef,
    pub title: String,
    /// For a doc, the path of its file or folder.
    pub link: Option<String>,
    /// The task that is attached to a doc. The doc then has its title.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<AttachedTask>,
    pub created_at: Timestamp,
    pub done_at: Option<Timestamp>,
    pub progress: Progress,
    #[serde(flatten)]
    pub attention: Attention,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_is_one_lowercase_word() {
        for (text, name) in [
            ("Garden", "garden"),
            (" kite-2_b ", "kite-2_b"),
            ("Été", "été"),
            ("ENG-245", "eng-245"),
        ] {
            assert_eq!(text.parse::<Project>().unwrap().to_string(), name);
        }
        assert!("a".repeat(20).parse::<Project>().is_ok());
        for text in ["", "two words", "2nd", "-a", "a:b", "a\u{1b}", &"a".repeat(21)] {
            assert!(text.parse::<Project>().is_err(), "{text:?}");
        }
    }

    #[test]
    fn a_place_is_never_a_ref() {
        assert_eq!("p1".parse(), Ok(Place(1)));
        assert_eq!("P12".parse(), Ok(Place(12)));
        for text in ["", "p", "p0", "1", "p-1", "p+1", "pp1", "p1x"] {
            assert!(text.parse::<Place>().is_err(), "{text:?}");
        }
        assert!("p1".parse::<ItemRef>().unwrap_err().contains("not a task"));
    }

    #[test]
    fn parses_refs() {
        for text in ["task:12", "12"] {
            assert_eq!(text.parse(), Ok(ItemRef::Task(12)));
        }
        assert_eq!(ItemRef::Task(12).short().parse(), Ok(ItemRef::Task(12)));
        assert_eq!(ItemRef::Task(12).to_string(), "task:12");
        assert_eq!("doc:12".parse(), Ok(ItemRef::Doc(12)));
        assert_eq!("eng-12".parse(), Ok(ItemRef::Row("ENG-12".into())));
        assert_eq!(
            (ItemRef::Doc(12).short(), ItemRef::Doc(12).to_string()),
            ("doc:12".into(), "doc:12".into())
        );
        for text in ["", "task:", "0", "-1", "+1", "task:1x", "doc:", "doc:0", "doc:task:1"] {
            assert!(text.parse::<ItemRef>().is_err(), "{text:?}");
        }
    }
}
