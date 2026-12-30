//! What each command does. The CLI and the later TUI both call this.

use std::path::Path;

use anyhow::{Context, Result, bail};
use jiff::civil::Date;
use jiff::{Timestamp, ToSpan, Unit, ZonedDateTime};
use serde::Serialize;

use crate::backup::Backup;
use crate::blockers::{Blockers, saved_ref};
use crate::dates::When;
use crate::docs;
use crate::item::{Attention, Item, ItemRef, Place, Progress, Project, Urgency};
use crate::paths::{Paths, expand_home, from_home, real_path};
use crate::plan::is_leftover;
use crate::print::is_row_id;
use crate::sources::{Folder, Sources};
use crate::steps::Plans;
use crate::store::Store;
use crate::trash;
use crate::triage::{Group, Verdict, classify};
use crate::walk::needs_triage;

/// An item with its group and reason. A finished item has neither.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Entry {
    #[serde(flatten)]
    pub item: Item,
    #[serde(flatten)]
    pub verdict: Option<Verdict>,
    /// The place in the list that was asked for, from 1. See `has_place`.
    pub priority: Option<usize>,
}

impl Entry {
    fn new(item: Item, blockers: &Blockers, now: &ZonedDateTime) -> Self {
        let release = blockers.release(&item);
        let verdict = item.done_at.is_none().then(|| classify(&item, release, now));
        Self { item, verdict, priority: None }
    }

    pub fn group(&self) -> Option<Group> {
        self.verdict.as_ref().map(|verdict| verdict.group)
    }

    /// Whether the item is numbered in TODAY, or in a project when there is one.
    /// In a project, an item that waits or is snoozed can't be worked on, so it has no number.
    fn has_place(&self, project: Option<&Project>) -> bool {
        match project {
            None => self.group() == Some(Group::Today),
            Some(_) => {
                self.item.attention.project.as_ref() == project
                    && !matches!(self.group(), Some(Group::Waiting | Group::Snoozed))
            }
        }
    }
}

/// An item that `done` or `reopen` was used on.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Outcome {
    #[serde(flatten)]
    pub entry: Entry,
    /// False when there was nothing to do.
    #[serde(skip)]
    pub changed: bool,
    /// How many steps of a doc were not done when `done` finished it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_steps: Option<usize>,
}

/// What `done` did.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Finished {
    pub items: Vec<Outcome>,
    /// The items that waited on them.
    pub released: Vec<Entry>,
    /// Every file that went to the trash, when that was asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trashed: Option<Vec<String>>,
}

/// What `reopen` did.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Reopened {
    pub items: Vec<Outcome>,
    /// The open items that wait on them again.
    pub held: Vec<Entry>,
}

/// What `delete` did.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Deleted {
    /// The items as they were, with no group.
    pub items: Vec<Entry>,
    /// The items that waited on them.
    pub released: Vec<Entry>,
    /// One for each wait on its row ID that nothing can end now.
    #[serde(skip)]
    pub warnings: Vec<String>,
}

/// Finished items, the newest first.
#[derive(Debug, Clone, PartialEq)]
pub struct History {
    /// Each with the local day it was finished on.
    pub entries: Vec<(Date, Entry)>,
    /// How many were finished before the first day that was asked for.
    pub older: usize,
    pub today: Date,
}

/// The items that `find` matched.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// In the order of `App::list`.
    pub open: Vec<Entry>,
    /// The newest first.
    pub done: Vec<Entry>,
}

/// How much open work each project has.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Projects {
    /// In order of name.
    pub projects: Vec<ProjectCount>,
    /// Open items with no project.
    pub no_project: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProjectCount {
    pub project: Project,
    pub open: usize,
    /// How many of the open items are in TODAY.
    pub today: usize,
}

/// When to do an item.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Choice {
    Today,
    Soon,
    Later,
}

impl Choice {
    /// An item is planned for a day or has an urgency, never both.
    fn apply(self, attention: &mut Attention, today: Date) {
        (attention.planned_for, attention.urgency) = match self {
            Self::Today => (Some(today), None),
            Self::Soon => (None, Some(Urgency::Soon)),
            Self::Later => (None, Some(Urgency::Later)),
        };
    }
}

/// A new deadline, or none.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Due {
    On(When),
    Clear,
}

/// A new project, or none.
#[derive(Debug, Clone, PartialEq)]
pub enum Filing {
    In(Project),
    Out,
}

