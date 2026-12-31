//! `donna ui`: a full-screen view of the open items, with the keys of `donna triage`.

use std::io::Write;

use anyhow::Result;
use crossterm::event::{self, Event, KeyEventKind};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style as Look};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListState, Paragraph, Wrap};

use crate::app::{App, Choice, Entry, ProjectCount, Projects};
use crate::clipboard;
use crate::item::{ItemRef, Project};
use crate::paths::Paths;
use crate::print;
use crate::style::{Style, width};
use crate::terminal::Key;
use crate::triage::Group;
use crate::walk;

/// A narrower screen has the details below the list, and not beside it.
const SIDE_BY_SIDE: u16 = 100;
/// More lines than this would push the list away.
const MAX_MESSAGE_LINES: usize = 6;
/// How far Page Up and Page Down go.
const PAGE: usize = 10;

/// The text before a key, the key, and the text after it. These need an item.
const ITEM_KEYS: [Hint; 7] = [
    ("", "t", "oday"),
    ("", "s", "oon"),
    ("", "l", "ater"),
    ("snoo", "z", "e"),
    ("", "w", "ait"),
    ("", "p", "roject"),
    ("", "d", "one"),
];
const COPY_KEY: Hint = ("", "c", "opy the link");
const PICKER_KEYS: [Hint; 3] = [("", "enter", " open"), ("", "esc", " back"), ("", "q", "uit")];

type Hint = (&'static str, &'static str, &'static str);

pub fn run(app: &mut App, paths: &Paths, project: Option<&Project>, style: Style) -> Result<()> {
    // A project that does not exist is an error before the screen changes.
    let mut ui = Ui::new(app, paths, project.cloned(), style, clipboard::copy)?;
    ratatui::run(|terminal| {
        while !ui.quit {
            terminal.draw(|frame| ui.draw(frame))?;
            // Any other event, such as a new size, only draws again.
            if let Event::Key(key) = event::read()?
                && key.kind != KeyEventKind::Release
            {
                ui.press(key.into());
            }
        }
        Ok(())
    })
}

/// A question that needs a line of text.
#[derive(Clone, Copy, PartialEq)]
enum Question {
    Snooze,
    Wait,
    Project,
}

impl Question {
    fn help(self) -> &'static str {
        match self {
            Self::Snooze => "Such as: tomorrow, friday, 3d or 2030-01-31. Empty for 3 days.",
            Self::Wait => "The person, event or task, such as: Sam, the delivery, or 12.",
            Self::Project => "One word. Empty for none.",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Snooze => "Snooze until: ",
            Self::Wait => "Waiting on: ",
            Self::Project => "Project: ",
        }
    }
}

struct Prompt {
    question: Question,
    /// The item that was selected when the question was asked.
    item_ref: ItemRef,
    text: String,
}

/// The list of projects, which takes the place of the items while it is open.
struct Picker {
    projects: Vec<ProjectCount>,
    /// Open items with no project.
    no_project: usize,
    /// 0 is every project, and 1 is the first one in `projects`.
    selected: usize,
    offset: usize,
}

impl Picker {
    fn project(&self) -> Option<&Project> {
        let index = self.selected.checked_sub(1)?;
        self.projects.get(index).map(|count| &count.project)
    }
}

struct Ui<'a> {
    app: &'a mut App,
    paths: &'a Paths,
    project: Option<Project>,
    /// The project was chosen in the picker, so Escape goes back there.
    was_picked: bool,
    picker: Option<Picker>,
    style: Style,
    copy: fn(&str) -> Result<()>,
    /// Whether the list has the items that `donna list` only counts.
    all: bool,
    /// The items in the list.
    entries: Vec<Entry>,
    /// Counts the open items that are not in the list.
    hidden: String,
    /// An index in `entries`. It means nothing when that is empty.
    selected: usize,
    /// The first line of the list that is on the screen.
    offset: usize,
    prompt: Option<Prompt>,
    /// What the last key did, with escape codes.
    message: String,
    /// The columns of the screen, from the last time it was drawn.
    columns: usize,
    quit: bool,
}

