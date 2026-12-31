//! Prints items as text.

use std::borrow::Cow;
use std::io::{self, Write};

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;

use crate::app::{Deleted, Entry, Finished, Found, History, Outcome, Projects, Reopened};
use crate::item::{Item, Place, Progress, Project};
use crate::paths::from_home;
use crate::sources::Folder;
use crate::steps::{Plan, Plans, State};
use crate::style::{Style, fit, width};
use crate::triage::Group;

const INDENT: usize = 2;
/// Between the number, the place and the title.
const SMALL_GAP: usize = 2;
const GAP: usize = 3;
/// A narrow terminal cuts the notes to this width before it cuts any title.
const NOTE_WIDTH: usize = 30;
/// Titles keep at least this width, and then the notes are cut again.
const MIN_TITLE_WIDTH: usize = 20;
/// Where the notes start when nothing is cut. A longer title moves only its own note.
const MAX_TITLE_COLUMN: usize = 60;
const MAX_ROW_ID: usize = 12;
/// The labels of `details`.
const LABEL: usize = 9;

/// Says what a command did, and where the item is now.
pub fn result(out: &mut impl Write, result: &str, entry: &Entry, style: Style) -> io::Result<()> {
    let start = format!("{result} {}  ", entry.item.item_ref.short());
    let (group, note) = match &entry.verdict {
        Some(verdict) => (verdict.group.name(), verdict.note.as_deref()),
        None => ("", None),
    };
    let arrow = if group.is_empty() { "" } else { "  → " };
    let note = note.map(|note| format!(", {note}")).unwrap_or_default();
    let title = Title::new(entry, true);
    let room = style.width.map(|columns| {
        let taken = width(&start) + width(arrow) + width(group) + width(&note);
        columns.saturating_sub(taken).max(MIN_TITLE_WIDTH)
    });
    let title = title.cut(room).styled(style);
    writeln!(out, "{start}{title}{arrow}{}{note}", style.bold(group))
}

/// Says what `done` did, and then has a line for each item that can go on now.
/// Each line starts with `indent` spaces, which `style` leaves room for.
pub fn finished(
    out: &mut impl Write,
    done: &Finished,
    indent: usize,
    style: Style,
) -> io::Result<()> {
    for Outcome { entry, changed, open_steps } in &done.items {
        write!(out, "{:indent$}", "")?;
        result(out, if *changed { "Done" } else { "Already done" }, entry, style)?;
        match open_steps.filter(|_| *changed) {
            None | Some(0) => {}
            Some(1) => writeln!(out, "{:indent$}1 step in the doc is still open", "")?,
            Some(count) => writeln!(out, "{:indent$}{count} steps in the doc are still open", "")?,
        }
    }
    for path in done.trashed.iter().flatten() {
        writeln!(out, "{:indent$}Moved to the trash: {}", "", from_home(path.clone()))?;
    }
    for entry in &done.released {
        write!(out, "{:indent$}", "")?;
        result(out, "Ready", entry, style)?;
    }
    Ok(())
}

/// Says what `reopen` did, and then has a line for each item that waits again.
pub fn reopened(out: &mut impl Write, reopened: &Reopened, style: Style) -> io::Result<()> {
    for Outcome { entry, changed, .. } in &reopened.items {
        result(out, if *changed { "Reopened" } else { "Already open" }, entry, style)?;
    }
    for entry in &reopened.held {
        result(out, "Waiting", entry, style)?;
    }
    Ok(())
}

/// Says what `delete` did, and how to add each open task again.
pub fn deleted(out: &mut impl Write, deleted: &Deleted, style: Style) -> io::Result<()> {
    for entry in &deleted.items {
        result(out, "Deleted", entry, style)?;
    }
    for entry in &deleted.released {
        result(out, "Ready", entry, style)?;
    }
    let items = deleted.items.iter().map(|entry| &entry.item);
    for item in items.filter(|item| item.done_at.is_none()) {
        writeln!(out, "To add it again: {}", add_command(item))?;
    }
    Ok(())
}