impl Filing {
    fn apply(self, attention: &mut Attention) {
        attention.project = match self {
            Self::In(project) => Some(project),
            Self::Out => None,
        };
    }
}

/// A new link, or none.
#[derive(Debug, Clone, PartialEq)]
pub enum Link {
    To(String),
    Clear,
}

/// What `edit` changes about an item. Anything that is `None` stays as it is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Changes {
    pub due: Option<Due>,
    pub filing: Option<Filing>,
    pub title: Option<String>,
    pub link: Option<Link>,
}

pub struct App {
    store: Store,
    /// The source folders, from the last scan.
    folders: Vec<Folder>,
}

impl AsMut<Store> for App {
    fn as_mut(&mut self) -> &mut Store {
        &mut self.store
    }
}

impl App {
    pub fn open(paths: &Paths) -> Result<Self> {
        Ok(Self { store: Store::open(&paths.database)?, folders: Vec::new() })
    }

    /// Looks for docs in the source folders. Returns the problems that did not stop it.
    pub fn scan(&mut self, paths: &Paths) -> Result<Vec<String>> {
        let sources = match Sources::open(&paths.sources) {
            Ok(sources) => sources,
            // The tasks still work, and the docs stay as they were.
            Err(e) => return Ok(vec![format!("{e:#}, so the docs were not updated")]),
        };
        let scan = docs::scan(sources.folders());
        self.store.update_docs(&scan, to_second(&ZonedDateTime::now())?)?;
        self.folders = sources.folders().to_vec();
        Ok(scan.warnings)
    }

    /// The refs to use for a whole change, each item once. A row ID becomes a number, because the
    /// change can be to the link that has the row ID.
    fn pin(&self, item_refs: &[ItemRef]) -> Result<Vec<ItemRef>> {
        let (mut pinned, mut seen) = (Vec::new(), Vec::new());
        for item_ref in item_refs {
            let item = self.show(item_ref)?.item;
            if seen.contains(&item.item_ref) {
                continue;
            }
            seen.push(item.item_ref.clone());
            pinned.push(match item_ref {
                ItemRef::Row(_) => item.task.map_or(item.item_ref, |task| task.item_ref),
                _ => item_ref.clone(),
            });
        }
        Ok(pinned)
    }

    /// Uses `act` on each item, and saves all of it or nothing. Returns the items as they are
    /// after the last one.
    pub fn each(
        &mut self,
        item_refs: &[ItemRef],
        mut act: impl FnMut(&mut Self, &ItemRef) -> Result<Entry>,
    ) -> Result<Vec<Entry>> {
        Store::batch(self, |app| {
            let item_refs = app.pin(item_refs)?;
            for item_ref in &item_refs {
                act(app, item_ref)?;
            }
            item_refs.iter().map(|item_ref| app.show(item_ref)).collect()
        })
    }

    pub fn add(
        &mut self,
        title: &str,
        link: Option<&str>,
        due: Option<When>,
        choice: Option<Choice>,
        project: Option<Project>,
    ) -> Result<Entry> {
        let title = stored_title(title)?;
        let link = link.map(stored_link).transpose()?;
        let now = ZonedDateTime::now();
        let created_at = to_second(&now)?;
        let mut attention = Attention::new(created_at);
        attention.project = project;
        attention.due = due.map(|when| when.on(now.date())).transpose()?;
        if let Some(choice) = choice {
            choice.apply(&mut attention, now.date());
        }
        let item = self.store.add_task(&title, link.as_deref(), created_at, &attention)?;
        Ok(Entry::new(item, &self.store.blockers()?, &now))
    }

    /// Adds a task for each title, in that order, or none when one can't be added.
    pub fn add_all(
        &mut self,
        titles: &[String],
        link: Option<&str>,
        due: Option<When>,
        choice: Option<Choice>,
        project: Option<Project>,
    ) -> Result<Vec<Entry>> {
        Store::batch(self, |app| {
            let titles = titles.iter();
            titles.map(|title| app.add(title, link, due, choice, project.clone())).collect()
        })
    }

    /// Every open item in the shared order, snoozed ones too, with the numbers of TODAY.
    /// With a project, only its items, with their numbers in the project.
    /// Fails when no item ever had that project.
    fn in_order(&self, project: Option<&Project>) -> Result<Vec<Entry>> {
        if let Some(project) = project {
            self.check_exists(project)?;
        }
        let now = ZonedDateTime::now();
        let mut items = self.store.open_items()?;
        items.retain(|item| project.is_none() || item.attention.project.as_ref() == project);
        let blockers = self.store.blockers()?;
        let entries = items.into_iter().map(|item| Entry::new(item, &blockers, &now));
        let mut entries: Vec<_> = entries.collect();
        let numbered = entries.iter_mut().filter(|entry| entry.has_place(project));
        for (entry, number) in numbered.zip(1..) {
            entry.priority = Some(number);
        }
        Ok(entries)
    }