impl<'a> Ui<'a> {
    fn new(
        app: &'a mut App,
        paths: &'a Paths,
        project: Option<Project>,
        style: Style,
        copy: fn(&str) -> Result<()>,
    ) -> Result<Self> {
        let mut ui = Self {
            app,
            paths,
            project,
            was_picked: false,
            picker: None,
            style,
            copy,
            all: false,
            entries: Vec::new(),
            hidden: String::new(),
            selected: 0,
            offset: 0,
            prompt: None,
            message: String::new(),
            columns: 80,
            quit: false,
        };
        ui.load()?;
        Ok(ui)
    }

    /// Reads the list again. The selection stays at the same place in it.
    fn load(&mut self) -> Result<()> {
        self.entries.clear();
        self.hidden.clear();
        (self.entries, self.hidden) = self.read(self.project.as_ref())?;
        self.selected = self.selected.min(self.entries.len().saturating_sub(1));
        Ok(())
    }

    /// The items of `donna list`, or of `donna list -p`, and a count of the hidden ones.
    fn read(&self, project: Option<&Project>) -> Result<(Vec<Entry>, String)> {
        let mut entries = match project {
            Some(project) => self.app.project_list(project)?,
            None => self.app.list(None)?,
        };
        let is_hidden = |entry: &Entry| match entry.group() {
            _ if self.all => false,
            Some(Group::Snoozed) => true,
            // The later items have a place in the order of their project.
            Some(Group::Later) => project.is_none(),
            _ => false,
        };
        let hidden = print::counts(&entries, is_hidden);
        entries.retain(|entry| !is_hidden(entry));
        Ok((entries, hidden))
    }

    /// Shows the projects, with the current one selected.
    fn open_picker(&mut self) -> Result<()> {
        let list = self.app.projects(false)?;
        let current = list.projects.iter().position(|p| Some(&p.project) == self.project.as_ref());
        self.picker = Some(Picker {
            selected: current.map_or(0, |index| index + 1),
            projects: list.projects,
            no_project: list.no_project,
            offset: 0,
        });
        Ok(())
    }

    fn pick(&mut self, key: Key) -> Result<()> {
        let Some(picker) = &mut self.picker else { return Ok(()) };
        if let Some(selected) = moved(key, picker.selected, picker.projects.len()) {
            picker.selected = selected;
            return Ok(());
        }
        match key {
            Key::Enter => {
                let project = picker.project().cloned();
                self.picker = None;
                self.was_picked = project.is_some();
                if project != self.project {
                    (self.project, self.selected, self.offset) = (project, 0, 0);
                }
                self.load()?;
            }
            Key::Escape | Key::Char('o') => self.picker = None,
            Key::Interrupt | Key::Char('q') => self.quit = true,
            _ => {}
        }
        Ok(())
    }

    fn current(&self) -> Option<&Entry> {
        self.entries.get(self.selected)
    }

    /// Reads the list again, and keeps the same item selected when it is still there.
    fn reload(&mut self) -> Result<()> {
        let old = self.current().map(|entry| entry.item.item_ref.clone());
        self.load()?;
        let place =
            self.entries.iter().position(|entry| Some(&entry.item.item_ref) == old.as_ref());
        self.selected = place.unwrap_or(self.selected);
        Ok(())
    }

    /// Reads the list again after an answer, and selects the item that came next, or else the one
    /// before. An item that the answer moved to another group does not count, because the
    /// selection would jump there with it.
    fn advance(&mut self) -> Result<()> {
        let key = |entry: &Entry| (entry.item.item_ref.clone(), entry.group());
        let (before, after) = self.entries.split_at(self.selected.min(self.entries.len()));
        let near: Vec<_> = after.iter().skip(1).chain(before.iter().rev()).map(key).collect();
        self.load()?;
        let place = near.iter().find_map(|old| self.entries.iter().position(|e| key(e) == *old));
        self.selected = place.unwrap_or(self.selected);
        Ok(())
    }

