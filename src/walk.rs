//! `donna triage`: shows one item at a time and saves each answer at once.

use std::io::Write;
use std::path::Path;

use anyhow::Result;

use crate::app::{App, Choice, Entry, Filing};
use crate::dates::{DEFAULT_SNOOZE, When};
use crate::item::{ItemRef, Project};
use crate::print;
use crate::style::Style;
use crate::terminal::Key;
use crate::triage::Group;

/// The text before a key, the key, and the text after it.
const KEYS: [(&str, &str, &str); 9] = [
    ("", "t", "oday"),
    ("", "s", "oon"),
    ("", "l", "ater"),
    ("snoo", "z", "e"),
    ("", "w", "ait"),
    ("", "p", "roject"),
    ("", "d", "one"),
    ("", "space", " skip"),
    ("", "q", "uit"),
];

/// The user's side: a terminal, or a script in the tests.
pub trait Input {
    fn key(&mut self) -> Result<Key>;
    /// Asks for a line of text. Returns `None` when the user cancels.
    fn line(&mut self, out: &mut dyn Write, prompt: &str) -> Result<Option<String>>;
    /// Puts text on the clipboard.
    fn copy(&mut self, text: &str) -> Result<()>;
}

pub fn walk(
    app: &mut App,
    input: &mut impl Input,
    out: &mut impl Write,
    project: Option<&Project>,
    style: Style,
) -> Result<()> {
    let queue = app.untriaged(project)?;
    if queue.is_empty() {
        writeln!(out, "  Nothing to triage{}.", print::scope(project))?;
        return Ok(());
    }
    if !ask_each(app, input, out, &queue, needs_triage, style)? {
        return stopped(out);
    }
    writeln!(out, "  That was the last one.")?;
    Ok(())
}

/// Asks about each item of `queue` that is still `wanted`. Returns false when the user quits.
pub fn ask_each(
    app: &mut App,
    input: &mut impl Input,
    out: &mut impl Write,
    queue: &[Entry],
    wanted: fn(&Entry) -> bool,
    style: Style,
) -> Result<bool> {
    for (i, queued) in queue.iter().enumerate() {
        // Another process can change the item while an earlier one is on screen.
        let entry = app.show(&queued.item.item_ref)?;
        if !wanted(&entry) {
            continue;
        }
        writeln!(out, "  {}\n", style.dim(&format!("Task {} of {}", i + 1, queue.len())))?;
        show(out, entry.clone(), style)?;
        if !ask(app, &entry, input, out, style)? {
            return Ok(false);
        }
        write!(out, "\n\n")?;
    }
    Ok(true)
}

pub fn stopped(out: &mut impl Write) -> Result<()> {
    writeln!(out, "\n  Stopped. Every answer so far is saved.")?;
    Ok(())
}

pub fn needs_triage(entry: &Entry) -> bool {
    matches!(entry.group(), Some(Group::New | Group::Stale))
}

fn show(out: &mut impl Write, mut entry: Entry, style: Style) -> Result<()> {
    entry.item.link = entry.item.link.map(from_home);
    print::details(out, &entry, style)?;
    Ok(())
}

/// Prints a path in the home folder with `~`.
pub(crate) fn from_home(link: String) -> String {
    let home = dirs::home_dir();
    match home.as_ref().and_then(|home| Path::new(&link).strip_prefix(home).ok()) {
        Some(rest) => format!("~/{}", rest.display()),
        None => link,
    }
}

fn keys(style: Style) -> String {
    KEYS.map(|(before, key, after)| format!("{before}[{}]{after}", style.bold(key))).join(" ")
}