/// The command that adds the same task. It can't bring back the place, a start, a
/// snooze or a wait.
fn add_command(item: &Item) -> String {
    let attention = &item.attention;
    let mut command = "donna add".to_owned();
    if let Some(project) = &attention.project {
        command += &format!(" -p {project}");
    }
    if let Some(due) = attention.due {
        command += &format!(" --due {due}");
    }
    if attention.planned_for.is_some() {
        command += " --today";
    }
    if let Some(urgency) = attention.urgency {
        command += &format!(" --{}", urgency.as_str());
    }
    if let Some(link) = &item.link {
        command += &format!(" --link={}", quoted(link));
    }
    // A title can start with a hyphen, and would look like a flag.
    let end = if item.title.starts_with('-') { " --" } else { "" };
    command + end + " " + &quoted(&item.title)
}

/// Text that a shell reads as one word, unchanged.
fn quoted(text: &str) -> String {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "-_./:".contains(c);
    if text.chars().all(is_plain) {
        text.into()
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

/// Prints the groups that `shown` accepts, and then a count of each other group.
/// Finished items have no group, and are always printed, as DONE.
/// Expects the entries of a group side by side. When they are all from one project, `project` names it
/// once, above the groups.
pub fn groups(
    out: &mut impl Write,
    entries: &[Entry],
    shown: impl Fn(Group) -> bool,
    project: Option<&Project>,
    style: Style,
) -> io::Result<()> {
    let is_shown = |entry: &Entry| entry.group().is_none_or(&shown);
    let rows: Vec<_> = entries.iter().filter(|entry| is_shown(entry)).collect();
    let about = if project.is_some() { About::Group } else { About::Everything };
    let columns = Columns::new(&rows, about, style.width);
    if let Some(project) = project.filter(|_| !rows.is_empty()) {
        writeln!(out, "  {}{project}\n", style.dim("Project  "))?;
    }
    let mut first = true;
    for entries in entries.chunk_by(|a, b| a.group() == b.group()) {
        if !is_shown(&entries[0]) {
            continue;
        }
        if !first {
            write!(out, "\n\n")?;
        }
        first = false;
        heading(out, group_name(&entries[0]), entries.len(), style)?;
        for entry in entries {
            columns.row(out, entry, style)?;
        }
    }
    let counts = counts(entries, |entry| !is_shown(entry));
    if !counts.is_empty() {
        if !first {
            write!(out, "\n\n")?;
        }
        writeln!(out, "  {}", style.dim(&counts))?;
    }
    Ok(())
}

/// The size of each group that `counted` accepts, such as `22 later · 1 snoozed`.
/// Expects the entries of a group side by side.
pub(crate) fn counts(entries: &[Entry], counted: impl Fn(&Entry) -> bool) -> String {
    let groups = entries.chunk_by(|a, b| a.group() == b.group());
    let groups = groups.filter(|group| counted(&group[0]));
    let counts =
        groups.map(|group| format!("{} {}", group.len(), group_name(&group[0]).to_lowercase()));
    counts.collect::<Vec<_>>().join(" · ")
}

/// Prints the rows of `groups`, or of `project` when there is one, for a view that can select a row.
/// Returns the line of each entry, from 0.
pub(crate) fn selectable(
    out: &mut impl Write,
    entries: &[Entry],
    project: Option<&Project>,
    style: Style,
) -> io::Result<Vec<usize>> {
    let rows: Vec<_> = entries.iter().collect();
    let about = if project.is_some() { About::Project } else { About::Everything };
    let columns = Columns::new(&rows, about, style.width);
    let (mut lines, mut line) = (Vec::new(), 0);
    // A project is one list, and the items with no place are apart from the others.
    let is_together = |a: &Entry, b: &Entry| match project {
        Some(_) => a.priority.is_some() == b.priority.is_some(),
        None => a.group() == b.group(),
    };
    for group in entries.chunk_by(is_together) {
        if line > 0 {
            writeln!(out)?;
            line += 1;
        }
        match project {
            None => heading(out, group_name(&group[0]), group.len(), style)?,
            Some(project) if line == 0 => {
                heading(out, &project.to_string(), entries.len(), style)?;
            }
            Some(_) => {}
        }
        if project.is_none() || line == 0 {
            line += HEADING_LINES;
        }
        for entry in group {
            columns.row(out, entry, style)?;
            lines.push(line);
            line += 1;
        }
    }
    Ok(lines)
}

/// The name of a group or project, and the blank line under it.
pub(crate) const HEADING_LINES: usize = 2;

fn heading(out: &mut impl Write, name: &str, count: usize, style: Style) -> io::Result<()> {
    writeln!(out, "  {}  {}\n", style.bold(name), style.dim(&count.to_string()))
}

/// Prints finished items under the day they were finished on, and then counts the older ones.
pub fn history(
    out: &mut impl Write,
    history: &History,
    project: Option<&Project>,
    style: Style,
) -> io::Result<()> {
    let rows: Vec<_> = history.entries.iter().map(|(_, entry)| entry).collect();
    let about = if project.is_some() { About::Group } else { About::Everything };
    let columns = Columns::new(&rows, about, style.width);
    if let Some(project) = project.filter(|_| !rows.is_empty()) {
        writeln!(out, "  {}{project}\n", style.dim("Project  "))?;
    }
    for (i, entries) in history.entries.chunk_by(|a, b| a.0 == b.0).enumerate() {
        if i > 0 {
            write!(out, "\n\n")?;
        }
        let name = format!("DONE {}", day_name(entries[0].0, history.today));
        heading(out, &name, entries.len(), style)?;
        for (_, entry) in entries {
            columns.row(out, entry, style)?;
        }
    }
    if history.older > 0 {
        write!(out, "{}", if rows.is_empty() { "\n" } else { "\n\n" })?;
        writeln!(out, "  {}", style.dim(&format!("{} older", history.older)))?;
    }
    Ok(())
}

fn day_name(day: Date, today: Date) -> String {
    if day == today {
        return "TODAY".into();
    }
    if day.tomorrow().is_ok_and(|next| next == today) {
        return "YESTERDAY".into();
    }
    let format = if day.year() == today.year() { "%a %-d %b" } else { "%a %-d %b %Y" };
    day.strftime(format).to_string().to_uppercase()
}

/// Prints one project as a single list, in the order of `App::project_list`. The snoozed items
/// are only counted, unless `all` is set.
pub fn project(
    out: &mut impl Write,
    entries: &[Entry],
    project: &Project,
    all: bool,
    style: Style,
) -> io::Result<()> {
    writeln!(out, "  {}{project}\n", style.dim("Project  "))?;
    let is_shown = |entry: &&Entry| all || entry.group() != Some(Group::Snoozed);
    let rows: Vec<_> = entries.iter().filter(is_shown).collect();
    let columns = Columns::new(&rows, About::Project, style.width);
    for (i, entry) in rows.iter().enumerate() {
        if i > 0 && entry.priority.is_none() && rows[i - 1].priority.is_some() {
            writeln!(out)?;
        }
        columns.row(out, entry, style)?;
    }
    let hidden = entries.len() - rows.len();
    if hidden > 0 {
        if !rows.is_empty() {
            write!(out, "\n\n")?;
        }
        writeln!(out, "  {}", style.dim(&format!("{hidden} snoozed")))?;
    }
    Ok(())
}

/// Prints what `find` matched as one short list. The finished items are only counted, unless
/// `all` is set.
pub fn found(
    out: &mut impl Write,
    found: &Found,
    project: Option<&Project>,
    all: bool,
    style: Style,
) -> io::Result<()> {
    let done = if all { &found.done[..] } else { &[] };
    let rows: Vec<_> = found.open.iter().chain(done).collect();
    let hidden = found.done.len() - done.len();
    if rows.is_empty() {
        let open = if hidden > 0 { "open " } else { "" };
        writeln!(out, "  Nothing {open}matches{}.", scope(project))?;
    }
    let columns = Columns::new(&rows, About::Search, style.width);
    for entry in rows {
        columns.row(out, entry, style)?;
    }
    if hidden > 0 {
        writeln!(out, "\n  {}", style.dim(&format!("{hidden} done")))?;
    }
    Ok(())
}

/// Prints the first item of TODAY with its link in full, and then counts the rest.
pub fn next(out: &mut impl Write, first: &Entry, rest: &[Entry], style: Style) -> io::Result<()> {
    let mut entry = first.clone();
    // A row ID is short enough to stay beside the title.
    let link = entry.item.link.take_if(|link| !is_row_id(link));
    // There is only one title, so it is never cut.
    let columns = Columns::new(&[&entry], About::Everything, None);
    columns.row(out, &entry, style)?;
    if let Some(link) = link {
        let indent = INDENT + columns.item_ref + SMALL_GAP;
        writeln!(out, "{:indent$}{}", "", style.dim(&from_home(link)))?;
    }
    if !rest.is_empty() {
        let is_overdue = |entry: &&Entry| entry.verdict.as_ref().is_some_and(|v| v.overdue);
        let overdue = match rest.iter().filter(is_overdue).count() {
            0 => String::new(),
            count => format!(", {count} overdue"),
        };
        writeln!(out, "\n  {}", style.dim(&format!("{} more today{overdue}", rest.len())))?;
    }
    Ok(())
}

/// What the text around a row already says, so the row does not.
#[derive(Clone, Copy, PartialEq)]
enum About {
    /// Groups of items from any project. Each row names its project.
    Everything,
    /// Groups of items from one project.
    Group,
    /// One project with no groups. Each row has its full reason.
    Project,
    /// Items from any project and group, with no places. Each row names its group.
    Search,
}

/// The widths that every row of one list shares.
struct Columns {
    item_ref: usize,
    /// Zero when no row has a place, and then there is no such column.
    place: usize,
    title: usize,
    /// Zero when the rows do not name their group.
    group: usize,
    note: usize,
    /// The room for the title and note, or `None` when nothing should be cut.
    room: Option<usize>,
    about: About,
}

impl Columns {
    fn new(rows: &[&Entry], about: About, line: Option<usize>) -> Self {
        let item_ref = rows.iter().map(|entry| width(&number(entry))).max().unwrap_or(0);
        let places = rows.iter().filter(|_| about != About::Search);
        let place = places.filter_map(|entry| Some(width(&place(entry)?))).max().unwrap_or(0);
        let groups = rows.iter().filter(|_| about == About::Search);
        let group = groups.map(|entry| group_name(entry).len()).max().unwrap_or(0);
        let mut columns = Self { item_ref, place, title: 0, group, note: 0, room: None, about };
        // A title with no note beside it can use the whole line, so it does not count here.
        for entry in rows {
            if let Some(note) = columns.note_of(entry) {
                columns.title = columns.title.max(columns.title_of(entry).width());
                columns.note = columns.note.max(width(&note));
            }
        }
        let start = INDENT + item_ref + SMALL_GAP + if place > 0 { place + SMALL_GAP } else { 0 };
        let start = start + if group > 0 { group + SMALL_GAP } else { 0 };
        columns.room = line.map(|line| line.saturating_sub(start).max(MIN_TITLE_WIDTH));
        let (title, note) = (columns.title, columns.note);
        match columns.room.map(|room| room.saturating_sub(GAP)) {
            None => columns.title = title.min(MAX_TITLE_COLUMN),
            Some(room) if title + note > room => {
                let note = note.min(NOTE_WIDTH);
                columns.title = title.min(room.saturating_sub(note).max(MIN_TITLE_WIDTH));
                columns.note = note.min(room.saturating_sub(columns.title));
            }
            Some(_) => {}
        }
        columns
    }

    fn title_of(&self, entry: &Entry) -> Title {
        Title::new(entry, matches!(self.about, About::Everything | About::Search))
    }

    fn note_of<'a>(&self, entry: &'a Entry) -> Option<Cow<'a, str>> {
        let Some(verdict) = &entry.verdict else {
            let done_at = entry.item.done_at.filter(|_| self.about == About::Search)?;
            let day = done_at.to_zoned_datetime(TimeZone::system()).date();
            return Some(day.to_string().into());
        };
        match self.about {
            About::Project => Some(verdict.reason.as_str().into()),
            // Every row has a group beside its title, so it always has a note too.
            About::Search => Some(verdict.note.as_deref().unwrap_or_default().into()),
            About::Everything | About::Group => verdict.note.as_deref().map(Into::into),
        }
    }

    fn row(&self, out: &mut impl Write, entry: &Entry, style: Style) -> io::Result<()> {
        let item_ref = format!("{:>1$}", number(entry), self.item_ref);
        write!(out, "{:INDENT$}{}{:SMALL_GAP$}", "", style.dim(&item_ref), "")?;
        if self.place > 0 {
            let place = place(entry).unwrap_or_default();
            let padding = self.place - width(&place) + SMALL_GAP;
            write!(out, "{}{:padding$}", style.bold(&place), "")?;
        }
        let title = self.title_of(entry);
        let Some(note) = self.note_of(entry) else {
            return writeln!(out, "{}", title.cut(self.room).styled(style));
        };
        let title = title.cut(self.room.map(|_| self.title));
        let note = if self.room.is_some() { fit(&note, self.note) } else { note.into_owned() };
        let overdue = entry.verdict.as_ref().is_some_and(|verdict| verdict.overdue);
        let has_note = !note.is_empty();
        let note = if overdue { style.red(&note) } else { style.dim(&note) };
        let padding = self.title.saturating_sub(title.width()) + GAP;
        write!(out, "{}{:padding$}", title.styled(style), "")?;
        if self.group > 0 {
            let name = group_name(entry);
            if !has_note {
                return writeln!(out, "{name}");
            }
            let width = self.group + SMALL_GAP;
            write!(out, "{name:<width$}")?;
        }
        writeln!(out, "{note}")
    }
}