    /// Every open item by group. TODAY is in the shared order, and the other groups are
    /// by deadline, then age.
    pub fn list(&self, project: Option<&Project>) -> Result<Vec<Entry>> {
        let mut entries = self.in_order(project)?;
        entries.sort_by_key(|Entry { item, verdict, .. }| {
            let group = verdict.as_ref().map(|verdict| verdict.group);
            let place = item.attention.position.filter(|_| group == Some(Group::Today));
            let due = item.attention.due;
            (group, place, due.is_none(), due, item.item_ref.clone())
        });
        Ok(entries)
    }

    /// The open items of one project in the shared order: the numbered ones, then the ones
    /// that wait, then the snoozed ones.
    pub fn project_list(&self, project: &Project) -> Result<Vec<Entry>> {
        let mut entries = self.in_order(Some(project))?;
        // The sort is stable, so each part stays in order.
        entries.sort_by_key(|entry| match entry.group() {
            Some(Group::Waiting) => 1,
            Some(Group::Snoozed) => 2,
            _ => 0,
        });
        Ok(entries)
    }

    /// Moves an item to a place in TODAY, or in a project. The other items keep their order.
    /// This is not a decision about when to do the item, so it does not touch it.
    pub fn move_to(
        &mut self,
        item_ref: &ItemRef,
        place: Place,
        project: Option<&Project>,
    ) -> Result<()> {
        if let Some(project) = project {
            self.check_exists(project)?;
        }
        let item = self.show(item_ref)?.item;
        let item_ref = &item.item_ref;
        if item.done_at.is_some() {
            bail!(already_done(item_ref));
        }
        let now = ZonedDateTime::now();
        let blockers = self.store.blockers()?;
        self.store.reorder(|items| {
            let mut entries: Vec<_> =
                items.into_iter().map(|item| Entry::new(item, &blockers, &now)).collect();
            let from = entries.iter().position(|entry| entry.item.item_ref == *item_ref);
            let from = from.with_context(|| missing(item_ref))?;
            if !entries[from].has_place(project) {
                bail!(no_place(&entries[from], project));
            }
            let entry = entries.remove(from);
            let mut places = (0..entries.len()).filter(|i| entries[*i].has_place(project));
            let last = places.clone().next_back();
            let to = places.nth(place.0 - 1).or(last.map(|last| last + 1)).unwrap_or(from);
            entries.insert(to, entry);
            Ok(entries.into_iter().map(|entry| entry.item.item_ref).collect())
        })
    }

    /// Counts the open items of each project. With `all`, finished projects count zero.
    pub fn projects(&self, all: bool) -> Result<Projects> {
        let names = self.store.projects(all)?;
        let entries = self.list(None)?;
        let count = |project: Option<&Project>| {
            let entries = entries.iter().filter(|e| e.item.attention.project.as_ref() == project);
            entries.fold((0, 0), |(open, today), entry| {
                (open + 1, today + usize::from(entry.group() == Some(Group::Today)))
            })
        };
        let no_project = count(None).0;
        let projects = names.into_iter().map(|project| {
            let (open, today) = count(Some(&project));
            ProjectCount { project, open, today }
        });
        Ok(Projects { projects: projects.collect(), no_project })
    }

    /// A name that nothing has is probably a typo, and an empty list would hide it.
    fn check_exists(&self, project: &Project) -> Result<()> {
        if self.store.projects(true)?.contains(project) {
            return Ok(());
        }
        let open: Vec<_> = self.store.projects(false)?.iter().map(Project::to_string).collect();
        if open.is_empty() {
            bail!("there is no project {project}, and no open task has a project");
        }
        bail!("there is no project {project}. The open ones are {}.", open.join(", "));
    }

    /// The items that need attention today.
    pub fn today(&self, project: Option<&Project>) -> Result<Vec<Entry>> {
        let mut entries = self.list(project)?;
        entries.retain(|entry| entry.group() == Some(Group::Today));
        Ok(entries)
    }

