//! The places that items come from, other than Donna's own tasks. `sources.toml` lists them, and
//! people can edit it by hand, so a change here keeps their comments and layout.

use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, value};

use crate::item::Project;
use crate::paths::{expand_home, from_home, real_path};

const FOLDER: &str = "folder";
const PATH: &str = "path";
const PLAN_MARKERS: &str = "plan_markers";
const PROJECT: &str = "project";

const DEFAULT_MARKERS: [&str; 2] = ["**Status**:", "**Status:**"];

/// A folder that holds markdown plans.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Folder {
    /// The last part of the path, which is easier to type.
    pub name: String,
    /// In the form of `real_path`.
    pub path: PathBuf,
    /// False when it was moved or deleted, or its drive is not connected.
    pub exists: bool,
    /// What a line of a plan starts with, when the file says so. With an empty list, every
    /// markdown file is a plan.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan_markers: Option<Vec<String>>,
    /// The project that a new doc starts in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<Project>,
}

impl Folder {
    pub fn new(path: PathBuf, plan_markers: Option<Vec<String>>) -> Self {
        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
        Self { name, exists: path.is_dir(), path, plan_markers, project: None }
    }

    pub fn needs_marker(&self) -> bool {
        self.plan_markers.as_ref().is_none_or(|markers| !markers.is_empty())
    }

    /// The text after a marker, when a line with no spaces around it starts with one. Such a line
    /// makes its file a plan.
    pub fn status<'a>(&self, line: &'a str) -> Option<&'a str> {
        // The line can be in a list, and so can the marker.
        let after = |marker: &str| {
            let in_list = || line.strip_prefix("- ")?.trim_start().strip_prefix(marker);
            line.strip_prefix(marker).or_else(in_list).map(str::trim)
        };
        match &self.plan_markers {
            Some(markers) if !markers.is_empty() => markers.iter().find_map(|m| after(m)),
            _ => DEFAULT_MARKERS.into_iter().find_map(after),
        }
    }
}

pub struct Sources {
    file: PathBuf,
    document: DocumentMut,
    /// In the order of the file, so an index is the same in both.
    folders: Vec<Folder>,
}

impl Sources {
    /// Reads the file. A missing one means that there are no sources yet.
    pub fn open(file: &Path) -> Result<Self> {
        let text = match std::fs::read_to_string(file) {
            Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
            text => text.with_context(|| format!("could not read {}", file.display()))?,
        };
        Self::parse(file, &text).with_context(|| format!("{} has a mistake", file.display()))
    }

    fn parse(file: &Path, text: &str) -> Result<Self> {
        let document: DocumentMut = text.parse()?;
        // A misspelled name must not hide a source without a word.
        if let Some((key, _)) = document.iter().find(|(key, _)| *key != FOLDER) {
            bail!("it has \"{key}\", which this version does not know");
        }
        let mut sources = Self { file: file.into(), document, folders: Vec::new() };
        let Some(item) = sources.document.get(FOLDER) else { return Ok(sources) };
        let tables = item.as_array_of_tables().context("write a folder as [[folder]]")?;
        let folders = tables.iter().map(read_folder).collect::<Result<Vec<_>>>()?;
        for folder in folders {
            sources.check_overlap(&folder.path)?;
            sources.folders.push(folder);
        }
        Ok(sources)
    }

    pub fn folders(&self) -> &[Folder] {
        &self.folders
    }

    pub fn add_folder(&mut self, path: &str) -> Result<Folder> {
        let path = real_path(&expand_home(path))?;
        if !path.exists() {
            bail!("{} does not exist", path.display());
        }
        if !path.is_dir() {
            bail!("{} is not a folder", path.display());
        }
        self.check_overlap(&path)?;
        let text = path.to_str().context("the path is not valid UTF-8")?.to_owned();
        let mut table = Table::new();
        table[PATH] = value(from_home(text));
        let tables =
            self.document.entry(FOLDER).or_insert(Item::ArrayOfTables(ArrayOfTables::new()));
        tables.as_array_of_tables_mut().context("write a folder as [[folder]]")?.push(table);
        self.save()?;
        let folder = Folder::new(path, None);
        self.folders.push(folder.clone());
        Ok(folder)
    }