    fn press(&mut self, key: Key) {
        self.message.clear();
        // An error never ends the view: the item can be gone, or a day can be wrong.
        if let Err(e) = self.handle(key) {
            self.message = self.style.red(&format!("{e:#}"));
        }
    }

    fn handle(&mut self, key: Key) -> Result<()> {
        if let Some(prompt) = &mut self.prompt {
            match key {
                Key::Char(c) => prompt.text.push(c),
                Key::Backspace => _ = prompt.text.pop(),
                Key::Escape | Key::Interrupt => self.prompt = None,
                Key::Enter => return self.answer(),
                _ => {}
            }
            return Ok(());
        }
        if self.picker.is_some() {
            return self.pick(key);
        }
        if let Some(selected) = moved(key, self.selected, self.entries.len().saturating_sub(1)) {
            self.selected = selected;
            return Ok(());
        }
        match key {
            Key::Char('o') => self.open_picker()?,
            Key::Escape if self.was_picked => self.open_picker()?,
            Key::Char('a') => {
                self.all = !self.all;
                self.reload()?;
            }
            Key::Char('r') => {
                let warnings = self.app.scan(self.paths)?;
                self.reload()?;
                self.message = "Read everything again".into();
                for warning in warnings {
                    self.message += &format!("\nWarning: {warning}");
                }
            }
            Key::Char('q') | Key::Escape | Key::Interrupt => self.quit = true,
            Key::Char(c) => {
                if let Some(entry) = self.current() {
                    let (item_ref, has_link) =
                        (entry.item.item_ref.clone(), entry.item.link.is_some());
                    return self.act(c, item_ref, has_link);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Does what a key says about the selected item.
    fn act(&mut self, key: char, item_ref: ItemRef, has_link: bool) -> Result<()> {
        let choice = match key {
            't' => Choice::Today,
            's' => Choice::Soon,
            'l' => Choice::Later,
            'z' => return self.ask(Question::Snooze, item_ref),
            'w' => return self.ask(Question::Wait, item_ref),
            'p' => return self.ask(Question::Project, item_ref),
            'c' if has_link => {
                let link = self.app.link(&item_ref)?;
                self.message = match (self.copy)(&link) {
                    Ok(()) => format!("Copied {link}"),
                    // The link can still be selected by hand.
                    Err(e) => format!("{}\n{link}", self.style.red(&format!("{e:#}"))),
                };
                return Ok(());
            }
            'd' => {
                let finished = self.app.done(std::slice::from_ref(&item_ref))?;
                let mut out = Vec::new();
                print::finished(&mut out, &finished, 0, self.message_style())?;
                self.message = String::from_utf8(out)?;
                return self.advance();
            }
            _ => return Ok(()),
        };
        let entry = self.app.choose(&item_ref, choice)?;
        self.say("Set", &entry)?;
        self.advance()
    }

    fn ask(&mut self, question: Question, item_ref: ItemRef) -> Result<()> {
        self.prompt = Some(Prompt { question, item_ref, text: String::new() });
        Ok(())
    }

    /// Saves the line that was typed. After an error the question stays, so it can be corrected.
    fn answer(&mut self) -> Result<()> {
        let Some(Prompt { question, item_ref, text }) = &self.prompt else { return Ok(()) };
        let question = *question;
        let (result, entry) = match question {
            Question::Snooze => ("Snoozed", walk::snooze(self.app, item_ref, text)?),
            Question::Wait => ("Waiting", self.app.wait(item_ref, text)?),
            Question::Project => ("Edited", walk::file(self.app, item_ref, text)?),
        };
        self.prompt = None;
        self.say(result, &entry)?;
        if question == Question::Project {
            // This does not say when to do the item, so it stays selected.
            return self.reload();
        }
        if question == Question::Wait
            && let Some(warning) = self.app.wait_warning(&entry.item)?
        {
            self.message += &format!("Warning: {warning}");
        }
        self.advance()
    }

    fn say(&mut self, result: &str, entry: &Entry) -> Result<()> {
        let mut out = Vec::new();
        print::result(&mut out, result, entry, self.message_style())?;
        self.message = String::from_utf8(out)?;
        Ok(())
    }

    fn message_style(&self) -> Style {
        self.style.with_width(self.columns).indented(4)
    }

    fn draw(&mut self, frame: &mut Frame) {
        let area = frame.area();
        self.columns = area.width.into();
        let (footer, cursor) = self.footer();
        let height = u16::try_from(footer.len()).unwrap_or(u16::MAX);
        let [body, bottom] =
            Layout::vertical([Constraint::Min(3), Constraint::Length(height)]).areas(area);
        frame.render_widget(Paragraph::new(footer), bottom);
        if let Some(column) = cursor {
            frame.set_cursor_position((bottom.x + column, bottom.bottom().saturating_sub(1)));
        }

        let beside = area.width >= SIDE_BY_SIDE;
        let parts = [Constraint::Percentage(60), Constraint::Percentage(40)];
        let (layout, border) = if beside {
            (Layout::horizontal(parts), Borders::LEFT)
        } else {
            (Layout::vertical(parts), Borders::TOP)
        };
        let [list, details] = layout.areas(body);
        if self.picker.is_some() {
            self.draw_picker(frame, list);
        } else {
            let (lines, rows) = self.list_text(
                &self.entries,
                &self.hidden,
                self.project.as_ref(),
                list.width.into(),
            );
            let selected = rows.get(self.selected).copied();
            draw_list(frame, list, lines, selected, &mut self.offset);
        }
        let block =
            Block::new().borders(border).border_style(Look::new().add_modifier(Modifier::DIM));
        let inner = block.inner(details);
        frame.render_widget(block, details);
        if let Some(picker) = &self.picker {
            // The list that Enter opens.
            let project = picker.project();
            let text = match self.read(project) {
                Ok((entries, hidden)) => {
                    self.list_text(&entries, &hidden, project, inner.width.into()).0
                }
                Err(e) => styled(&self.style.red(&format!("  {e:#}"))),
            };
            frame.render_widget(Paragraph::new(text), inner);
        } else {
            let text = self.details(inner.width.into());
            frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: false }), inner);
        }
    }

    /// The text of a list, and the line of each entry.
    fn list_text(
        &self,
        entries: &[Entry],
        hidden: &str,
        project: Option<&Project>,
        columns: usize,
    ) -> (Vec<Line<'static>>, Vec<usize>) {
        let mut out = Vec::new();
        let rows = print::selectable(&mut out, entries, project, self.style.with_width(columns))
            .expect("writing to memory does not fail");
        let mut lines = styled(&String::from_utf8_lossy(&out));
        if lines.is_empty() {
            let what = if hidden.is_empty() { "Nothing" } else { "Nothing else" };
            lines.push(Line::raw(format!("  {what} is open{}.", print::scope(project))));
        }
        if !hidden.is_empty() {
            lines.push(Line::raw(""));
            lines.extend(styled(&format!("  {}", self.style.dim(hidden))));
        }
        (lines, rows)
    }

    /// The rows of `donna projects`, below one for every project.
    fn draw_picker(&mut self, frame: &mut Frame, area: Rect) {
        let Some(picker) = &mut self.picker else { return };
        let mut out = Vec::new();
        let list = Projects { projects: picker.projects.clone(), no_project: picker.no_project };
        print::projects(&mut out, &list, self.style.with_width(area.width.into()))
            .expect("writing to memory does not fail");
        let mut lines = styled(&format!("  {}\n\n", self.style.bold("PROJECTS")));
        let first = lines.len();
        lines.extend(styled(&format!("  {}", self.style.bold("Everything"))));
        lines.extend(styled(&String::from_utf8_lossy(&out)));
        draw_list(frame, area, lines, Some(first + picker.selected), &mut picker.offset);
    }

    /// The same text as `donna show`.
    fn details(&self, columns: usize) -> Vec<Line<'static>> {
        let Some(entry) = self.current() else { return Vec::new() };
        let style = self.style.with_width(columns);
        let mut out = Vec::new();
        print::details(&mut out, entry, style).expect("writing to memory does not fail");
        match self.app.plans(&entry.item) {
            Ok(Some(plans)) => print::plans(&mut out, &entry.item, &plans, style),
            Ok(None) => Ok(()),
            Err(e) => writeln!(out, "\n  {}", style.red(&format!("{e:#}"))),
        }
        .expect("writing to memory does not fail");
        styled(&String::from_utf8_lossy(&out))
    }