    /// The items that were finished in the last `days` days, where 1 is only today, or in all.
    pub fn history(&self, project: Option<&Project>, days: Option<i32>) -> Result<History> {
        if let Some(project) = project {
            self.check_exists(project)?;
        }
        let now = ZonedDateTime::now();
        let today = now.date();
        let first = days.map(|days| today.saturating_sub((days - 1).days()));
        let blockers = self.store.blockers()?;
        let mut history = History { entries: Vec::new(), older: 0, today };
        for item in self.store.finished_items()? {
            let Some(done_at) = item.done_at else { continue };
            if project.is_some() && item.attention.project.as_ref() != project {
                continue;
            }
            let day = done_at.to_zoned_datetime(now.time_zone().clone()).date();
            if first.is_some_and(|first| day < first) {
                history.older += 1;
            } else {
                history.entries.push((day, Entry::new(item, &blockers, &now)));
            }
        }
        Ok(history)
    }

    /// The items that have every word of `text` in their title, project, link or wait.
    pub fn find(&self, text: &str, project: Option<&Project>) -> Result<Found> {
        let text = text.to_lowercase();
        let words: Vec<_> = text.split_whitespace().collect();
        if words.is_empty() {
            bail!("type a word to look for");
        }
        let mut open = self.list(project)?;
        open.retain(|entry| has_words(&entry.item, &words));
        let done = self.history(project, None)?.entries.into_iter().map(|(_, entry)| entry);
        Ok(Found { open, done: done.filter(|entry| has_words(&entry.item, &words)).collect() })
    }

    /// The items that `plan` asks about, in the shared order.
    pub fn leftovers(&self, project: Option<&Project>) -> Result<Vec<Entry>> {
        let mut entries = self.today(project)?;
        entries.retain(is_leftover);
        Ok(entries)
    }

    /// The items that `triage` asks about.
    pub fn untriaged(&self, project: Option<&Project>) -> Result<Vec<Entry>> {
        let mut entries = self.list(project)?;
        entries.retain(needs_triage);
        Ok(entries)
    }

    pub fn show(&self, item_ref: &ItemRef) -> Result<Entry> {
        let item = self.store.item(item_ref)?.with_context(|| missing(item_ref))?;
        Ok(Entry::new(item, &self.store.blockers()?, &ZonedDateTime::now()))
    }

    /// The plans of a doc with their steps. `None` for a task, and for a doc with no files in a
    /// source.
    pub fn plans(&self, item: &Item) -> Result<Option<Plans>> {
        let (ItemRef::Doc(id), Some(path)) = (&item.item_ref, &item.link) else { return Ok(None) };
        let source = self.folders.iter().find(|source| Path::new(path).starts_with(&source.path));
        let Some(source) = source else { return Ok(None) };
        let files = self.store.plan_files(*id)?;
        Ok((!files.is_empty()).then(|| Plans::read(&files, source)))
    }

    /// The link of an item, in full, for the clipboard. For a doc, this is the plan with the next
    /// step, or the only plan. Its folder has the plans when neither is clear.
    pub fn link(&self, item_ref: &ItemRef) -> Result<String> {
        let item = self.show(item_ref)?.item;
        if let Some(file) = self.plans(&item)?.as_ref().and_then(Plans::file) {
            return Ok(file.to_owned());
        }
        item.link.with_context(|| {
            let id = item_ref.short();
            format!("{item_ref} has no link to copy. To add one: donna edit {id} --link <link>")
        })
    }

    /// A new title, link or project is not a decision about when to do the item, so on its own
    /// it does not touch the item: a stale one stays stale, and a snooze that is over stays in TODAY.
    pub fn set(&mut self, item_ref: &ItemRef, changes: Changes) -> Result<Entry> {
        let Changes { due, filing, title, link } = changes;
        let item = self.show(item_ref)?.item;
        let is_file = matches!(item.item_ref, ItemRef::Doc(_)) && item.task.is_none();
        if is_file && (title.is_some() || link.is_some()) {
            bail!("the title and link of {item_ref} come from its file. Edit or move the file.");
        }
        let title = title.map(|title| stored_title(&title)).transpose()?;
        let link = match link {
            Some(Link::To(link)) => Some(Some(stored_link(&link)?)),
            Some(Link::Clear) => Some(None),
            None => None,
        };
        let describe = |item: &mut Item| {
            if let Some(title) = title {
                item.title = title;
            }
            if let Some(link) = link {
                match &mut item.task {
                    Some(task) => task.link = link,
                    None => item.link = link,
                }
            }
            if let Some(filing) = filing {
                filing.apply(&mut item.attention);
            }
        };
        let Some(due) = due else {
            return self.edit(item_ref, |item, _| {
                describe(item);
                Ok(())
            });
        };
        self.change(item_ref, |item, now| {
            describe(item);
            item.attention.due = match due {
                Due::On(when) => Some(when.on(now.date())?),
                Due::Clear => None,
            };
            Ok(())
        })
    }