fn group_name(entry: &Entry) -> &'static str {
    entry.group().map_or("DONE", Group::name)
}

/// The number that names the item. The period tells it apart from the place.
fn number(entry: &Entry) -> String {
    format!("{}.", entry.item.item_ref.short())
}

fn place(entry: &Entry) -> Option<String> {
    entry.priority.map(|number| Place(number).to_string())
}

/// Prints a row for each project, and then a count of the items with none.
pub fn projects(out: &mut impl Write, list: &Projects, style: Style) -> io::Result<()> {
    let name_width = list.projects.iter().map(|p| width(&p.project.to_string())).max();
    let open_width = list.projects.iter().map(|p| p.open.to_string().len()).max();
    let (name_width, open_width) = (name_width.unwrap_or(0), open_width.unwrap_or(0));
    for count in &list.projects {
        let name = count.project.to_string();
        let padding = name_width - width(&name) + GAP;
        write!(out, "  {}{:padding$}", style.bold(&name), "")?;
        write!(out, "{}", style.dim(&format!("{:>open_width$} open", count.open)))?;
        if count.today > 0 {
            write!(out, "{:GAP$}{} today", "", count.today)?;
        }
        writeln!(out)?;
    }
    if list.projects.is_empty() {
        writeln!(out, "  No open task has a project.")?;
    }
    if list.no_project > 0 {
        let text = format!("{} open with no project", list.no_project);
        writeln!(out, "\n  {}", style.dim(&text))?;
    }
    Ok(())
}