    /// The last message, and then the question or the keys. Also returns the column of the cursor
    /// on the last line, when there is a question.
    fn footer(&self) -> (Vec<Line<'static>>, Option<u16>) {
        let mut lines = vec![Line::raw("")];
        let message: Vec<_> = self.message.lines().collect();
        for line in message.iter().take(MAX_MESSAGE_LINES) {
            lines.extend(styled(&format!("  {line}")));
        }
        if message.len() > MAX_MESSAGE_LINES {
            lines.push(Line::raw(format!("  … {} more", message.len() - MAX_MESSAGE_LINES)));
        }
        if !message.is_empty() {
            lines.push(Line::raw(""));
        }
        let Some(Prompt { question, item_ref, text }) = &self.prompt else {
            lines.extend(self.keys().iter().flat_map(|line| styled(line)));
            return (lines, None);
        };
        let help = format!("{}: {} Escape goes back.", item_ref.short(), question.help());
        lines.extend(styled(&format!("  {}", self.style.dim(&help))));
        let label = format!("  {}", question.label());
        // The end of a long answer stays on the screen, with room for the cursor.
        let room = self.columns.saturating_sub(width(&label) + 1);
        let mut shown = text.as_str();
        while width(shown) > room {
            let mut chars = shown.chars();
            chars.next();
            shown = chars.as_str();
        }
        let column = width(&label) + width(shown);
        lines.push(Line::raw(label + shown));
        (lines, Some(u16::try_from(column).unwrap_or(u16::MAX)))
    }

