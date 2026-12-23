//! The types that every source and command shares.

use std::fmt;
use std::str::FromStr;

use clap::ValueEnum;
use jiff::Timestamp;
use jiff::civil::Date;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The key of an item, such as `task:12`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemRef {
    Task(i64),
}

impl ItemRef {
    /// The form that lists print. The commands accept it too.
    pub fn short(&self) -> String {
        match self {
            Self::Task(id) => id.to_string(),
        }
    }
}

impl fmt::Display for ItemRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Task(id) => write!(f, "task:{id}"),
        }
    }
}

impl FromStr for ItemRef {
    type Err = String;

    /// Accepts `task:12`, or `12` as a short form.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let digits = text.strip_prefix("task:").unwrap_or(text);
        match digits.parse::<i64>() {
            Ok(id) if id > 0 && digits.bytes().all(|b| b.is_ascii_digit()) => Ok(Self::Task(id)),
            _ => Err("expected a ref such as task:12".into()),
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
    pub last_touched: Timestamp,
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
            last_touched,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Item {
    #[serde(rename = "ref")]
    pub item_ref: ItemRef,
    pub title: String,
    pub link: Option<String>,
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
    fn parses_refs() {
        for text in ["task:12", "12"] {
            assert_eq!(text.parse(), Ok(ItemRef::Task(12)));
        }
        assert_eq!(ItemRef::Task(12).short().parse(), Ok(ItemRef::Task(12)));
        assert_eq!(ItemRef::Task(12).to_string(), "task:12");
        for text in ["", "task:", "0", "-1", "+1", "ENG-245", "task:1x"] {
            assert!(text.parse::<ItemRef>().is_err(), "{text:?}");
        }
    }
}
