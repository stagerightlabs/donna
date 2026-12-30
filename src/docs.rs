//! Finds markdown plans in the source folders, and works out which known doc each one is.
//! Donna calls a plan a doc, because `donna plan` plans the day. It never changes the files.

use std::collections::HashMap;
use std::fs::{self, Metadata};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use jiff::{Timestamp, ToSpan};

use crate::app::one_line;
use crate::item::Project;
use crate::paths::from_home;
use crate::print::is_row_id;
use crate::sources::Folder;

/// A markdown file, such as a plan of a doc.
#[derive(Debug, Clone, PartialEq)]
pub struct DocFile {
    pub path: String,
    pub identity: Option<String>,
}

/// What a scan finds in one place: a loose file, or a folder with every plan inside it.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub path: String,
    pub title: String,
    /// The identity of the folder. A loose file has its own in `files`.
    pub folder: Option<String>,
    pub files: Vec<DocFile>,
}

impl Place {
    /// The row IDs in the names of the folder and the files: `eng-28-kite.md` has `ENG-28`.
    pub fn row_ids(&self) -> Vec<String> {
        // The folders above it say nothing about this one.
        let above = Path::new(&self.path).parent().unwrap_or(Path::new("/"));
        let paths = std::iter::once(&self.path).chain(self.files.iter().map(|file| &file.path));
        let mut found = Vec::new();
        for path in paths {
            let names = Path::new(path).strip_prefix(above).unwrap_or(Path::new(path));
            let names = names.to_string_lossy().to_ascii_uppercase();
            for word in names.split(|c: char| !c.is_alphanumeric() && c != '-') {
                let parts: Vec<_> = word.split('-').collect();
                let rows = parts.windows(2).map(|pair| pair.join("-"));
                found.extend(rows.filter(|row| is_row_id(row)));
            }
        }
        found.sort();
        found.dedup();
        found
    }

    /// Whether the link of a task names the folder, one of the plans, or a row ID.
    fn is_named_by(&self, link: &str) -> bool {
        link == self.path
            || self.files.iter().any(|file| file.path == link)
            || self.row_ids().contains(&link.to_ascii_uppercase())
    }
}

/// A doc as the database has it.
#[derive(Debug, Clone, PartialEq)]
pub struct Doc {
    /// `None` until it is saved.
    pub id: Option<i64>,
    pub place: Place,
    pub done_at: Option<Timestamp>,
    /// When its files went away. The same time as `done_at` means that this is what finished it.
    pub gone_at: Option<Timestamp>,
    /// Whether it is open, in a folder that is still a source, and still a plan. Only then it has
    /// a position.
    pub is_listed: bool,
}

#[derive(Debug, Default)]
pub struct Scan {
    pub roots: Vec<PathBuf>,
    /// The source folders that name a project.
    pub projects: Vec<(PathBuf, Project)>,
    pub places: Vec<Place>,
    /// Markdown files that are no plans. One that was a plan is hidden, and does not close.
    others: Vec<DocFile>,
    /// What could not be read. A doc there may still exist, so it must not close.
    unreadable: Vec<PathBuf>,
    pub warnings: Vec<String>,
    /// When each plan was last changed.
    pub modified: HashMap<String, Timestamp>,
}

/// Reads every source folder. A problem becomes a warning, and the rest is still read.
pub fn scan(sources: &[Folder]) -> Scan {
    let roots = sources.iter().map(|source| source.path.clone()).collect();
    let projects = sources.iter().filter_map(|source| {
        let project = source.project.clone()?;
        Some((source.path.clone(), project))
    });
    let mut scan = Scan { roots, projects: projects.collect(), ..Scan::default() };
    for source in sources {
        for path in scan.read_folder(&source.path, true) {
            let mut files = Vec::new();
            let is_folder = path.is_dir();
            scan.read_plans(source, &path, is_folder, &mut files);
            let Some((first, title)) = files.first() else { continue };
            let title = match title {
                // With several plans, the name of the folder says more than one heading.
                Some(title) if !is_folder || files.len() == 1 => title.clone(),
                _ => name(if is_folder { &path } else { Path::new(&first.path) }),
            };
            let Some(text) = scan.text(&path) else { continue };
            scan.places.push(Place {
                path: text,
                title,
                folder: fs::metadata(&path).ok().filter(|_| is_folder).and_then(|m| identity(&m)),
                files: files.into_iter().map(|(file, _)| file).collect(),
            });
        }
    }
    scan
}