    /// The keys that do something now, on as many lines as they need.
    fn keys(&self) -> Vec<String> {
        let mut hints = Vec::new();
        if let Some(entry) = self.current() {
            hints.extend(ITEM_KEYS);
            hints.extend(entry.item.link.as_ref().map(|_| COPY_KEY));
        }
        let all = if self.all { ("", "a", "ll off") } else { ("", "a", "ll") };
        hints.extend([("pr", "o", "jects"), all, ("", "r", "eload"), ("", "q", "uit")]);
        if self.picker.is_some() {
            hints = PICKER_KEYS.to_vec();
        }

        let mut lines = vec![String::from(" ")];
        let mut used = 1;
        for (before, key, after) in hints {
            // The brackets, and the space before.
            let needs = 3 + width(before) + width(key) + width(after);
            if used + needs > self.columns && used > 1 {
                lines.push(String::from(" "));
                used = 1;
            }
            used += needs;
            let line = lines.last_mut().expect("there is always a line");
            *line += &format!(" {before}[{}]{after}", self.style.bold(key));
        }
        lines
    }
}

/// The new selection after a key that moves it, in a list where `last` is the last index.
fn moved(key: Key, selected: usize, last: usize) -> Option<usize> {
    Some(match key {
        Key::Down | Key::Char('j' | ' ') => (selected + 1).min(last),
        Key::Up | Key::Char('k') => selected.saturating_sub(1),
        Key::PageDown => (selected + PAGE).min(last),
        Key::PageUp => selected.saturating_sub(PAGE),
        Key::Home => 0,
        Key::End => last,
        _ => return None,
    })
}