/// Prints a row for each folder that Donna reads.
pub fn sources(out: &mut impl Write, folders: &[Folder], style: Style) -> io::Result<()> {
    if folders.is_empty() {
        writeln!(out, "  There are no sources yet.")?;
        return writeln!(
            out,
            "  To add a folder of markdown plans: donna source add folder <path>"
        );
    }
    let name_width = folders.iter().map(|folder| width(&folder.name)).max().unwrap_or(0);
    for folder in folders {
        let padding = name_width - width(&folder.name) + GAP;
        let path = style.dim(&from_home(folder.path.display().to_string()));
        let missing = if folder.exists { "" } else { "   missing" };
        writeln!(out, "  {}{:padding$}{path}{}", style.bold(&folder.name), "", style.red(missing))?;
        if let Some(markers) = &folder.plan_markers {
            let markers: Vec<_> = markers.iter().map(|marker| format!("\"{marker}\"")).collect();
            let text = match markers.as_slice() {
                [] => "every markdown file is a plan".into(),
                markers => format!("a line of a plan starts with {}", markers.join(" or ")),
            };
            writeln!(out, "  {:1$}{text}", "", name_width + GAP)?;
        }
        if let Some(project) = &folder.project {
            writeln!(out, "  {:1$}new docs go to the project {project}", "", name_width + GAP)?;
        }
    }
    Ok(())
}

