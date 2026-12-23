//! Writes a full `DONNA_HOME` of invented data.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use jiff::ZonedDateTime;

use super::{first, tasks};
use crate::item::ItemRef;
use crate::paths::Paths;
use crate::store::Store;

/// The file that marks a folder as a sandbox, which is safe to overwrite.
pub const MARKER: &str = ".donna-sandbox";

const CONFIG: &str = "viewer = [\"leaf\"]\n";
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
    fs::write(&paths.config, CONFIG)?;
    let plan = dir.join("kite.md");
    fs::write(&plan, PLAN)?;

    let items = tasks(seed, count, now);
    let mut store = Store::open(&paths.database)?;
    for item in &items {
        // One link of each kind. `donna open` can show the file.
        let link = match item.item_ref {
            ItemRef::Task(1) => plan.to_str(),
            ItemRef::Task(3) => Some("DEMO-12"),
            ItemRef::Task(8) => Some("https://example.test/taps/how-to-fix-a-dripping-tap"),
            ItemRef::Task(_) => None,
        };
        let added = store.add_task(&item.title, link, item.created_at, &item.attention)?;
        store.update_task(&added.item_ref, |saved| {
            saved.progress = item.progress;
            Ok(())
        })?;
        if let Some(done_at) = item.done_at {
            store.finish_task(&added.item_ref, done_at)?;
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
                let saved = store.task(&item.item_ref).unwrap().unwrap();
                item.link = saved.link.clone();
                item.attention.position = saved.attention.position;
                assert_eq!(saved, item);
            }
            assert_eq!(store.task(&ItemRef::Task(count as i64 + 1)).unwrap(), None);
        }
    }

    #[test]
    fn the_order_is_not_the_order_of_the_ids() {
        let dir = tempfile::tempdir().unwrap();
        let now = ZonedDateTime::now();
        write(dir.path(), 1, 0, &now).unwrap();
        let open = Store::open(&dir.path().join("donna.db")).unwrap().open_tasks().unwrap();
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
