//! The types that every source and command shares.

use std::fmt;
use std::str::FromStr;

use jiff::Timestamp;
use serde::{Serialize, Serializer};

/// The key of an item, such as `task:12`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemRef {
    Task(i64),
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

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Item {
    #[serde(rename = "ref")]
    pub item_ref: ItemRef,
    pub title: String,
    pub link: Option<String>,
    pub created_at: Timestamp,
    pub done_at: Option<Timestamp>,
    pub last_touched: Timestamp,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_refs() {
        for text in ["task:12", "12"] {
            assert_eq!(text.parse(), Ok(ItemRef::Task(12)));
        }
        assert_eq!(ItemRef::Task(12).to_string(), "task:12");
        for text in ["", "task:", "0", "-1", "+1", "ENG-245", "task:1x"] {
            assert!(text.parse::<ItemRef>().is_err(), "{text:?}");
        }
    }
}