/// Names the project at the end of a sentence, such as "Nothing is open in garden."
pub fn scope(project: Option<&Project>) -> String {
    project.map(|project| format!(" in {project}")).unwrap_or_default()
}

/// A title with its project, and a mark that says the item has a link.
struct Title {
    /// Starts with the project, which is `prefix` bytes long.
    text: String,
    prefix: usize,
    mark: String,
}

impl Title {
    fn new(entry: &Entry, with_project: bool) -> Self {
        let project = entry.item.attention.project.as_ref().filter(|_| with_project);
        let project = project.map(|project| format!("{project}: ")).unwrap_or_default();
        let mark = match (entry.item.row_id(), &entry.item.link) {
            (Some(row_id), _) => format!("  {row_id}"),
            (None, Some(_)) => " ↗".into(),
            (None, None) => String::new(),
        };
        Self { text: format!("{project}{}", entry.item.title), prefix: project.len(), mark }
    }

    fn width(&self) -> usize {
        width(&self.text) + width(&self.mark)
    }

    /// Cuts the text, never the mark.
    fn cut(mut self, columns: Option<usize>) -> Self {
        if let Some(columns) = columns {
            self.text = fit(&self.text, columns.saturating_sub(width(&self.mark)));
        }
        self
    }

    fn styled(&self, style: Style) -> String {
        // A narrow terminal can cut the project too.
        let (project, title) = self.text.split_at_checked(self.prefix).unwrap_or((&self.text, ""));
        format!("{}{title}{}", style.dim(project), style.dim(&self.mark))
    }
}