impl Scan {
    fn fail(&mut self, path: &Path, problem: &str) {
        self.unreadable.push(path.into());
        let path = one_line(&from_home(path.to_string_lossy().into_owned()));
        self.warnings.push(format!("{path} {problem}"));
    }

    /// The folders and markdown files in a folder, in order of name. Leaves out hidden ones, and
    /// symlinks, which could make a loop or list one file twice.
    fn read_folder(&mut self, folder: &Path, is_root: bool) -> Vec<PathBuf> {
        let entries =
            fs::read_dir(folder).and_then(|entries| entries.collect::<Result<Vec<_>, _>>());
        let entries = match entries {
            Ok(entries) => entries,
            Err(e) if e.kind() == ErrorKind::NotFound && is_root => {
                self.fail(folder, "is missing, so its docs stay as they were");
                return Vec::new();
            }
            // It went away during the scan.
            Err(e) if e.kind() == ErrorKind::NotFound => return Vec::new(),
            Err(e) => {
                self.fail(folder, &format!("can't be read: {e}"));
                return Vec::new();
            }
        };
        let mut paths = Vec::new();
        for entry in entries {
            let path = entry.path();
            let is_markdown = path.extension().is_some_and(|end| end.eq_ignore_ascii_case("md"));
            let is_hidden = entry.file_name().as_encoded_bytes().starts_with(b".");
            match entry.file_type() {
                Ok(kind) if kind.is_dir() || (kind.is_file() && is_markdown) => {
                    paths.extend((!is_hidden).then_some(path));
                }
                Ok(_) => {}
                Err(e) => self.fail(&path, &format!("can't be read: {e}")),
            }
        }
        paths.sort();
        paths
    }

    /// Collects the plans at `path` or inside it, each with its heading.
    fn read_plans(
        &mut self,
        source: &Folder,
        path: &Path,
        is_folder: bool,
        plans: &mut Vec<(DocFile, Option<String>)>,
    ) {
        if is_folder {
            for path in self.read_folder(path, false) {
                self.read_plans(source, &path, path.is_dir(), plans);
            }
            return;
        }
        let read = fs::read(path).and_then(|text| Ok((text, fs::metadata(path)?)));
        let (text, metadata) = match read {
            Ok(read) => read,
            Err(e) if e.kind() == ErrorKind::NotFound => return,
            Err(e) => return self.fail(path, &format!("can't be read: {e}")),
        };
        let (is_plan, title) = read_plan(&String::from_utf8_lossy(&text), source);
        let identity = identity(&metadata);
        if !is_plan {
            self.others.extend(path.to_str().map(|path| DocFile { path: path.into(), identity }));
        } else if let Some(path) = self.text(path) {
            if let Some(time) = modified(&metadata) {
                self.modified.insert(path.clone(), time);
            }
            plans.push((DocFile { path, identity }, title));
        }
    }

    /// A path as text, which must be safe to print in a list.
    fn text(&mut self, path: &Path) -> Option<String> {
        let text = path.to_str().filter(|text| !text.contains(char::is_control));
        if text.is_none() {
            self.fail(path, "has a name that Donna can't use");
        }
        text.map(ToOwned::to_owned)
    }

    fn may_exist(&self, path: &str) -> bool {
        let path = Path::new(path);
        self.unreadable.iter().any(|bad| path.starts_with(bad) || bad.starts_with(path))
    }

    /// Whether a file of the doc is still there, but is not a plan now.
    fn has_other(&self, doc: &Place) -> bool {
        self.others.iter().any(|other| {
            let is_same = |file: &DocFile| {
                file.path == other.path
                    || (file.identity.is_some() && file.identity == other.identity)
            };
            // After an import, only the path of the doc is known.
            let is_inside = doc.files.is_empty() && Path::new(&other.path).starts_with(&doc.path);
            is_inside || doc.files.iter().any(is_same)
        })
    }
}