/// Asks until an answer is saved or the item is skipped. Returns false when the user quits.
fn ask(
    app: &mut App,
    entry: &Entry,
    input: &mut impl Input,
    out: &mut impl Write,
    style: Style,
) -> Result<bool> {
    let item_ref = &entry.item.item_ref;
    loop {
        writeln!(out, "\n  {}", keys(style))?;
        // On a line of its own, because it is not an answer, and the first line is full.
        if entry.item.link.is_some() {
            writeln!(out, "  [{}]opy the link", style.bold("c"))?;
        }
        writeln!(out)?;
        out.flush()?;
        let (result, saved) = match input.key()? {
            Key::Char('t') => ("Set", app.choose(item_ref, Choice::Today)),
            Key::Char('s') => ("Set", app.choose(item_ref, Choice::Soon)),
            Key::Char('l') => ("Set", app.choose(item_ref, Choice::Later)),
            Key::Char('z') => {
                let prompt =
                    format!("  Until (tomorrow, friday, 3d, YYYY-MM-DD) [{DEFAULT_SNOOZE}]: ");
                let Some(text) = input.line(out, &prompt)? else { continue };
                let text = if text.trim().is_empty() { DEFAULT_SNOOZE } else { &text };
                let when = text.parse::<When>().map_err(anyhow::Error::msg);
                ("Snoozed", when.and_then(|when| app.snooze(item_ref, when)))
            }
            Key::Char('w') => {
                writeln!(out, "  Type the person, event or task you are waiting for,")?;
                writeln!(out, "  such as: Sam, the delivery, or 12. Escape goes back.\n")?;
                let Some(who) = input.line(out, "  Waiting on: ")? else { continue };
                ("Waiting", app.wait(item_ref, &who))
            }
            // This does not answer when to do the item, so it asks again.
            Key::Char('p') => {
                let Some(text) = input.line(out, "  Project (empty for none): ")? else { continue };
                writeln!(out)?;
                match file(app, item_ref, &text) {
                    Ok(entry) => show(out, entry, style)?,
                    Err(e) => writeln!(out, "  {e:#}")?,
                }
                continue;
            }
            // This does not answer it either.
            Key::Char('c') => {
                let Some(link) = &entry.item.link else { continue };
                match input.copy(link) {
                    Ok(()) => writeln!(out, "  Copied {link}")?,
                    // The link can still be selected by hand.
                    Err(e) => writeln!(out, "  {e:#}\n  {link}")?,
                }
                continue;
            }
            Key::Char('d') => match app.done(std::slice::from_ref(item_ref)) {
                Ok(finished) => {
                    print::finished(out, &finished, 2, style.indented(2))?;
                    return Ok(true);
                }
                Err(e) => ("Done", Err(e)),
            },
            Key::Char(' ') => {
                writeln!(out, "  Skipped")?;
                return Ok(true);
            }
            Key::Char('q') | Key::Escape | Key::Interrupt => return Ok(false),
            _ => continue,
        };
        match saved {
            Ok(entry) => {
                write!(out, "  ")?;
                print::result(out, result, &entry, style.indented(2))?;
                if result == "Waiting"
                    && let Some(warning) = app.wait_warning(&entry.item)?
                {
                    writeln!(out, "  Warning: {warning}")?;
                }
                return Ok(true);
            }
            // A bad date, or another process finished the item. The user can still skip it.
            Err(e) => writeln!(out, "  {e:#}")?,
        }
    }
}

fn file(app: &mut App, item_ref: &ItemRef, name: &str) -> Result<Entry> {
    let filing = match name.trim() {
        "" => Filing::Out,
        name => Filing::In(name.parse().map_err(anyhow::Error::msg)?),
    };
    app.file(item_ref, filing)
}

#[cfg(test)]
pub mod script {
    //! Answers for the tests of everything that asks questions.

    use super::*;
    use crate::paths::Paths;
    use anyhow::Context;
    use std::collections::VecDeque;

    pub struct Script {
        keys: VecDeque<char>,
        lines: VecDeque<Option<&'static str>>,
        /// What was copied, or `None` when copying fails.
        pub clipboard: Option<Vec<String>>,
    }

    impl Script {
        pub fn new(keys: &str, lines: &[Option<&'static str>]) -> Self {
            Self {
                keys: keys.chars().collect(),
                lines: lines.iter().copied().collect(),
                clipboard: Some(Vec::new()),
            }
        }

        pub fn check_finished(&self) {
            assert!(self.keys.is_empty() && self.lines.is_empty(), "the script did not finish");
        }
    }

    impl Input for Script {
        fn key(&mut self) -> Result<Key> {
            Ok(Key::Char(self.keys.pop_front().expect("the script ran out of keys")))
        }

        fn line(&mut self, _: &mut dyn Write, _: &str) -> Result<Option<String>> {
            Ok(self.lines.pop_front().expect("the script ran out of lines").map(Into::into))
        }

        fn copy(&mut self, text: &str) -> Result<()> {
            let clipboard = self.clipboard.as_mut().context("no clipboard")?;
            clipboard.push(text.into());
            Ok(())
        }
    }

    pub fn empty_app() -> (tempfile::TempDir, App) {
        let home = tempfile::tempdir().unwrap();
        let app = App::open(&Paths::in_home(home.path().into()).unwrap()).unwrap();
        (home, app)
    }
}

#[cfg(test)]
mod tests {
    use super::script::{Script, empty_app};
    use super::*;
    use crate::fixtures;
    use crate::paths::Paths;