/// A row ID such as `ENG-245` is short enough to print in a list.
pub(crate) fn is_row_id(link: &str) -> bool {
    link.len() <= MAX_ROW_ID
        && link.split_once('-').is_some_and(|(prefix, number)| {
            prefix.starts_with(|c: char| c.is_ascii_uppercase())
                && prefix.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
                && !number.is_empty()
                && number.bytes().all(|b| b.is_ascii_digit())
        })
}

pub fn details(out: &mut impl Write, entry: &Entry, style: Style) -> io::Result<()> {
    let item = &entry.item;
    let attention = &item.attention;
    writeln!(out, "  {}  {}\n", style.dim(&item.item_ref.short()), style.bold(&item.title))?;
    let mut field = |label: &str, value: &str| {
        writeln!(out, "  {}{value}", style.dim(&format!("{label:<LABEL$}")))
    };
    if let Some(project) = &attention.project {
        field("Project", &project.to_string())?;
    }
    if let Some(link) = &item.link {
        field("Link", &from_home(link.clone()))?;
    }
    if let Some(task) = &item.task {
        field("Task", &task.item_ref.short())?;
        if let Some(row_id) = item.row_id() {
            field("Row", row_id)?;
        }
    }
    if let Some(verdict) = &entry.verdict {
        field("Group", &format!("{} ({})", verdict.group.name(), verdict.reason))?;
    }
    if item.progress == Progress::InProgress {
        field("Started", "yes")?;
    }
    if let Some(urgency) = attention.urgency {
        field("Urgency", urgency.as_str())?;
    }
    if let Some(day) = attention.planned_for {
        field("Planned", &day.to_string())?;
    }
    if let Some(due) = attention.due {
        field("Due", &due.to_string())?;
    }
    if let Some(back) = attention.attention_at {
        field("Back on", &back.to_string())?;
    }
    if let Some(who) = &attention.waiting_on {
        field("Waiting", who)?;
    }
    field("Added", &local(item.created_at))?;
    field("Touched", &local(attention.last_touched))?;
    if let Some(done_at) = item.done_at {
        field("Done", &local(done_at))?;
    }
    Ok(())
}

/// Prints the steps of each plan of a doc: a count, and then the ones that are blocked or that have
/// a status of their own. Ends with the next step.
pub fn plans(out: &mut impl Write, item: &Item, plans: &Plans, style: Style) -> io::Result<()> {
    let indent = INDENT + LABEL;
    for plan in &plans.plans {
        write!(out, "\n  {}", style.dim(&format!("{:<LABEL$}", "Plan")))?;
        // The path of a loose file is printed already.
        if item.link.as_ref() != Some(&plan.path) {
            write!(out, "{}\n{:indent$}", from_home(plan.path.clone()), "")?;
        }
        writeln!(out, "{}", count_steps(plan))?;
        let is_shown = |state| matches!(state, State::Blocked | State::Other);
        for step in plan.steps.iter().filter(|step| is_shown(step.state)) {
            let status = if step.status.is_empty() { "no status" } else { &step.status };
            let room = style.width.map(|columns| columns.saturating_sub(indent));
            let text = format!("{} · {status}", step.title);
            let text = room.map_or(text.clone(), |room| fit(&text, room.max(MIN_TITLE_WIDTH)));
            writeln!(out, "{:indent$}{}", "", style.dim(&text))?;
        }
    }
    let next = plans.next_step.as_ref().map(|next| next.title.as_str());
    let next = next.or(plans.note.as_deref()).unwrap_or_default();
    writeln!(out, "\n  {}{next}", style.dim(&format!("{:<LABEL$}", "Next")))
}