    /// Takes a folder off the list, by its name or its path. The folder itself does not change.
    pub fn remove(&mut self, name: &str) -> Result<Folder> {
        let path = real_path(&expand_home(name))?;
        let is_named = |folder: &Folder| folder.name == name;
        let named = self.folders.iter().filter(|folder| is_named(folder)).count();
        // A name comes first, or a folder with the same name here would hide it.
        let index = match named {
            0 => self.folders.iter().position(|folder| folder.path == path),
            1 => self.folders.iter().position(is_named),
            _ => bail!("{named} sources are named {name}. Use the path of the one to remove."),
        };
        let index = index.with_context(|| {
            format!("there is no source {name}. To see them all: donna source list")
        })?;
        if let Some(tables) = self.document[FOLDER].as_array_of_tables_mut() {
            tables.remove(index);
        }
        self.save()?;
        Ok(self.folders.remove(index))
    }

    /// A file in two sources would be two items.
    fn check_overlap(&self, path: &Path) -> Result<()> {
        // This compares whole parts, so `plans/a` is not inside `plans/ab`.
        for folder in &self.folders {
            let other = folder.path.display();
            if folder.path == path {
                bail!("{other} is already a source");
            }
            if path.starts_with(&folder.path) {
                bail!("{} is inside {other}, which is already a source", path.display());
            }
            if folder.path.starts_with(path) {
                bail!("{} holds {other}, which is already a source", path.display());
            }
        }
        Ok(())
    }

    /// Replaces the file in one step, so a crash can't leave half of it.
    fn save(&self) -> Result<()> {
        // The file can be a symlink to a folder of settings, and must stay one.
        let file = self.file.canonicalize().unwrap_or_else(|_| self.file.clone());
        let write = || -> Result<()> {
            let folder = file.parent().context("it is not in a folder")?;
            std::fs::create_dir_all(folder)?;
            let new = file.with_extension(format!("toml.{}.tmp", std::process::id()));
            let mut out = std::fs::File::create(&new)?;
            let saved = out
                .write_all(self.document.to_string().as_bytes())
                .and_then(|()| out.sync_all())
                .and_then(|()| std::fs::rename(&new, &file));
            if saved.is_err() {
                let _ = std::fs::remove_file(&new);
            }
            Ok(saved?)
        };
        write().with_context(|| format!("could not write {}", file.display()))
    }
}

fn read_folder(table: &Table) -> Result<Folder> {
    let known = [PATH, PLAN_MARKERS, PROJECT];
    if let Some((key, _)) = table.iter().find(|(key, _)| !known.contains(key)) {
        bail!("a [[folder]] has \"{key}\", which this version does not know");
    }
    let path = table.get(PATH).and_then(Item::as_str).context("a [[folder]] needs a path")?;
    let path = expand_home(path);
    if !path.is_absolute() {
        bail!("the path {} must start with / or ~/", path.display());
    }
    let markers = table.get(PLAN_MARKERS).map(read_markers).transpose()?;
    let project = table.get(PROJECT).map(read_project).transpose()?;
    Ok(Folder { project, ..Folder::new(real_path(&path)?, markers) })
}

fn read_project(item: &Item) -> Result<Project> {
    let name = item.as_str().with_context(|| format!("{PROJECT} must be a text"))?;
    name.parse().map_err(|e| anyhow!("{PROJECT} is \"{name}\", but {e}"))
}