/// Whether a file is a plan, which is when it has a line with a marker of its source, and its
/// first heading. Example code does not count.
fn read_plan(text: &str, source: &Folder) -> (bool, Option<String>) {
    let (mut is_plan, mut title) = (!source.needs_marker(), None);
    for line in plain_lines(text) {
        is_plan |= source.status(line).is_some();
        if title.is_none() {
            let heading = line.strip_prefix("# ").map(one_line);
            title = heading.filter(|heading| !heading.is_empty());
        }
    }
    (is_plan, title)
}

/// The lines of a markdown text that are not example code, with no spaces around them.
pub fn plain_lines(text: &str) -> impl Iterator<Item = &str> {
    let mut fence = None;
    text.lines().map(str::trim).filter(move |line| {
        let mark = ["```", "~~~"].into_iter().find(|mark| line.starts_with(mark));
        match (fence, mark) {
            (None, None) => return true,
            (None, Some(_)) => fence = mark,
            (Some(open), Some(mark)) if mark == open => fence = None,
            _ => {}
        }
        false
    })
}

/// In whole seconds, as every other time that is saved.
fn modified(metadata: &Metadata) -> Option<Timestamp> {
    let since = metadata.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    Timestamp::from_second(since.as_secs().try_into().ok()?).ok()
}

fn name(path: &Path) -> String {
    let name = if path.is_dir() { path.file_name() } else { path.file_stem() };
    one_line(&name.unwrap_or(path.as_os_str()).to_string_lossy())
}

/// What stays the same when a file is renamed or moved: its inode, and the moment it was made.
/// An inode alone is not enough, because a new file can get the one of a deleted file.
#[cfg(unix)]
fn identity(metadata: &Metadata) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    let made = metadata.created().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    // A disk that does not save the moment can report zero.
    (!made.is_zero()).then(|| format!("{}:{}", metadata.ino(), made.as_nanos()))
}

#[cfg(not(unix))]
fn identity(_: &Metadata) -> Option<String> {
    None
}

/// The docs after a scan, the new ones at the end. Also returns each path that changed, as the
/// old one and the new one.
pub fn update(known: &[Doc], scan: &Scan, now: Timestamp) -> (Vec<Doc>, Vec<(String, String)>) {
    let matches = find_matches(known, &scan.places);
    let mut moves = Vec::new();
    let mut docs = known.to_vec();
    for (i, doc) in docs.iter_mut().enumerate() {
        let is_in_source =
            |path: &str| scan.roots.iter().any(|root| Path::new(path).starts_with(root));
        if let Some(place) = matches.iter().position(|m| *m == Some(i)) {
            let place = &scan.places[place];
            add_moves(&mut moves, &doc.place, place);
            let is_back = doc.gone_at.is_some() && doc.done_at == doc.gone_at;
            let has_more = has_new_plan(&doc.place, place);
            doc.place = place.clone();
            if is_back || has_more {
                doc.done_at = None;
            }
            doc.gone_at = None;
            doc.is_listed = true;
        } else if is_in_source(&doc.place.path) && !scan.may_exist(&doc.place.path) {
            doc.is_listed = false;
            if doc.gone_at.is_none() && !scan.has_other(&doc.place) {
                // `done --trash` can finish it in the same second, and the same time would say that
                // the files did.
                let is_equal = doc.done_at == Some(now);
                doc.gone_at = Some(if is_equal { now + 1.second() } else { now });
                doc.done_at = doc.done_at.or(Some(now));
            }
        }
        // What could not be read stays as it was.
        doc.is_listed &= doc.done_at.is_none() && is_in_source(&doc.place.path);
    }
    let new = scan.places.iter().zip(&matches).filter(|(_, found)| found.is_none());
    docs.extend(new.map(|(place, _)| Doc {
        id: None,
        place: place.clone(),
        done_at: None,
        gone_at: None,
        is_listed: true,
    }));
    (docs, moves)
}

/// A task that has a link, or that is attached to a doc.
#[derive(Debug, Clone, PartialEq)]
pub struct LinkedTask {
    pub id: i64,
    pub link: String,
    /// The doc that it is attached to now.
    pub doc: Option<i64>,
    /// Finished on its own. An attached task is finished with its doc.
    pub is_done: bool,
}