    /// Chooses when to do an item. This is a new decision, so it also ends a snooze or a wait.
    pub fn choose(&mut self, item_ref: &ItemRef, choice: Choice) -> Result<Entry> {
        self.change(item_ref, |item, now| {
            choice.apply(&mut item.attention, now.date());
            item.attention.attention_at = None;
            item.attention.waiting_on = None;
            Ok(())
        })
    }

    /// Changes only the project.
    pub fn file(&mut self, item_ref: &ItemRef, filing: Filing) -> Result<Entry> {
        self.set(item_ref, Changes { filing: Some(filing), ..Changes::default() })
    }

    /// Makes an item the first in TODAY, and plans it for today when it is not there yet.
    pub fn put_first(&mut self, item_ref: &ItemRef) -> Result<()> {
        // Choosing today again would end a wait.
        if self.show(item_ref)?.group() != Some(Group::Today) {
            self.choose(item_ref, Choice::Today)?;
        }
        self.move_to(item_ref, Place(1), None)
    }

    /// Plans an item for today, as the last one in TODAY.
    pub fn put_last(&mut self, item_ref: &ItemRef) -> Result<Entry> {
        Store::batch(self, |app| {
            app.choose(item_ref, Choice::Today)?;
            app.move_to(item_ref, Place(usize::MAX), None)?;
            app.show(item_ref)
        })
    }

    pub fn snooze(&mut self, item_ref: &ItemRef, when: When) -> Result<Entry> {
        self.change(item_ref, |item, now| {
            let back = when.on(now.date())?;
            if back <= now.date() {
                bail!("a snooze must end after today");
            }
            item.attention.attention_at = Some(back);
            item.attention.planned_for = None;
            Ok(())
        })
    }

    /// Waits on a person or event, or on an item: `3`, `task:3`, `doc:3`, or the row ID of
    /// one.
    /// Keeps a snooze, which then says when to follow up.
    pub fn wait(&mut self, item_ref: &ItemRef, who: &str) -> Result<Entry> {
        let who = one_line(who);
        if who.is_empty() {
            bail!("name a person, an event or a task to wait on");
        }
        let who = self.check_blocker(item_ref, who)?;
        self.change(item_ref, |item, _| {
            item.attention.waiting_on = Some(who);
            // Else the item would stay in TODAY, and the wait would change nothing.
            item.attention.planned_for = None;
            Ok(())
        })
    }

    /// Why the wait of an item will never end by itself, when that could be a surprise.
    pub fn wait_warning(&self, item: &Item) -> Result<Option<String>> {
        Ok(self.store.blockers()?.warning(item))
    }

    /// Returns the text to save for a wait. Refuses a task that could never release the item.
    fn check_blocker(&self, item_ref: &ItemRef, who: String) -> Result<String> {
        let item = self.show(item_ref)?.item;
        let item_ref = &item.item_ref;
        let blockers = self.store.blockers()?;
        if item.done_at.is_some() {
            bail!(already_done(item_ref));
        }
        let (who, blocker) = match who.parse::<ItemRef>() {
            Ok(blocker @ (ItemRef::Task(_) | ItemRef::Doc(_))) => {
                let task = blockers.get(&blocker).with_context(|| missing(&blocker))?;
                if task.item_ref == *item_ref {
                    bail!("{item_ref} can't wait on itself");
                }
                (blocker.to_string(), Some(task))
            }
            Ok(ItemRef::Row(_)) | Err(_) => {
                let who = blockers.row_id(&who).unwrap_or(who);
                let task = blockers.find(item_ref, &who);
                (who, task)
            }
        };
        if let Some(task) = blocker {
            if task.is_done {
                bail!(already_done(&task.item_ref));
            }
            if blockers.waits_on(task, item_ref) {
                bail!("{} already waits on {item_ref}", task.item_ref);
            }
        }
        Ok(who)
    }

