//! Prints items as text.

use std::io::{self, Write};

use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::app::{Entry, Projects};
use crate::item::{Progress, Project};
use crate::style::{Style, fit, width};
use crate::triage::Group;

const INDENT: usize = 4;
const GAP: usize = 3;
/// A narrow terminal cuts the notes to this width before it cuts any title.
const NOTE_WIDTH: usize = 30;
/// Titles keep at least this width, and then the notes are cut again.
const MIN_TITLE_WIDTH: usize = 20;
/// Where the notes start when nothing is cut. A longer title moves only its own note.
const MAX_TITLE_COLUMN: usize = 60;
const MAX_ROW_ID: usize = 12;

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

/// Prints the groups that `shown` accepts, and then a count of each other group.
/// Expects the entries in group order. When they are all from one project, `project` names it
/// once, above the groups.
pub fn groups(
    out: &mut impl Write,
    entries: &[Entry],
    shown: impl Fn(Group) -> bool,
    project: Option<&Project>,
    style: Style,
) -> io::Result<()> {
    let is_shown = |entry: &Entry| entry.group().is_some_and(&shown);
    let rows: Vec<_> = entries.iter().filter(|entry| is_shown(entry)).collect();
    let columns = Columns::new(&rows, project.is_none(), style.width);
    if let Some(project) = project.filter(|_| !rows.is_empty()) {
        writeln!(out, "  {}{project}\n", style.dim("Project  "))?;
    }
    let mut first = true;
    let mut counts = Vec::new();
    for entries in entries.chunk_by(|a, b| a.group() == b.group()) {
        let Some(group) = entries[0].group() else { continue };
        if !shown(group) {
            counts.push(format!("{} {}", entries.len(), group.name().to_lowercase()));
            continue;
        }
        if !first {
            write!(out, "\n\n")?;
        }
        first = false;
        writeln!(
            out,
            "  {}  {}\n",
            style.bold(group.name()),
            style.dim(&entries.len().to_string())
        )?;
        for entry in entries {
            columns.row(out, entry, style)?;
        }
    }
    if !counts.is_empty() {
        if !first {
            write!(out, "\n\n")?;
        }
        writeln!(out, "  {}", style.dim(&counts.join(" · ")))?;
    }
    Ok(())
}

/// The widths that every row of one list shares.
struct Columns {
    item_ref: usize,
    title: usize,
    note: usize,
    /// The room after the ref, or `None` when nothing should be cut.
    room: Option<usize>,
    with_project: bool,
}

impl Columns {
    fn new(rows: &[&Entry], with_project: bool, line: Option<usize>) -> Self {
        let item_ref =
            rows.iter().map(|entry| width(&entry.item.item_ref.short())).max().unwrap_or(0);
        // A title with no note beside it can use the whole line, so it does not count here.
        let noted =
            rows.iter().filter_map(|entry| Some((Title::new(entry, with_project), note(entry)?)));
        let (mut title, mut note) = noted.fold((0, 0), |(title, note), (this_title, this_note)| {
            (title.max(this_title.width()), note.max(width(this_note)))
        });
        let room =
            line.map(|line| line.saturating_sub(INDENT + item_ref + GAP).max(MIN_TITLE_WIDTH));
        match room.map(|room| room.saturating_sub(GAP)) {
            None => title = title.min(MAX_TITLE_COLUMN),
            Some(room) if title + note > room => {
                note = note.min(NOTE_WIDTH);
                title = title.min(room.saturating_sub(note).max(MIN_TITLE_WIDTH));
                note = note.min(room.saturating_sub(title));
            }
            Some(_) => {}
        }
        Self { item_ref, title, note, room, with_project }
    }