/// The index of the doc that each task belongs to. `docs` are the known docs after a scan.
/// Nothing is guessed: two tasks for one doc, or two docs for one task, stay apart.
pub fn attach(known: &[Doc], docs: &[Doc], tasks: &[LinkedTask]) -> Vec<Option<usize>> {
    let is_done = |docs: &[Doc], i: usize| docs.get(i).is_some_and(|doc| doc.done_at.is_some());
    let current: Vec<_> = tasks
        .iter()
        .map(|task| docs.iter().position(|doc| doc.id.is_some() && doc.id == task.doc))
        .map(|current| current.filter(|i| is_done(docs, *i)))
        .collect();
    let named = |(task, current): (&LinkedTask, &Option<usize>)| {
        // Work that was finished before stays together.
        if task.is_done || current.is_some_and(|i| is_done(known, i)) {
            return None;
        }
        let is_named = |doc: &Doc| doc.is_listed && doc.place.is_named_by(&task.link);
        let mut found = (0..docs.len()).filter(|i| is_named(&docs[*i]));
        found.next().filter(|_| found.next().is_none())
    };
    let named: Vec<_> = tasks.iter().zip(&current).map(named).collect();
    let is_only = |doc: &usize| named.iter().filter(|other| **other == Some(*doc)).count() == 1;
    // When the files are gone and no other doc is for the task, the task is finished with them.
    let wanted = named.iter().zip(current).map(|(named, current)| match named {
        Some(_) => named.filter(is_only),
        None => current,
    });
    wanted.collect()
}

type Rule<'a> = dyn Fn(&Doc, &Place) -> bool + 'a;

/// The index of the known doc that each place is. The identity comes before the path, or two
/// plans that swap names would also swap their deadlines. An editor can replace a file when it
/// saves, and then only the path is left. Nothing is guessed from a title.
fn find_matches(known: &[Doc], places: &[Place]) -> Vec<Option<usize>> {
    let same_folder =
        |doc: &Doc, place: &Place| place.folder.is_some() && doc.place.folder == place.folder;
    let same_file = |doc: &Doc, place: &Place| {
        place
            .files
            .iter()
            .filter(|file| file.identity.is_some())
            .any(|file| doc.place.files.iter().any(|known| known.identity == file.identity))
    };
    let same_path = |doc: &Doc, place: &Place| {
        // When finished work is gone, a new file with its name is new work.
        let is_over = doc.gone_at.is_some() && doc.done_at != doc.gone_at;
        doc.place.path == place.path && !is_over
    };
    let rules: [&Rule; 3] = [&same_folder, &same_file, &same_path];
    let mut matches = vec![None; places.len()];
    for rule in rules {
        let mut pairs = Vec::new();
        for (p, place) in places.iter().enumerate().filter(|(p, _)| matches[*p].is_none()) {
            for (d, doc) in known.iter().enumerate() {
                if !matches.contains(&Some(d)) && rule(doc, place) {
                    pairs.push((p, d));
                }
            }
        }
        for &(p, d) in &pairs {
            // One doc that was split, or several that were merged, is not clear enough.
            if pairs.iter().filter(|(other_p, other_d)| *other_p == p || *other_d == d).count() == 1
            {
                matches[p] = Some(d);
            }
        }
    }
    matches
}

/// Whether somebody added a plan to a folder, which is new work, also after the doc was finished.
fn has_new_plan(old: &Place, new: &Place) -> bool {
    // The folder itself can have a new name.
    let inside = |place: &Place, file: &DocFile| {
        Path::new(&file.path).strip_prefix(&place.path).map(Path::to_owned).ok()
    };
    let is_known = |file: &DocFile| {
        old.files.iter().any(|known| {
            inside(old, known) == inside(new, file)
                || (known.identity.is_some() && known.identity == file.identity)
        })
    };
    // With no identity, a renamed file looks new. After an import, no file is known yet.
    let is_clear = |file: &DocFile| file.identity.is_some() || new.files.len() > old.files.len();
    let is_new = |file: &DocFile| !is_known(file) && is_clear(file);
    new.folder.is_some() && !old.files.is_empty() && new.files.iter().any(is_new)
}