    /// Ends a snooze or a wait. An item planned for a day keeps it.
    pub fn start(&mut self, item_ref: &ItemRef) -> Result<Entry> {
        self.change(item_ref, |item, _| {
            item.progress = Progress::InProgress;
            item.attention.attention_at = None;
            item.attention.waiting_on = None;
            Ok(())
        })
    }

    /// Edits an open item, and marks it as touched. This also answers a snooze or a wait that is
    /// over, or the item would stay in TODAY whatever the edit was.
    fn change(
        &mut self,
        item_ref: &ItemRef,
        change: impl FnOnce(&mut Item, &ZonedDateTime) -> Result<()>,
    ) -> Result<Entry> {
        let blockers = self.store.blockers()?;
        self.edit(item_ref, |item, now| {
            if blockers.release(item).is_some() {
                item.attention.waiting_on = None;
            }
            item.attention.attention_at =
                item.attention.attention_at.filter(|back| *back > now.date());
            item.attention.last_touched = to_second(now)?;
            change(item, now)
        })
    }

    /// Edits an open item, and nothing else about it.
    fn edit(
        &mut self,
        item_ref: &ItemRef,
        edit: impl FnOnce(&mut Item, &ZonedDateTime) -> Result<()>,
    ) -> Result<Entry> {
        let now = ZonedDateTime::now();
        let item = self.store.update_item(item_ref, |item| {
            if item.done_at.is_some() {
                bail!(already_done(item_ref));
            }
            edit(item, &now)
        })?;
        let item = item.with_context(|| missing(item_ref))?;
        Ok(Entry::new(item, &self.store.blockers()?, &now))
    }

    /// Finishes every item, or none when one of them does not exist. A doc can have steps left,
    /// because people forget to update them.
    pub fn done(&mut self, item_refs: &[ItemRef]) -> Result<Finished> {
        Store::batch(self, |app| {
            let before = app.released()?;
            let mut items = app.outcomes(&app.pin(item_refs)?, Store::finish_item)?;
            for outcome in &mut items {
                let plans = app.plans(&outcome.entry.item)?;
                outcome.open_steps = plans.map(|plans| plans.open_steps());
            }
            Ok(Finished { items, released: app.released_since(&before)?, trashed: None })
        })
    }

    /// Moves the files of a doc to the trash, and finishes it. Nothing changes when the trash
    /// fails. Refuses anything that is not a doc, because the link of a task can name any file.
    pub fn trash(&mut self, item_ref: &ItemRef) -> Result<Finished> {
        let item = self.show(item_ref)?.item;
        let doc = item.item_ref.clone();
        let (ItemRef::Doc(id), Some(path)) = (&doc, &item.link) else {
            bail!(
                "{item_ref} has no plan in a source folder, so --trash has nothing to move. \
                 To finish it: donna done {}",
                item_ref.short()
            );
        };
        // Another doc can have the path of one that is gone.
        if self.store.plan_files(*id)?.is_empty() {
            bail!("the files of {doc} are gone already");
        }
        let path = Path::new(path);
        let is_inside = |source: &Folder| path != source.path && path.starts_with(&source.path);
        if !self.folders.iter().any(is_inside) {
            bail!("{} is not in a source folder now, so --trash does not move it", path.display());
        }
        let open_steps = self.plans(&item)?.map(|plans| plans.open_steps());
        let files = files_in(path).with_context(|| format!("could not read {}", path.display()))?;
        trash::trash(path)?;
        let finished = self.done(std::slice::from_ref(&doc));
        let mut finished =
            finished.with_context(|| format!("the files of {doc} are in the trash"))?;
        for outcome in &mut finished.items {
            outcome.open_steps = open_steps;
        }
        finished.trashed = Some(files);
        Ok(finished)
    }

    /// Opens finished items again. They keep their deadline, day, project, snooze and wait, and go
    /// to the bottom of the order.
    pub fn reopen(&mut self, item_refs: &[ItemRef]) -> Result<Reopened> {
        Store::batch(self, |app| {
            let before = app.released()?;
            let items = app.outcomes(&app.pin(item_refs)?, Store::reopen_item)?;
            let after = app.released()?;
            let held = before
                .iter()
                .map(|old| &old.item.item_ref)
                .filter(|old| after.iter().all(|entry| entry.item.item_ref != **old));
            let held = held.map(|item_ref| app.show(item_ref)).collect::<Result<_>>()?;
            Ok(Reopened { items, held })
        })
    }