    fn row(&self, out: &mut impl Write, entry: &Entry, style: Style) -> io::Result<()> {
        let item_ref = format!("{:>1$}", entry.item.item_ref.short(), self.item_ref);
        write!(out, "{:INDENT$}{}{:GAP$}", "", style.dim(&item_ref), "")?;
        let title = Title::new(entry, self.with_project);
        let Some(note) = note(entry) else {
            return writeln!(out, "{}", title.cut(self.room).styled(style));
        };
        let title = title.cut(self.room.map(|_| self.title));
        let note = if self.room.is_some() { fit(note, self.note) } else { note.to_owned() };
        let overdue = entry.verdict.as_ref().is_some_and(|verdict| verdict.overdue);
        let note = if overdue { style.red(&note) } else { style.dim(&note) };
        let padding = self.title.saturating_sub(title.width()) + GAP;
        writeln!(out, "{}{:padding$}{note}", title.styled(style), "")
    }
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

/// Names the project at the end of a sentence, such as "Nothing is open in relay."
pub fn scope(project: Option<&Project>) -> String {
    project.map(|project| format!(" in {project}")).unwrap_or_default()
}

fn note(entry: &Entry) -> Option<&str> {
    entry.verdict.as_ref()?.note.as_deref()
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
        let mark = match entry.item.link.as_deref() {
            Some(link) if is_row_id(link) => format!("  {link}"),
            Some(_) => " ↗".into(),
            None => String::new(),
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
fn is_row_id(link: &str) -> bool {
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
    let mut field =
        |label: &str, value: &str| writeln!(out, "  {}{value}", style.dim(&format!("{label:<9}")));
    if let Some(project) = &attention.project {
        field("Project", &project.to_string())?;
    }
    if let Some(link) = &item.link {
        field("Link", link)?;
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

fn local(time: Timestamp) -> String {
    time.to_zoned_datetime(TimeZone::system()).strftime("%Y-%m-%d %H:%M").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::{Attention, Item, ItemRef};
    use crate::triage::Verdict;

    fn entry(id: i64, title: &str, link: Option<&str>, group: Group, note: Option<&str>) -> Entry {
        let epoch = Timestamp::UNIX_EPOCH;
        let item = Item {
            item_ref: ItemRef::Task(id),
            title: title.into(),
            link: link.map(Into::into),
            created_at: epoch,
            done_at: None,
            progress: Progress::NotStarted,
            attention: Attention::new(epoch),
        };
        let reason = "the full reason".into();
        let overdue = note.is_some_and(|note| note.starts_with("overdue"));
        let verdict = Verdict { group, reason, note: note.map(Into::into), overdue };
        Entry { item, verdict: Some(verdict) }
    }

    fn sample() -> Vec<Entry> {
        use Group::*;
        let long = "Refresh the settings screen so that long names wrap and stay readable";
        vec![
            entry(1, "Return the books", Some("/tmp/a.md"), Today, Some("overdue by 3 days")),
            entry(12, "Fix the tap", Some("ENG-245"), Today, None),
            entry(3, long, Some("https://example.test/"), Soon, Some("due in 5 days")),
            entry(4, "Build a kite", None, Later, None),
            entry(5, "Sort photos", None, Snoozed, Some("for 3 days")),
        ]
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

     1   Return the books ↗                                             overdue by 3 days
    12   Fix the tap  ENG-245


  SOON  1

     3   Refresh the settings screen so that long names wrap and stay readable ↗   due in 5 days


  1 later · 1 snoozed
";
        assert_eq!(open_groups(&sample(), Style::new(false, None)), expected);
    }

    #[test]
    fn a_terminal_gets_titles_that_fit() {
        let expected = "  TODAY  2

     1   Return the books ↗                                    overdue by 3 days
    12   Fix the tap  ENG-245


  SOON  1

     3   Refresh the settings screen so that long names w… ↗   due in 5 days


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
        assert!(text.contains("     1   Return the books ↗     overdue…\n"), "{text}");
        assert!(text.contains("     3   Refresh the setti… ↗   due in…\n"), "{text}");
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
        assert!(text.contains("     1   garden-and-orchard: Return the books ↗   "), "{text}");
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
        let expected = "  Project  garden-and-orchard\n\n  TODAY  1\n\n    \
                        1   Return the books ↗   overdue by 3 days\n";
        assert_eq!(String::from_utf8(out).unwrap(), expected);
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