/// Draws lines with one of them selected, and scrolls to it.
fn draw_list(
    frame: &mut Frame,
    area: Rect,
    lines: Vec<Line>,
    selected: Option<usize>,
    offset: &mut usize,
) {
    // The padding keeps the heading of a group on the screen with its first row, and the counts
    // with the last one.
    let list = List::new(lines)
        .scroll_padding(print::HEADING_LINES)
        .highlight_style(Look::new().add_modifier(Modifier::REVERSED));
    let mut state = ListState::default().with_offset(*offset).with_selected(selected);
    frame.render_stateful_widget(list, area, &mut state);
    *offset = state.offset();
}

/// Turns printed text into lines for the screen. It reads the escape codes that `Style` writes,
/// and a code always ends before the next one starts.
fn styled(text: &str) -> Vec<Line<'static>> {
    let line = |line: &str| {
        let mut parts = line.split("\x1b[");
        let mut spans = vec![Span::raw(parts.next().unwrap_or_default().to_owned())];
        for part in parts {
            let (code, text) = part.split_once('m').unwrap_or_default();
            let look = match code {
                "1" => Look::new().add_modifier(Modifier::BOLD),
                "2" => Look::new().add_modifier(Modifier::DIM),
                "31" => Look::new().fg(Color::Red),
                _ => Look::new(),
            };
            spans.push(Span::styled(text.to_owned(), look));
        }
        Line::from(spans)
    };
    text.lines().map(line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Filing;
    use crate::fixtures;
    use anyhow::bail;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    struct Home {
        paths: Paths,
        app: App,
        _dir: tempfile::TempDir,
    }

    impl Home {
        fn empty() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let paths = Paths::in_home(dir.path().into()).unwrap();
            Self { app: App::open(&paths).unwrap(), paths, _dir: dir }
        }

        fn with(titles: &[&str]) -> Self {
            let mut home = Self::empty();
            for title in titles {
                home.app.add(title, None, None, None, None).unwrap();
            }
            home
        }

        fn sandbox() -> Self {
            let dir = tempfile::tempdir().unwrap();
            fixtures::write(dir.path(), 1, 0, &jiff::ZonedDateTime::now()).unwrap();
            let paths = Paths::in_home(dir.path().into()).unwrap();
            let mut app = App::open(&paths).unwrap();
            app.scan(&paths).unwrap();
            Self { app, paths, _dir: dir }
        }

        fn ui(&mut self) -> Ui<'_> {
            Ui::new(&mut self.app, &self.paths, None, Style::new(false, None), |_| Ok(())).unwrap()
        }

        fn reason(&self, id: i64) -> String {
            let verdict = self.app.show(&ItemRef::Task(id)).unwrap().verdict;
            verdict.map_or("done".into(), |verdict| verdict.reason)
        }
    }

    fn press(ui: &mut Ui, keys: &str) {
        for c in keys.chars() {
            ui.press(if c == '\n' { Key::Enter } else { Key::Char(c) });
        }
    }

    fn screen(ui: &mut Ui, columns: u16, rows: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(columns, rows)).unwrap();
        terminal.draw(|frame| ui.draw(frame)).unwrap();
        terminal.backend().to_string()
    }

    fn title(ui: &Ui) -> String {
        ui.current().unwrap().item.title.clone()
    }

    #[test]
    fn the_list_has_the_rows_of_donna_list() {
        let mut home = Home::sandbox();
        let mut ui = home.ui();
        let entries = ui.app.list(None).unwrap();
        for all in [false, true] {
            let shown = |group| all || !matches!(group, Group::Later | Group::Snoozed);
            let style = Style::new(false, Some(100));
            let mut out = Vec::new();
            print::groups(&mut out, &entries, shown, None, style).unwrap();
            let expected = String::from_utf8(out).unwrap();
            // Wide enough for the list to have 100 columns, and high enough for every line.
            let actual = screen(&mut ui, 167, 90);
            for line in expected.lines().filter(|line| !line.is_empty()) {
                assert!(actual.contains(line), "{line}\n{actual}");
            }
            press(&mut ui, "a");
        }
    }

    #[test]
    fn each_key_saves_its_answer_and_goes_to_the_next_item() {
        let mut home = Home::with(&["a", "b", "c", "d", "e", "f", "g"]);
        let mut ui = home.ui();
        press(&mut ui, "tslz3d\nwSam\nd");
        assert_eq!(title(&ui), "g");
        let reasons: Vec<_> = (1..=7).map(|id| home.reason(id)).collect();
        let expected = [
            "planned for today",
            "marked soon",
            "marked later",
            "snoozed for 3 days",
            "waiting on Sam",
            "done",
            "not triaged yet",
        ];
        assert_eq!(reasons, expected);
    }

    #[test]
    fn the_selection_does_not_follow_an_item_to_another_group() {
        let mut home = Home::with(&["a", "b", "c"]);
        // Finishing 1 moves 2 to TODAY.
        home.app.wait(&ItemRef::Task(2), "1").unwrap();
        home.app.choose(&ItemRef::Task(3), Choice::Soon).unwrap();
        let mut ui = home.ui();
        ui.press(Key::End);
        assert_eq!(title(&ui), "a");
        press(&mut ui, "d");
        assert!(ui.message.contains("Ready 2"), "{}", ui.message);
        assert_eq!(title(&ui), "c");
        press(&mut ui, "dd");
        assert!(ui.entries.is_empty());
        // Nothing is selected, so these do nothing.
        press(&mut ui, "tzc j");
        assert!(ui.prompt.is_none() && screen(&mut ui, 80, 24).contains("Nothing is open."));
    }

    #[test]
    fn a_bad_answer_can_be_corrected_and_escape_goes_back() {
        let mut home = Home::with(&["a"]);
        let mut ui = home.ui();
        press(&mut ui, "ztoday\n");
        let text = screen(&mut ui, 80, 24);
        assert!(text.contains("after today") && text.contains("Snooze until: today"), "{text}");
        for _ in 0.."today".len() {
            ui.press(Key::Backspace);
        }
        press(&mut ui, "2d\n");
        assert!(ui.prompt.is_none());
        press(&mut ui, "awq");
        ui.press(Key::Escape);
        assert!(ui.prompt.is_none() && !ui.quit);
        ui.press(Key::Escape);
        assert!(ui.quit);
        assert_eq!(home.reason(1), "snoozed for 2 days");
    }

    #[test]
    fn a_new_project_keeps_the_item_selected() {
        let mut home = Home::with(&["a", "b"]);
        let mut ui = home.ui();
        press(&mut ui, "pGarden\n");
        assert_eq!(title(&ui), "a");
        assert!(screen(&mut ui, 80, 24).contains("Project  garden"));
        press(&mut ui, "p\n");
        assert_eq!(ui.current().unwrap().item.attention.project, None);
    }

    #[test]
    fn a_project_is_the_list_of_donna_list_p() {
        let mut home = Home::sandbox();
        let project: Project = "home".parse().unwrap();
        let mut ui = home.ui();
        press(&mut ui, "o");
        let text = screen(&mut ui, 167, 60);
        assert!(text.contains("Everything") && text.contains("open with no project"), "{text}");
        while ui.picker.as_ref().unwrap().project() != Some(&project) {
            ui.press(Key::Down);
        }
        // The other side already has the list.
        assert!(screen(&mut ui, 167, 60).contains("P1  Fix the dripping tap"));
        press(&mut ui, "\n");
        for all in [false, true] {
            let entries = ui.app.project_list(&project).unwrap();
            let mut out = Vec::new();
            let style = Style::new(false, Some(100));
            print::project(&mut out, &entries, &project, all, style).unwrap();
            let actual = screen(&mut ui, 167, 60);
            // The first line names the project in another way.
            for line in String::from_utf8(out).unwrap().lines().skip(1).filter(|l| !l.is_empty()) {
                assert!(actual.contains(line), "{line}\n{actual}");
            }
            press(&mut ui, "a");
        }
    }

    #[test]
    fn escape_goes_from_a_project_to_the_projects_and_then_back_to_it() {
        let mut home = Home::with(&["a", "b", "c"]);
        for (id, project) in [(2, "garden"), (3, "home")] {
            home.app.file(&ItemRef::Task(id), Filing::In(project.parse().unwrap())).unwrap();
        }
        let mut ui = home.ui();
        press(&mut ui, "ojj\n");
        assert_eq!((ui.entries.len(), title(&ui)), (1, "c".into()));
        // An answer keeps the project, also when nothing is left in it.
        press(&mut ui, "d");
        assert!(screen(&mut ui, 80, 24).contains("Nothing is open in home."));
        ui.press(Key::Escape);
        assert!(ui.picker.is_some() && !ui.quit);
        ui.press(Key::Escape);
        assert!(ui.picker.is_none() && ui.project.is_some());
        press(&mut ui, "o");
        ui.press(Key::Home);
        press(&mut ui, "\n");
        assert_eq!((ui.entries.len(), ui.project.is_none()), (2, true));
        ui.press(Key::Escape);
        assert!(ui.quit);
    }

    #[test]
    fn copying_says_what_was_copied() {
        let mut home = Home::with(&["a"]);
        home.app.add("b", Some("https://example.test/b"), None, None, None).unwrap();
        let mut ui = home.ui();
        // The first item has nothing to copy.
        press(&mut ui, "c");
        assert!(ui.message.is_empty() && !screen(&mut ui, 80, 24).contains("[c]opy"));
        press(&mut ui, "jc");
        assert_eq!(ui.message, "Copied https://example.test/b");
        assert!(screen(&mut ui, 80, 24).contains("[c]opy"));
        ui.copy = |_| bail!("no clipboard");
        press(&mut ui, "c");
        assert_eq!(ui.message, "no clipboard\nhttps://example.test/b");
        assert_eq!(title(&ui), "b");
    }

    #[test]
    fn an_item_that_is_gone_is_an_error_and_not_the_end() {
        let mut home = Home::with(&["a", "b"]);
        let mut other = App::open(&home.paths).unwrap();
        let mut ui = home.ui();
        other.delete(&[ItemRef::Task(1)]).unwrap();
        press(&mut ui, "t");
        assert!(!ui.message.is_empty() && !ui.quit);
        press(&mut ui, "r");
        assert_eq!((ui.entries.len(), title(&ui)), (1, "b".into()));
    }

    #[test]
    fn it_fits_in_any_terminal() {
        let mut home = Home::sandbox();
        let mut ui = home.ui();
        for (columns, rows) in [(1, 1), (20, 5), (40, 12), (80, 24), (200, 60)] {
            for keys in
                ["o", "j", "\n", "z", "\u{51e7}\u{51e7}\u{51e7}\u{51e7}\u{51e7}\u{51e7}", "\n"]
            {
                press(&mut ui, keys);
                screen(&mut ui, columns, rows);
            }
            ui.press(Key::Escape);
            ui.quit = false;
        }
    }

    #[test]
    fn the_selection_and_its_heading_stay_on_the_screen() {
        let mut home = Home::sandbox();
        let mut ui = home.ui();
        screen(&mut ui, 120, 16);
        ui.press(Key::End);
        assert!(screen(&mut ui, 120, 16).contains(&title(&ui)));
        ui.press(Key::Home);
        assert!(screen(&mut ui, 120, 16).contains("TODAY"));
    }
}