    /// Changes every item, and then reads them all, because one can depend on another.
    fn outcomes(
        &mut self,
        item_refs: &[ItemRef],
        change: impl Fn(&mut Store, &ItemRef, Timestamp) -> Result<bool>,
    ) -> Result<Vec<Outcome>> {
        let now = to_second(&ZonedDateTime::now())?;
        let changed = item_refs.iter().map(|item_ref| change(&mut self.store, item_ref, now));
        let changed: Vec<_> = changed.collect::<Result<_>>()?;
        let outcomes = item_refs.iter().zip(changed);
        outcomes
            .map(|(item_ref, changed)| {
                Ok(Outcome { entry: self.show(item_ref)?, changed, open_steps: None })
            })
            .collect()
    }

    /// Removes tasks for good, finished or not.
    pub fn delete(&mut self, item_refs: &[ItemRef]) -> Result<Deleted> {
        Store::batch(self, |app| {
            let (before, old) = (app.released()?, app.store.blockers()?);
            let mut items = Vec::new();
            for item_ref in &app.pin(item_refs)? {
                if matches!(item_ref, ItemRef::Doc(_)) {
                    bail!(
                        "{item_ref} is a file, so delete can't remove it. If it is finished: \
                         donna done {item_ref}, or donna done {item_ref} --trash"
                    );
                }
                let mut item = app.show(item_ref)?.item;
                // Only the task goes. The doc that it was attached to keeps the choices.
                if let Some(task) = item.task.take() {
                    (item.item_ref, item.link) = (task.item_ref, task.link);
                }
                items.push(Entry { item, verdict: None, priority: None });
                app.store.delete_task(item_ref)?;
            }
            let new = app.store.blockers()?;
            let warnings = app.store.open_items()?.into_iter().filter_map(|item| {
                let warning = new.warning(&item).filter(|_| old.warning(&item).is_none())?;
                Some(format!("{}: {warning}", item.item_ref))
            });
            let warnings = warnings.collect();
            Ok(Deleted { items, released: app.released_since(&before)?, warnings })
        })
    }

    /// The items that were released after `before`, which is an older result of `released`.
    fn released_since(&self, before: &[Entry]) -> Result<Vec<Entry>> {
        let mut released = self.released()?;
        released.retain(|entry| before.iter().all(|old| old.item.item_ref != entry.item.item_ref));
        Ok(released)
    }

    /// The open items whose wait on a task is over, snoozed ones too.
    fn released(&self) -> Result<Vec<Entry>> {
        let blockers = self.store.blockers()?;
        let mut entries = self.in_order(None)?;
        entries.retain(|entry| blockers.release(&entry.item).is_some());
        Ok(entries)
    }

    /// Every task and doc in the database, the finished ones too.
    pub fn export(&self) -> Result<Backup> {
        Ok(Backup::new(to_second(&ZonedDateTime::now())?, self.store.export()?))
    }

    /// Restores an export into an empty database, and returns the number of tasks.
    pub fn import(&mut self, text: &str) -> Result<usize> {
        let mut backup = Backup::parse(text)?;
        for link in backup.tasks.iter_mut().filter_map(|task| task.link.as_mut()) {
            // An older version could save other forms. A relative path means nothing here,
            // because it depends on the folder where the import runs.
            if link.starts_with('/') || link.starts_with("~/") {
                *link = stored_link(link)?;
            }
        }
        self.store.import(&backup)?;
        Ok(backup.tasks.len())
    }
}

/// Every file at `path` or inside it, in order of name. A symlink counts as a file.
fn files_in(path: &Path) -> Result<Vec<String>> {
    if !path.symlink_metadata()?.is_dir() {
        return Ok(vec![path.to_string_lossy().into_owned()]);
    }
    let entries = std::fs::read_dir(path)?.collect::<Result<Vec<_>, _>>()?;
    let mut paths: Vec<_> = entries.into_iter().map(|entry| entry.path()).collect();
    paths.sort();
    let files = paths.iter().map(|path| files_in(path)).collect::<Result<Vec<_>>>()?;
    Ok(files.concat())
}

/// Says why an item can't be moved, and what to do about it.
fn no_place(entry: &Entry, project: Option<&Project>) -> String {
    let (item_ref, id) = (&entry.item.item_ref, entry.item.item_ref.short());
    let Some(project) = project else {
        return format!("{item_ref} is not in TODAY. To add it: donna today {id}");
    };
    if entry.item.attention.project.as_ref() != Some(project) {
        return format!("{item_ref} is not in {project}. To add it: donna edit {id} -p {project}");
    }
    let reason = entry.verdict.as_ref().map_or("not open", |verdict| &verdict.reason);
    format!(
        "{item_ref} has no place in {project} while it is {reason}. \
         To bring it back: donna start {id}, or donna soon {id}"
    )
}

