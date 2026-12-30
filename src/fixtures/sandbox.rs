//! Writes a full `DONNA_HOME` of invented data.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use jiff::ZonedDateTime;

use super::{first, tasks};
use crate::item::ItemRef;
use crate::paths::Paths;
use crate::sources::Sources;
use crate::store::Store;

/// The file that marks a folder as a sandbox, which is safe to overwrite.
pub const MARKER: &str = ".donna-sandbox";

const PLAN: &str = "# Build a kite\n\n1. Find two sticks.\n2. Wait for wind.\n";

/// Replaces the sandbox in `dir`. Refuses a folder that holds anything else.
/// Returns the number of tasks, which is never less than the named cases.
pub fn write(dir: &Path, seed: u64, count: usize, now: &ZonedDateTime) -> Result<usize> {
    fs::create_dir_all(dir).with_context(|| format!("could not create {}", dir.display()))?;
    let dir = &dir.canonicalize()?;
    let marker = dir.join(MARKER);
    if !marker.is_file() && fs::read_dir(dir)?.next().is_some() {
        bail!("{} is not empty and is not a sandbox", dir.display());
    }
    fs::write(&marker, "Donna's sandbox generator can overwrite this folder.\n")?;

    let paths = Paths::in_home(dir.into())?;
    for suffix in ["", "-wal", "-shm"] {
        let mut file = paths.database.clone().into_os_string();
        file.push(suffix);
        match fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(e).with_context(|| format!("could not remove {}", file.display()));
            }
            _ => {}
        }
    }
    let hedge = dir.join("plans/garden-2-hedge.md");
    let plan = dir.join("kite.md");
    fs::write(&plan, PLAN)?;

    write_plans(&dir.join("plans"), &paths)?;

    let items = tasks(seed, count, now);
    let mut store = Store::open(&paths.database)?;
    for item in &items {
        // One link of each kind: a file, a row ID and a URL. The row ID and the last path are of
        // plans, so those tasks are attached to a doc.
        let link = match item.item_ref {
            ItemRef::Task(1) => plan.to_str(),
            ItemRef::Task(3) => Some("DEMO-12"),
            ItemRef::Task(5) => hedge.to_str(),
            ItemRef::Task(8) => Some("https://example.test/taps/how-to-fix-a-dripping-tap"),
            _ => None,
        };
        let added = store.add_task(&item.title, link, item.created_at, &item.attention)?;
        store.update_item(&added.item_ref, |saved| {
            saved.progress = item.progress;
            Ok(())
        })?;
        if let Some(done_at) = item.done_at {
            store.finish_item(&added.item_ref, done_at)?;
        }
    }
    let first = first(now);
    store.reorder(|items| {
        let mut order: Vec<_> = items.into_iter().map(|item| item.item_ref).collect();
        // The sort is stable, so the other items keep their order.
        order.sort_by_key(|item| first.iter().position(|i| i == item).unwrap_or(first.len()));
        Ok(order)
    })?;
    Ok(items.len())
}

/// A plan file for each way that Donna can find one, and two files that are no plans.
const PLANS: [(&str, &str); 8] = [
    (
        "demo-12-shed/demo-12-pr1.md",
        "# Clear the shed\n\n### Step 1: Empty it\n\n**Status**: Done.\n",
    ),
    (
        "demo-12-shed/demo-12-pr2.md",
        "# Paint the shed\n\n### Step 1: Buy paint\n\n**Status**: In progress, one tin left.\n\n\
         ### Step 2: Paint\n\n**Status**: Not started. Blocked by Step 1.\n",
    ),
    ("demo-12-shed/colors.md", "# Colors\n\nBlue or green. This is a note, not a plan.\n"),
    ("picnic/picnic.md", "# Hold a picnic\n\n**Status:** Waiting for the sun.\n"),
    ("garden-2-hedge.md", "# Plant a hedge\n\n**Status**: Not started.\n"),
    ("garden-10-pond.md", "# Dig a pond\n\n**Status**: Blocked by the hedge.\n"),
    ("no-heading.md", "**Status**: Not started.\n"),
    ("reading-list.md", "# Reading list\n\nA note with no status.\n"),
];

/// Replaces the plans, and makes their folder the only source.
fn write_plans(folder: &Path, paths: &Paths) -> Result<()> {
    if folder.exists() {
        fs::remove_dir_all(folder)?;
    }
    for (name, text) in PLANS {
        let file = folder.join(name);
        fs::create_dir_all(file.parent().context("a plan is in a folder")?)?;
        fs::write(file, text)?;
    }
    if paths.sources.exists() {
        fs::remove_file(&paths.sources)?;
    }
    Sources::open(&paths.sources)?.add_folder(folder.to_str().context("not valid UTF-8")?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_the_generated_tasks_and_can_run_again() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("new/sandbox");
        let now = ZonedDateTime::now();
        for (seed, count) in [(1, 40), (2, 25)] {
            assert_eq!(write(&home, seed, count, &now).unwrap(), count);
            let store = Store::open(&home.join("donna.db")).unwrap();
            for mut item in tasks(seed, count, &now) {
                let saved = store.item(&item.item_ref).unwrap().unwrap();
                item.link = saved.link.clone();
                item.attention.position = saved.attention.position;
                assert_eq!(saved, item);
            }
            assert_eq!(store.item(&ItemRef::Task(count as i64 + 1)).unwrap(), None);
        }
    }

    #[test]
    fn the_order_is_not_the_order_of_the_ids() {
        let dir = tempfile::tempdir().unwrap();
        let now = ZonedDateTime::now();
        write(dir.path(), 1, 0, &now).unwrap();
        let open = Store::open(&dir.path().join("donna.db")).unwrap().open_items().unwrap();
        let order: Vec<_> = open.into_iter().map(|item| item.item_ref).collect();
        let first = first(&now);
        assert!(!first.is_sorted());
        assert_eq!(order[..first.len()], first);
        assert!(order[first.len()..].is_sorted());
    }

    #[test]
    fn refuses_a_folder_that_is_not_a_sandbox() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("donna.db"), "real data").unwrap();
        assert!(write(dir.path(), 1, 20, &ZonedDateTime::now()).is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        assert_eq!(fs::read_to_string(dir.path().join("donna.db")).unwrap(), "real data");
    }
}