fn add_moves(moves: &mut Vec<(String, String)>, old: &Place, new: &Place) {
    for file in new.files.iter().filter(|file| file.identity.is_some()) {
        let before = old.files.iter().find(|before| before.identity == file.identity);
        if let Some(before) = before.filter(|before| before.path != file.path) {
            moves.push((before.path.clone(), file.path.clone()));
        }
    }
    if old.path != new.path && old.folder.is_some() && new.folder.is_some() {
        moves.push((old.path.clone(), new.path.clone()));
    }
}

/// Where a link leads after `moves`, or `None` when it stays the same. A link can also name
/// another file in a folder that moved, such as a note.
pub fn moved_link(link: &str, moves: &[(String, String)]) -> Option<String> {
    if let Some((_, new)) = moves.iter().find(|(old, _)| old == link) {
        return Some(new.clone());
    }
    moves.iter().find_map(|(old, new)| {
        let rest = Path::new(link).strip_prefix(old).ok()?;
        Path::new(new).join(rest).to_str().map(ToOwned::to_owned)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAN: &str = "# Build a kite\n\n**Status**: Not started.\n";

    struct Home {
        _dir: tempfile::TempDir,
        root: PathBuf,
        docs: Vec<Doc>,
        now: i64,
    }

    impl Home {
        fn new(files: &[&str]) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().canonicalize().unwrap().join("plans");
            fs::create_dir(&root).unwrap();
            let mut home = Self { _dir: dir, root, docs: Vec::new(), now: 0 };
            files.iter().for_each(|file| home.write(file));
            home.scan();
            home
        }

        fn write(&self, file: &str) {
            let path = self.root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, PLAN).unwrap();
        }

        fn rename(&self, from: &str, to: &str) {
            let to = self.root.join(to);
            fs::create_dir_all(to.parent().unwrap()).unwrap();
            fs::rename(self.root.join(from), to).unwrap();
        }

        /// Scans, and returns the moved paths and the warnings.
        fn scan(&mut self) -> (Vec<(String, String)>, Vec<String>) {
            self.scan_in(&[Folder::new(self.root.clone(), None)])
        }

        fn scan_for(&mut self, markers: &[&str]) {
            let markers = markers.iter().map(|marker| (*marker).into()).collect();
            self.scan_in(&[Folder::new(self.root.clone(), Some(markers))]);
        }

        fn scan_in(&mut self, sources: &[Folder]) -> (Vec<(String, String)>, Vec<String>) {
            self.now += 1;
            let scan = scan(sources);
            let now = Timestamp::from_second(self.now).unwrap();
            let (docs, moves) = update(&self.docs, &scan, now);
            self.docs = docs;
            for (doc, id) in self.docs.iter_mut().zip(1..) {
                doc.id = Some(id);
            }
            let short = |path: String| path.replace(&format!("{}/", self.root.display()), "");
            let moves = moves.into_iter().map(|(old, new)| (short(old), short(new)));
            (moves.collect(), scan.warnings)
        }

        /// The number and path of each listed doc.
        fn listed(&self) -> Vec<(i64, String)> {
            let root = format!("{}/", self.root.display());
            let listed = self.docs.iter().filter(|doc| doc.is_listed);
            listed.map(|doc| (doc.id.unwrap(), doc.place.path.replace(&root, ""))).collect()
        }

        fn is_listed(&self, expected: &[(i64, &str)]) {
            let expected: Vec<_> =
                expected.iter().map(|(id, path)| (*id, (*path).into())).collect();
            assert_eq!(self.listed(), expected);
        }
    }

    fn pair(old: &str, new: &str) -> (String, String) {
        (old.into(), new.into())
    }

    #[test]
    fn a_plan_has_a_status_line_and_a_heading() {
        let title = Some("Kite".to_owned());
        let source = Folder::new("/plans".into(), None);
        let read_plan = |text| read_plan(text, &source);
        for text in [
            "# Kite\n## Step 1\n**Status**: Done.",
            "intro\n#  Kite \n# Other\n- **Status:** waiting for wind",
            "```\n# Code\n```\n# Kite\n  **Status**: x",
        ] {
            assert_eq!(read_plan(text), (true, title.clone()), "{text}");
        }
        assert_eq!(read_plan("**Status**: x"), (true, None));
        for text in [
            "# Kite\nStatus: done",
            "# Kite\nAdd a `**Status**:` line.",
            "# Kite\n~~~\n```\n**Status**: x\n~~~",
        ] {
            assert_eq!(read_plan(text), (false, title.clone()), "{text}");
        }
    }

    #[test]
    fn a_subfolder_is_one_doc_and_a_loose_file_is_its_own() {
        let home = Home::new(&["b.md", "a/one.md", "a/deep/two.md", "c/only.MD", ".git/x.md"]);
        fs::write(home.root.join("notes.md"), "# Notes\n").unwrap();
        fs::write(home.root.join("c/notes.md"), "# Notes\n").unwrap();
        fs::write(home.root.join("d.txt"), PLAN).unwrap();
        let mut home = home;
        home.scan();
        home.is_listed(&[(1, "a"), (2, "b.md"), (3, "c")]);
        let titles: Vec<_> = home.docs.iter().map(|doc| doc.place.title.as_str()).collect();
        assert_eq!(titles, ["a", "Build a kite", "Build a kite"]);
        assert_eq!(home.docs[0].place.files.len(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn a_renamed_or_moved_plan_is_the_same_doc() {
        let mut home = Home::new(&["a/one.md", "b.md", "c.md"]);
        home.rename("a", "z");
        home.rename("b.md", "new/b.md");
        let (mut moves, _) = home.scan();
        moves.sort();
        assert_eq!(moves, [pair("a", "z"), pair("a/one.md", "z/one.md"), pair("b.md", "new/b.md")]);
        home.is_listed(&[(1, "z"), (2, "new"), (3, "c.md")]);

        // A new order of the plans is a swap of names.
        home.rename("c.md", "tmp");
        home.rename("new/b.md", "c.md");
        home.rename("tmp", "b.md");
        home.scan();
        home.is_listed(&[(1, "z"), (2, "c.md"), (3, "b.md")]);
    }

    #[test]
    fn a_file_that_an_editor_replaced_is_the_same_doc() {
        let mut home = Home::new(&["a.md"]);
        let before = home.docs[0].place.files[0].identity.clone();
        home.write("a.tmp");
        home.rename("a.tmp", "a.md");
        home.scan();
        home.is_listed(&[(1, "a.md")]);
        assert!(before.is_none() || home.docs[0].place.files[0].identity != before);
        // The new identity is saved, so a rename is still followed.
        if before.is_some() {
            home.rename("a.md", "b.md");
            home.scan();
            home.is_listed(&[(1, "b.md")]);
        }
    }

    #[test]
    fn an_unclear_change_is_not_guessed() {
        let mut home = Home::new(&["a.md", "b.md", "c/one.md", "c/two.md"]);
        home.rename("a.md", "both/a.md");
        home.rename("b.md", "both/b.md");
        home.rename("c/one.md", "one.md");
        home.rename("c/two.md", "two.md");
        home.scan();
        home.is_listed(&[(4, "both"), (5, "one.md"), (6, "two.md")]);
        // A new folder at once after a deleted one is new work.
        fs::remove_dir_all(home.root.join("both")).unwrap();
        home.write("other/a.md");
        home.scan();
        home.is_listed(&[(5, "one.md"), (6, "two.md"), (7, "other")]);
    }

    #[test]
    fn a_doc_closes_with_its_files_and_comes_back_with_them() {
        let mut home = Home::new(&["a.md", "b.md"]);
        let trash = home.root.parent().unwrap().join("trash.md");
        fs::rename(home.root.join("a.md"), &trash).unwrap();
        home.scan();
        home.is_listed(&[(2, "b.md")]);
        let closed = home.docs[0].clone();
        assert!(closed.done_at.is_some() && closed.done_at == closed.gone_at);
        home.scan();
        assert_eq!(home.docs[0], closed);
        fs::rename(&trash, home.root.join("a.md")).unwrap();
        home.scan();
        home.is_listed(&[(1, "a.md"), (2, "b.md")]);

        // When `done` finished it, it stays done, also when its files went in the same second.
        home.docs[0].done_at = Timestamp::from_second(home.now + 1).ok();
        fs::rename(home.root.join("a.md"), &trash).unwrap();
        home.scan();
        fs::rename(&trash, home.root.join("a.md")).unwrap();
        home.scan();
        home.is_listed(&[(2, "b.md")]);
        // Then a new file with its name is new.
        fs::remove_file(home.root.join("a.md")).unwrap();
        home.scan();
        home.write("a.md");
        home.scan();
        home.is_listed(&[(2, "b.md"), (3, "a.md")]);
    }

    #[cfg(unix)]
    #[test]
    fn a_new_plan_in_a_folder_opens_a_finished_doc() {
        let mut home = Home::new(&["a/one.md", "a/two.md", "b.md"]);
        for doc in &mut home.docs {
            doc.done_at = Timestamp::from_second(1000).ok();
        }
        // None of these is a new plan.
        fs::write(home.root.join("a/notes.md"), "# Notes\n").unwrap();
        home.rename("a/one.md", "a/1.md");
        home.rename("a", "z");
        home.write("tmp.txt");
        home.rename("tmp.txt", "z/two.md");
        fs::write(home.root.join("b.md"), format!("{PLAN}More.\n")).unwrap();
        home.scan();
        home.is_listed(&[]);
        let files = home.docs[0].place.files.clone();
        home.docs[0].place.files.clear();
        home.scan();
        home.is_listed(&[]);
        assert_eq!(home.docs[0].place.files, files);

        home.write("z/three.md");
        home.scan();
        home.is_listed(&[(1, "z")]);
    }

    #[test]
    fn nothing_closes_when_a_folder_is_missing_or_is_no_source() {
        let mut home = Home::new(&["a.md", "b/one.md"]);
        let before = home.docs.clone();
        let away = home.root.with_extension("away");
        fs::rename(&home.root, &away).unwrap();
        let (_, warnings) = home.scan();
        assert!(warnings.len() == 1 && warnings[0].contains("is missing"), "{warnings:?}");
        assert_eq!(home.docs, before);
        fs::rename(&away, &home.root).unwrap();

        home.scan_in(&[]);
        assert!(home.listed().is_empty() && home.docs.iter().all(|doc| doc.done_at.is_none()));
        home.scan();
        assert_eq!(home.docs, before);
    }

    #[test]
    fn a_source_can_have_its_own_markers() {
        let source = |markers: &[&str]| {
            Folder::new("/plans".into(), Some(markers.iter().map(|m| (*m).into()).collect()))
        };
        let is_plan = |markers: &[&str], text| read_plan(text, &source(markers)).0;
        let markers = ["Status:", "## State", "- [ ]"];
        for text in
            ["Status: done", "  - Status: done", "# Kite\n## State\nDone", "- [ ] Buy paint"]
        {
            assert!(is_plan(&markers, text), "{text}");
        }
        for text in ["**Status**: x", "status: x", "My Status: x", "```\nStatus: x\n```", ""] {
            assert!(!is_plan(&markers, text), "{text}");
        }
        assert!(is_plan(&[], "Only a note"));
    }

    #[test]
    fn a_doc_that_is_no_plan_now_is_hidden_and_not_closed() {
        let mut home = Home::new(&["a.md", "b/one.md", "b/two.md"]);
        fs::write(home.root.join("b/notes.md"), "# Notes\n").unwrap();
        home.scan();
        let before = home.docs.clone();
        home.scan_for(&["Sttaus:"]);
        assert!(home.listed().is_empty() && home.docs.iter().all(|doc| doc.done_at.is_none()));
        // A problem with the folder does not show them again.
        let away = home.root.with_extension("away");
        fs::rename(&home.root, &away).unwrap();
        home.scan();
        assert!(home.listed().is_empty());
        fs::rename(&away, &home.root).unwrap();
        home.scan();
        assert_eq!(home.docs, before);

        // After an import, the files of a doc are not known yet.
        home.docs.iter_mut().for_each(|doc| doc.place.files.clear());
        home.scan_for(&["Sttaus:"]);
        assert!(home.docs.iter().all(|doc| doc.done_at.is_none()));
        home.scan();
        home.is_listed(&[(1, "a.md"), (2, "b")]);

        // It closes when its own files are gone, also while it is hidden. A note does not count.
        fs::write(home.root.join("a.md"), "# Kite\n").unwrap();
        home.scan();
        home.is_listed(&[(2, "b")]);
        fs::remove_file(home.root.join("a.md")).unwrap();
        fs::remove_file(home.root.join("b/one.md")).unwrap();
        fs::remove_file(home.root.join("b/two.md")).unwrap();
        home.scan();
        assert!(home.docs.iter().all(|doc| doc.done_at.is_some() && doc.gone_at == doc.done_at));
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_is_not_followed() {
        let mut home = Home::new(&["a/one.md"]);
        for (target, link) in [("a", "b"), ("a/one.md", "c.md"), ("", "a/loop")] {
            std::os::unix::fs::symlink(home.root.join(target), home.root.join(link)).unwrap();
        }
        home.scan();
        home.is_listed(&[(1, "a")]);
        assert_eq!(home.docs[0].place.files.len(), 1);
    }

    #[test]
    fn row_ids_come_from_the_names() {
        let rows = |path: &str, files: &[&str]| {
            let files = files.iter().map(|path| DocFile { path: (*path).into(), identity: None });
            let (title, folder) = (String::new(), None);
            Place { path: path.into(), title, folder, files: files.collect() }.row_ids()
        };
        assert_eq!(rows("/p/abc-1/eng-28-kite.md", &["/p/abc-1/eng-28-kite.md"]), ["ENG-28"]);
        assert_eq!(rows("/p/kite", &["/p/kite/a/ENG-281.md", "/p/kite/b.md"]), ["ENG-281"]);
        assert_eq!(rows("/p/kite-3-eng-277-pr2", &[]), ["ENG-277", "KITE-3"]);
        assert!(rows("/p/2026-12-29-kite_12.md", &[]).is_empty());
    }

    #[test]
    fn a_task_belongs_to_the_only_doc_it_names() {
        let home = Home::new(&[
            "eng-1-a/one.md",
            "eng-1-a/two.md",
            "eng-2.md",
            "eng-3/a.md",
            "eng-3-b.md",
        ]);
        let path = |file: &str| home.root.join(file).to_str().unwrap().to_owned();
        let docs = &home.docs;
        let index = |name: &str| docs.iter().position(|doc| doc.place.path.ends_with(name));
        let attach = |links: &[&str]| {
            let task = |(link, id): (&&str, i64)| LinkedTask {
                id,
                link: (*link).into(),
                doc: None,
                is_done: false,
            };
            let tasks: Vec<_> = links.iter().zip(1..).map(task).collect();
            attach(docs, docs, &tasks)
        };
        let folder = index("eng-1-a");
        for link in ["ENG-1", "eng-1", &path("eng-1-a"), &path("eng-1-a/two.md")] {
            assert_eq!(attach(&[link]), [folder], "{link}");
        }
        for link in ["ENG-3", "ENG-11", "", &path("eng-1-a/notes.txt"), &path("")] {
            assert_eq!(attach(&[link]), [None], "{link}");
        }
        let files = [&path("eng-3/a.md")[..], "ENG-2", "ENG-1", "eng-1"];
        assert_eq!(attach(&files), [index("eng-3"), index("eng-2.md"), None, None]);
    }

    #[test]
    fn links_follow_a_move() {
        let moves = [pair("/p/a.md", "/p/b.md"), pair("/p/b.md", "/p/a.md"), pair("/p/x", "/p/y")];
        for (link, expected) in [
            ("/p/a.md", Some("/p/b.md")),
            ("/p/b.md", Some("/p/a.md")),
            ("/p/x", Some("/p/y")),
            ("/p/x/notes/n.txt", Some("/p/y/notes/n.txt")),
            ("/p/xy", None),
            ("ENG-1", None),
        ] {
            assert_eq!(moved_link(link, &moves).as_deref(), expected, "{link}");
        }
    }
}