fn read_markers(item: &Item) -> Result<Vec<String>> {
    let texts = item.as_array().and_then(|list| list.iter().map(|text| text.as_str()).collect());
    let texts: Vec<&str> =
        texts.with_context(|| format!("{PLAN_MARKERS} must be a list, such as [\"Status:\"]"))?;
    let read = |text: &str| {
        // Every line starts with an empty text.
        if text.trim().is_empty() {
            bail!("a text in {PLAN_MARKERS} is empty. For every markdown file, use an empty list");
        }
        if text.contains(char::is_control) {
            bail!("a text in {PLAN_MARKERS} is not one line of text");
        }
        Ok(text.trim_start().to_owned())
    };
    texts.into_iter().map(read).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A home with the folders `a`, `a/inner`, `ab` and `other/a`.
    fn home() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for folder in ["a/inner", "ab", "other/a"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        (dir, root)
    }

    fn text(path: PathBuf) -> String {
        path.to_str().unwrap().into()
    }

    #[test]
    fn a_folder_is_in_only_one_source() {
        let (_dir, root) = home();
        let file = root.join("new/sources.toml");
        let mut sources = Sources::open(&file).unwrap();
        assert!(sources.folders().is_empty() && !file.exists());
        assert_eq!(sources.add_folder(&text(root.join("a/"))).unwrap().name, "a");
        // The text starts the same, but it is another folder.
        sources.add_folder(&text(root.join("ab"))).unwrap();
        std::fs::write(root.join("file.md"), "").unwrap();
        for (path, error) in [
            ("ab/../a", "is already a source"),
            ("a/inner", "is inside"),
            ("", "holds"),
            ("missing", "does not exist"),
            ("file.md", "is not a folder"),
        ] {
            let message = sources.add_folder(&text(root.join(path))).unwrap_err().to_string();
            assert!(message.contains(error), "{path}: {message}");
        }
        assert_eq!(Sources::open(&file).unwrap().folders(), sources.folders());
        assert_eq!(sources.folders().len(), 2);
    }

    #[test]
    fn a_source_is_removed_by_name_or_path() {
        let (_dir, root) = home();
        let file = root.join("sources.toml");
        let mut sources = Sources::open(&file).unwrap();
        for folder in ["a", "other/a", "ab"] {
            sources.add_folder(&text(root.join(folder))).unwrap();
        }
        assert!(sources.remove("b").err().unwrap().to_string().contains("no source b"));
        assert!(sources.remove("a").err().unwrap().to_string().contains("2 sources are named a"));
        sources.remove(&text(root.join("other/a/"))).unwrap();
        assert_eq!(sources.remove("a").unwrap().path, root.join("a"));
        // It is still listed when it is gone, and can be removed.
        std::fs::remove_dir(root.join("ab")).unwrap();
        let mut sources = Sources::open(&file).unwrap();
        assert!(!sources.folders()[0].exists);
        sources.remove("ab").unwrap();
        assert!(Sources::open(&file).unwrap().folders().is_empty());
        assert!(root.join("a/inner").exists());
    }

    #[test]
    fn edits_by_hand_are_kept() {
        let (_dir, root) = home();
        let file = root.join("sources.toml");
        let a = text(root.join("a"));
        let by_hand = format!(
            "# My plans\n\n[[folder]]\npath   = '{a}/'  # the first\nplan_markers = [ 'Status:' ]\n"
        );
        std::fs::write(&file, &by_hand).unwrap();
        let mut sources = Sources::open(&file).unwrap();
        assert_eq!(sources.folders()[0].path, root.join("a"));
        sources.add_folder(&text(root.join("ab"))).unwrap();
        let saved = std::fs::read_to_string(&file).unwrap();
        assert!(saved.starts_with(&by_hand), "{saved}");
        sources.remove("ab").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), by_hand);
        // Nothing else is left beside it.
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 4);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_to_the_file_stays_one() {
        let (_dir, root) = home();
        std::fs::write(root.join("other/real.toml"), "").unwrap();
        let file = root.join("sources.toml");
        std::os::unix::fs::symlink(root.join("other/real.toml"), &file).unwrap();
        Sources::open(&file).unwrap().add_folder(&text(root.join("a"))).unwrap();
        assert!(file.is_symlink());
        assert_eq!(Sources::open(&root.join("other/real.toml")).unwrap().folders().len(), 1);
    }

    #[test]
    fn a_mistake_in_the_file_is_an_error() {
        let file = Path::new("/x/sources.toml");
        for (text, expected) in [
            ("[[folder]]\npath = ", "line 2"),
            ("[[folders]]\npath = '/a'", "\"folders\""),
            ("[folder]\npath = '/a'", "[[folder]]"),
            ("[[folder]]\npth = '/a'", "\"pth\""),
            ("[[folder]]", "needs a path"),
            ("[[folder]]\npath = 3", "needs a path"),
            ("[[folder]]\npath = 'plans'", "must start with"),
            ("[[folder]]\npath = '/a'\nplan_markers = 'Status:'", "must be a list"),
            ("[[folder]]\npath = '/a'\nplan_markers = ['Status:', 3]", "must be a list"),
            ("[[folder]]\npath = '/a'\nplan_markers = ['Status:', ' ']", "is empty"),
            ("[[folder]]\npath = '/a'\nplan_markers = [\"a\\nb\"]", "not one line"),
            ("[[folder]]\npath = '/a'\nproject = 3", "must be a text"),
            ("[[folder]]\npath = '/a'\nproject = 'two words'", "a project is one word"),
            ("[[folder]]\npath = '/a'\n[[folder]]\npath = '/a/b/../c'", "is inside"),
        ] {
            let error = format!("{:#}", Sources::parse(file, text).err().expect(text));
            assert!(error.contains(expected), "{text}: {error}");
        }
    }
}