pub(crate) fn already_done(item_ref: &ItemRef) -> String {
    format!("{item_ref} is already done. To bring it back: donna reopen {}", item_ref.short())
}

fn missing(item_ref: &ItemRef) -> String {
    match item_ref {
        ItemRef::Task(_) => format!("{item_ref} does not exist"),
        ItemRef::Doc(_) => {
            format!("{item_ref} does not exist, or its file is not a plan in a source folder now")
        }
        ItemRef::Row(_) => format!("nothing has the row ID {item_ref}"),
    }
}

/// Whether an item has every word, which must be in lowercase. Part of a word is enough.
fn has_words(item: &Item, words: &[&str]) -> bool {
    let attention = &item.attention;
    // A wait on a task is saved as `task:3`, and nobody looks for that.
    let waiting_on = attention.waiting_on.clone().filter(|who| saved_ref(who).is_none());
    let fields = [
        Some(item.title.clone()),
        attention.project.as_ref().map(ToString::to_string),
        // The home folder is in most paths, so it would match nearly everything.
        item.link.clone().map(from_home),
        item.row_id().map(Into::into),
        waiting_on,
    ];
    let fields: Vec<_> = fields.into_iter().flatten().map(|text| text.to_lowercase()).collect();
    words.iter().all(|word| fields.iter().any(|field| field.contains(word)))
}

fn to_second(now: &ZonedDateTime) -> Result<Timestamp> {
    Ok(now.timestamp().round(Unit::Second)?)
}

/// Keeps line breaks and terminal escape codes out of the lists that print a title.
pub(crate) fn one_line(text: &str) -> String {
    let text = text.replace(char::is_control, " ");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn stored_title(title: &str) -> Result<String> {
    let title = one_line(title);
    if title.is_empty() {
        bail!("a task needs a title");
    }
    Ok(title)
}

/// A link is plain text, except that a path gets the form of `real_path`. Otherwise it would work
/// only from the folder where the command ran, and one file could have several links.
fn stored_link(link: &str) -> Result<String> {
    let link = link.trim();
    if link.is_empty() || link.contains(char::is_control) {
        bail!("a link must be one line of text");
    }
    // A row ID is never a path, even when a folder here has the same name.
    if is_row_id(link) || link.contains("://") {
        return Ok(link.to_owned());
    }
    let path = expand_home(link);
    let looks_like_a_path = path.is_absolute() || link.starts_with("./") || link.starts_with("../");
    if !looks_like_a_path && !path.exists() {
        return Ok(link.to_owned());
    }
    let path = real_path(&path)?;
    Ok(path.to_str().context("the path is not valid UTF-8")?.to_owned())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn titles_are_one_clean_line() {
        assert_eq!(one_line("  call\n\tthe  printer "), "call the printer");
        assert_eq!(one_line("a\u{1b}[31mb"), "a [31mb");
        assert_eq!(one_line(" \n "), "");
    }

    #[test]
    fn links_stay_as_typed_unless_they_are_paths() {
        for link in ["ENG-245", "https://example.test/a?b=c", "missing/plan.md"] {
            assert_eq!(stored_link(link).unwrap(), link);
        }
        let file = stored_link("Cargo.toml").unwrap();
        assert!(Path::new(&file).is_absolute() && file.ends_with("/Cargo.toml"), "{file}");
        let folder = stored_link("src").unwrap();
        assert!(Path::new(&folder).is_absolute() && folder.ends_with("/src"), "{folder}");
        // It exists, but a row ID and a URL are never paths.
        for link in ["file:///tmp", "file:///tmp/", "ENG-1", "notes about src", "a/../b"] {
            assert_eq!(stored_link(link).unwrap(), link);
        }
        let home = dirs::home_dir().unwrap();
        for link in ["~/missing-kite/a.md", " ~/missing-kite/b/../a.md/ "] {
            let expected = real_path(&home.join("missing-kite/a.md")).unwrap();
            assert_eq!(stored_link(link).unwrap(), expected.to_str().unwrap());
        }
        let missing = stored_link("./missing-kite.md").unwrap();
        assert!(missing.starts_with('/') && !missing.contains("/./"), "{missing}");
        assert!(stored_link(" ").is_err());
        assert!(stored_link("a\nb").is_err());
    }
}