/// Such as `3 steps: 1 done, 2 not started`.
fn count_steps(plan: &Plan) -> String {
    let count = |state| plan.steps.iter().filter(|step| step.state == state).count();
    let counts = [State::Done, State::Other, State::NotStarted, State::Blocked]
        .map(|state| (count(state), state.name()));
    let counts: Vec<_> =
        counts.iter().filter(|(n, _)| *n > 0).map(|(n, name)| format!("{n} {name}")).collect();
    match plan.steps.len() {
        0 => "no steps with a status".into(),
        1 => format!("1 step: {}", counts.join(", ")),
        steps => format!("{steps} steps: {}", counts.join(", ")),
    }
}

fn local(time: Timestamp) -> String {
    time.to_zoned_datetime(TimeZone::system()).strftime("%Y-%m-%d %H:%M").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_named_from_today() {
        let name = |day: &str| day_name(day.parse().unwrap(), "2027-01-02".parse().unwrap());
        assert_eq!(name("2027-01-02"), "TODAY");
        assert_eq!(name("2027-01-01"), "YESTERDAY");
        assert_eq!(name("2026-12-31"), "THU 31 DEC 2026");
        // The clock was wrong.
        assert_eq!(name("2027-01-03"), "SUN 3 JAN");
    }

    use crate::item::{Attention, Item, ItemRef};
    use crate::triage::Verdict;

    fn entry(id: i64, title: &str, link: Option<&str>, group: Group, note: Option<&str>) -> Entry {
        let epoch = Timestamp::UNIX_EPOCH;
        let item = Item {
            item_ref: ItemRef::Task(id),
            title: title.into(),
            link: link.map(Into::into),
            task: None,
            created_at: epoch,
            done_at: None,
            progress: Progress::NotStarted,
            attention: Attention::new(epoch),
        };
        let reason = "the full reason".into();
        let overdue = note.is_some_and(|note| note.starts_with("overdue"));
        let verdict =
            Verdict { group, reason, note: note.map(Into::into), overdue, leftover: false };
        Entry { item, verdict: Some(verdict), priority: None }
    }

    fn sample() -> Vec<Entry> {
        use Group::*;
        let long = "Refresh the settings screen so that long names wrap and stay readable";
        let mut entries = vec![
            entry(1, "Return the books", Some("/tmp/a.md"), Today, Some("overdue by 3 days")),
            entry(12, "Fix the tap", Some("ENG-245"), Today, None),
            entry(3, long, Some("https://example.test/"), Soon, Some("due in 5 days")),
            entry(4, "Build a kite", None, Later, None),
            entry(5, "Sort photos", None, Snoozed, Some("for 3 days")),
        ];
        entries[0].priority = Some(1);
        entries[1].priority = Some(2);
        entries
    }

    fn open_groups(entries: &[Entry], style: Style) -> String {
        let mut out = Vec::new();
        let shown = |group| !matches!(group, Group::Later | Group::Snoozed);
        groups(&mut out, entries, shown, None, style).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn a_pipe_gets_whole_titles() {
        let expected = "  TODAY  2

   1.  P1  Return the books ↗                                             overdue by 3 days
  12.  P2  Fix the tap  ENG-245


  SOON  1

   3.      Refresh the settings screen so that long names wrap and stay readable ↗   due in 5 days


  1 later · 1 snoozed
";
        assert_eq!(open_groups(&sample(), Style::new(false, None)), expected);
    }

    #[test]
    fn a_terminal_gets_titles_that_fit() {
        let expected = "  TODAY  2

   1.  P1  Return the books ↗                                  overdue by 3 days
  12.  P2  Fix the tap  ENG-245


  SOON  1

   3.      Refresh the settings screen so that long names… ↗   due in 5 days


  1 later · 1 snoozed
";
        let text = open_groups(&sample(), Style::new(false, Some(80)));
        assert_eq!(text, expected);
    }

    #[test]
    fn lines_fit_in_narrow_terminals() {
        for columns in [40, 50, 80, 100] {
            for line in open_groups(&sample(), Style::new(false, Some(columns))).lines() {
                assert!(width(line) <= columns, "{columns}: {line}");
            }
        }
        let text = open_groups(&sample(), Style::new(false, Some(40)));
        assert!(text.contains("   1.  P1  Return the books ↗     overd…\n"), "{text}");
        assert!(text.contains("   3.      Refresh the setti… ↗   due i…\n"), "{text}");
    }

    #[test]
    fn emphasis_does_not_move_the_columns() {
        let mut text = open_groups(&sample(), Style::new(true, Some(80)));
        assert!(text.contains("\x1b[31moverdue by 3 days\x1b[0m"), "{text}");
        assert!(text.contains("\x1b[1mTODAY\x1b[0m"), "{text}");
        for code in ["\x1b[0m", "\x1b[1m", "\x1b[2m", "\x1b[31m"] {
            text = text.replace(code, "");
        }
        assert_eq!(text, open_groups(&sample(), Style::new(false, Some(80))));
    }

    #[test]
    fn results_say_where_the_item_is_now() {
        let print = |entry: &Entry, width| {
            let mut out = Vec::new();
            result(&mut out, "Set", entry, Style::new(false, width)).unwrap();
            String::from_utf8(out).unwrap()
        };
        let mut sample = sample();
        assert_eq!(print(&sample[1], None), "Set 12  Fix the tap  ENG-245  → TODAY\n");
        assert_eq!(print(&sample[4], None), "Set 5  Sort photos  → SNOOZED, for 3 days\n");
        assert!(width(print(&sample[2], Some(60)).trim_end()) <= 60);
        sample[3].verdict = None;
        assert_eq!(print(&sample[3], None), "Set 4  Build a kite\n");
    }

    #[test]
    fn a_project_is_part_of_the_title_unless_the_list_has_only_one() {
        let mut entries = sample();
        let project: Project = "garden-and-orchard".parse().unwrap();
        entries[0].item.attention.project = Some(project.clone());
        let text = open_groups(&entries, Style::new(false, None));
        assert!(text.contains("   1.  P1  garden-and-orchard: Return the books ↗   "), "{text}");
        for columns in [40, 50, 80] {
            for line in open_groups(&entries, Style::new(false, Some(columns))).lines() {
                assert!(width(line) <= columns, "{columns}: {line}");
            }
        }
        let text = open_groups(&entries, Style::new(true, Some(80)));
        assert!(text.contains("\x1b[2mgarden-and-orchard: \x1b[0mReturn"), "{text}");

        let mut out = Vec::new();
        let plain = Style::new(false, None);
        groups(&mut out, &entries[..1], |_| true, Some(&project), plain).unwrap();
        let expected = "  Project  garden-and-orchard\n\n  TODAY  1\n\n  \
                      1.  P1  Return the books ↗   overdue by 3 days\n";
        assert_eq!(String::from_utf8(out).unwrap(), expected);
    }

    #[test]
    fn a_project_is_one_list_with_the_unnumbered_items_last() {
        let project_name: Project = "garden".parse().unwrap();
        let print = |entries: &[Entry], all, width| {
            let mut out = Vec::new();
            project(&mut out, entries, &project_name, all, Style::new(false, width)).unwrap();
            String::from_utf8(out).unwrap()
        };
        let mut entries = vec![
            entry(103, "Oil the gate", None, Group::Today, None),
            entry(4, "Build a kite", None, Group::Later, None),
            entry(9, "Book the band", None, Group::Waiting, Some("Robin")),
            entry(5, "Sort photos", None, Group::Snoozed, Some("for 3 days")),
        ];
        entries[0].priority = Some(9);
        entries[1].priority = Some(10);
        let expected = "  Project  garden

  103.  P9   Oil the gate    the full reason
    4.  P10  Build a kite    the full reason

    9.       Book the band   the full reason


  1 snoozed
";
        assert_eq!(print(&entries, false, None), expected);
        let all = print(&entries, true, None);
        assert!(all.ends_with("reason\n    5.       Sort photos     the full reason\n"), "{all}");
        assert_eq!(print(&entries[3..], false, None), "  Project  garden\n\n  1 snoozed\n");

        entries[0].item.title = "Oil the gate and every hinge on the long fence".into();
        for columns in [40, 50, 80] {
            for line in print(&entries, true, Some(columns)).lines() {
                assert!(width(line) <= columns, "{columns}: {line}");
            }
        }
    }

    #[test]
    fn only_short_row_ids_are_printed() {
        for link in ["ENG-245", "T2-1", "ABCDEFGH-123"] {
            assert!(is_row_id(link), "{link}");
        }
        for link in ["eng-245", "ENG-", "-245", "2T-1", "ENG-24x", "ABCDEFGH-1234", "a/ENG-1"] {
            assert!(!is_row_id(link), "{link}");
        }
    }
}
