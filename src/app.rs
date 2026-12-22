//! What each command does. The CLI and the later TUI both call this.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use jiff::{Timestamp, Unit};

use crate::item::{Item, ItemRef};
use crate::paths::Paths;
use crate::store::Store;

pub struct App {
    store: Store,
}

impl App {
    pub fn open(paths: &Paths) -> Result<Self> {
        Ok(Self { store: Store::open(&paths.database)? })
    }

    pub fn add(&mut self, title: &str, link: Option<&str>) -> Result<Item> {
        let title = one_line(title);
        if title.is_empty() {
            bail!("a task needs a title");
        }
        let link = link.map(stored_link).transpose()?;
        self.store.add_task(&title, link.as_deref(), now()?)
    }

    pub fn list(&self) -> Result<Vec<Item>> {
        self.store.open_tasks()
    }

    pub fn show(&self, item_ref: &ItemRef) -> Result<Item> {
        self.store.task(item_ref)?.with_context(|| format!("{item_ref} does not exist"))
    }

    /// Returns the item, and false when it was already done.
    pub fn done(&mut self, item_ref: &ItemRef) -> Result<(Item, bool)> {
        let changed = self.store.finish_task(item_ref, now()?)?;
        Ok((self.show(item_ref)?, changed))
    }

    /// The files that `open` can show for an item. Fails when there are none.
    pub fn files(&self, item_ref: &ItemRef) -> Result<Vec<PathBuf>> {
        let link = self.show(item_ref)?.link;
        match (link.as_deref().and_then(linked_file), link) {
            (Some(path), _) => Ok(vec![path]),
            (None, Some(link)) => bail!("{item_ref} links to {link}, which is not a file here"),
            (None, None) => bail!("{item_ref} has no file to open"),
        }
    }
}

/// The file that a link names, when it exists.
fn linked_file(link: &str) -> Option<PathBuf> {
    let path = match link.strip_prefix("~/") {
        Some(rest) => dirs::home_dir()?.join(rest),
        None => PathBuf::from(link),
    };
    // A relative path would depend on the folder where the command runs.
    (path.is_absolute() && path.is_file()).then_some(path)
}

fn now() -> Result<Timestamp> {
    Ok(Timestamp::now().round(Unit::Second)?)
}

/// Keeps line breaks and terminal escape codes out of the lists that print a title.
fn one_line(text: &str) -> String {
    let text = text.replace(char::is_control, " ");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A link is plain text, except that the path of a file becomes absolute.
/// Otherwise it would work only from the folder where the task was added.
fn stored_link(link: &str) -> Result<String> {
    let link = link.trim();
    if link.is_empty() || link.contains(char::is_control) {
        bail!("a link must be one line of text");
    }
    if Path::new(link).is_file() {
        let path = std::path::absolute(link)?;
        return Ok(path.to_str().context("the path is not valid UTF-8")?.to_owned());
    }
    Ok(link.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_one_clean_line() {
        assert_eq!(one_line("  call\n\tthe  printer "), "call the printer");
        assert_eq!(one_line("a\u{1b}[31mb"), "a [31mb");
        assert_eq!(one_line(" \n "), "");
    }

    #[test]
    fn links_stay_as_typed_unless_they_are_files() {
        for link in ["ENG-245", "https://example.test/a?b=c", "missing/plan.md"] {
            assert_eq!(stored_link(link).unwrap(), link);
        }
        let file = stored_link("Cargo.toml").unwrap();
        assert!(Path::new(&file).is_absolute() && file.ends_with("/Cargo.toml"), "{file}");
        assert!(stored_link(" ").is_err());
        assert!(stored_link("a\nb").is_err());
    }
}
