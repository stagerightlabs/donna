//! Reads tasks, or titles for new ones, from the text in a pipe.

use crate::app::one_line;
use crate::item::ItemRef;

/// The tasks that `text` names, in its order and each one once. A line names a task when it is a
/// row, such as `  8.  P1  home: Fix the tap`, or when the whole line is a number or a ref.
/// Lists also print headings, counts and blank lines, so every other line is skipped.
pub fn read_refs(text: &str) -> Vec<ItemRef> {
    unique(text.lines().filter_map(read_line))
}

/// The title on each line that is not blank. Nothing else is removed, such as a `- ` or a number
/// at the start, because a guess could damage a title.
pub fn read_titles(text: &str) -> Vec<String> {
    text.lines().map(one_line).filter(|title| !title.is_empty()).collect()
}

/// Keeps the first of each.
pub fn unique(refs: impl IntoIterator<Item = ItemRef>) -> Vec<ItemRef> {
    let mut found = Vec::new();
    for item_ref in refs {
        if !found.contains(&item_ref) {
            found.push(item_ref);
        }
    }
    found
}

fn read_line(line: &str) -> Option<ItemRef> {
    let line = line.trim();
    if let Ok(item_ref) = line.parse() {
        return Some(item_ref);
    }
    // The period tells a row from a count, such as `2 done`.
    let number = line.split_whitespace().next()?.strip_suffix('.')?;
    let is_row = number.starts_with("doc:") || number.bytes().all(|b| b.is_ascii_digit());
    number.parse().ok().filter(|_| is_row)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(text: &str) -> Vec<String> {
        read_refs(text).iter().map(ItemRef::short).collect()
    }

    #[test]
    fn rows_numbers_and_refs_name_tasks() {
        assert_eq!(ids("  8.  P1  home: Fix the dripping tap\n 12.  Buy milk\n"), ["8", "12"]);
        assert_eq!(ids("8\ntask:9\r\n  10  \n11."), ["8", "9", "10", "11"]);
        assert_eq!(ids("3\n1\ntask:3\n  1.  Again"), ["3", "1"]);
        assert_eq!(ids("  doc:3.  P1  A plan\n      3.  Buy milk\ndoc:4"), ["doc:3", "3", "doc:4"]);
        assert_eq!(ids("eng-245\n  1.  Paint  ENG-1"), ["ENG-245", "1"]);
    }

    #[test]
    fn each_line_is_a_title() {
        assert_eq!(read_titles("Buy milk\r\n\n  \t\n  Call\tSam \n"), ["Buy milk", "Call Sam"]);
        assert_eq!(
            read_titles("- [ ] Buy milk\n1. Call Sam\n-"),
            ["- [ ] Buy milk", "1. Call Sam", "-"]
        );
        assert!(read_titles(" \n\u{1b}\n").is_empty());
    }

    #[test]
    fn other_lines_are_skipped() {
        for line in [
            "",
            "  TODAY  2",
            "  2 done",
            "  1 later · 1 snoozed",
            "  Nothing matches.",
            "8 9",
            "P1.",
            "p1",
            "0.",
            "-3.",
            "task:8.",
            "8.5 litres",
            "ENG-245 is late",
            "[ref] 8.",
            "{\"items\":[]}",
        ] {
            assert!(ids(line).is_empty(), "{line:?}");
        }
    }
}