    /// Answers with `keys` and `lines`, and returns what was printed.
    fn run(app: &mut App, keys: &str, lines: &[Option<&'static str>]) -> String {
        let mut script = Script::new(keys, lines);
        let mut out = Vec::new();
        walk(app, &mut script, &mut out, None, Style::new(false, None)).unwrap();
        script.check_finished();
        String::from_utf8(out).unwrap()
    }

    fn reason(app: &App, id: i64) -> String {
        app.show(&ItemRef::Task(id)).unwrap().verdict.map_or("done".into(), |v| v.reason)
    }

    #[test]
    fn each_key_saves_its_answer() {
        let (_home, mut app) = empty_app();
        for title in ["a", "b", "c", "d", "e", "f", "g"] {
            app.add(title, None, None, None, None).unwrap();
        }
        // `x` does nothing.
        run(&mut app, "txslzwd ", &[Some("3d"), Some("Sam")]);
        let reasons: Vec<_> = (1..=7).map(|id| reason(&app, id)).collect();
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
        assert!(run(&mut app, "d", &[]).starts_with("  Task 1 of 1\n\n  7  g\n"));
        assert_eq!(run(&mut app, "", &[]), "  Nothing to triage.\n");
    }

    #[test]
    fn a_wait_that_nothing_ends_gives_a_warning() {
        let (_home, mut app) = empty_app();
        app.add("a", None, None, None, None).unwrap();
        let text = run(&mut app, "w", &[Some("ENG-9")]);
        assert!(text.contains("\n  Warning: no other task links to ENG-9"), "{text}");
    }

    #[test]
    fn links_in_the_home_folder_are_short() {
        let home = dirs::home_dir().unwrap();
        assert_eq!(from_home(home.join("plans/kite.md").display().to_string()), "~/plans/kite.md");
        for link in ["/elsewhere/kite.md", "ENG-245", "https://example.test/a"] {
            assert_eq!(from_home(link.into()), link);
        }
    }

    #[test]
    fn a_bad_or_cancelled_answer_asks_again() {
        let (_home, mut app) = empty_app();
        app.add("a", None, None, None, None).unwrap();
        let lines = [Some("someday"), Some("today"), None, Some(" "), Some("Sam")];
        let text = run(&mut app, "zzzww", &lines);
        for message in ["expected today", "after today", "such as: Sam", "name a person"] {
            assert!(text.contains(message), "{message}: {text}");
        }
        assert_eq!(reason(&app, 1), "waiting on Sam");
    }

    #[test]
    fn an_empty_day_uses_the_default_snooze() {
        let (_home, mut app) = empty_app();
        app.add("a", None, None, None, None).unwrap();
        run(&mut app, "z", &[Some("")]);
        assert_eq!(reason(&app, 1), "snoozed for 3 days");
    }

    #[test]
    fn a_project_does_not_answer_the_question() {
        let (_home, mut app) = empty_app();
        app.add("a", None, None, None, None).unwrap();
        let project = |app: &App| app.show(&ItemRef::Task(1)).unwrap().item.attention.project;

        let text = run(&mut app, "ppq", &[Some("two words"), Some("Garden")]);
        assert!(text.contains("one word") && text.contains("Project  garden"), "{text}");
        assert_eq!(project(&app), Some("garden".parse().unwrap()));
        assert_eq!(reason(&app, 1), "not triaged yet");

        run(&mut app, "pq", &[None]);
        assert!(project(&app).is_some());
        run(&mut app, "ps", &[Some("")]);
        assert_eq!((project(&app), reason(&app, 1)), (None, "marked soon".into()));
    }

    #[test]
    fn copying_a_link_does_not_answer_the_question() {
        let (_home, mut app) = empty_app();
        let home = dirs::home_dir().unwrap().join("plans/kite.md").display().to_string();
        app.add("a", Some(&home), None, None, None).unwrap();
        app.add("b", None, None, None, None).unwrap();
        let mut copy = |keys: &str, works: bool| {
            let mut script = Script::new(keys, &[]);
            script.clipboard = script.clipboard.filter(|_| works);
            let mut out = Vec::new();
            walk(&mut app, &mut script, &mut out, None, Style::new(false, None)).unwrap();
            script.check_finished();
            (String::from_utf8(out).unwrap(), script.clipboard)
        };
        // The path is whole, although the screen has a `~`. Task 2 has nothing to copy.
        let (text, copied) = copy("c cq", true);
        assert_eq!(copied.unwrap(), [home.as_str()]);
        assert!(text.contains(&format!("  Copied {home}\n\n  [t]oday")), "{text}");
        assert_eq!(text.matches("[c]opy the link").count(), 2, "{text}");

        let (text, _) = copy("cs ", false);
        assert!(text.contains(&format!("  no clipboard\n  {home}\n")), "{text}");
        assert_eq!(
            (reason(&app, 1), reason(&app, 2)),
            ("marked soon".into(), "not triaged yet".into())
        );
    }

    #[test]
    fn quitting_keeps_the_answers_so_far() {
        let (_home, mut app) = empty_app();
        app.add("a", None, None, None, None).unwrap();
        app.add("b", None, None, None, None).unwrap();
        run(&mut app, "sq", &[]);
        assert_eq!(
            (reason(&app, 1), reason(&app, 2)),
            ("marked soon".into(), "not triaged yet".into())
        );
    }

    #[test]
    fn walks_only_stale_and_new_items_with_the_oldest_new_item_first() {
        let home = tempfile::tempdir().unwrap();
        fixtures::write(home.path(), 1, 0, &jiff::ZonedDateTime::now()).unwrap();
        let mut app = App::open(&Paths::in_home(home.path().into()).unwrap()).unwrap();
        app.add("newest", None, None, None, None).unwrap();

        let titles: Vec<_> =
            app.untriaged(None).unwrap().into_iter().map(|e| e.item.title).collect();
        let expected = ["Plan the picnic", "Paint the shed", "Learn to juggle", "newest"];
        assert_eq!(titles, expected);
        run(&mut app, "ssss", &[]);
        assert!(app.untriaged(None).unwrap().is_empty());
    }
}
