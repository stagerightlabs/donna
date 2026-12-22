//! `donna triage`: shows one item at a time and saves each answer at once.

use std::io::Write;

use anyhow::Result;

use crate::app::{App, Entry};
use crate::dates::{DEFAULT_SNOOZE, When};
use crate::item::Urgency;
use crate::print;
use crate::terminal::Key;
use crate::triage::Group;

const KEYS: &str = "[n]ow [s]oon [l]ater snoo[z]e [w]ait [d]one [space] skip [q]uit";

/// Where the answers come from: a terminal, or a script in the tests.
pub trait Input {
    fn key(&mut self) -> Result<Key>;
    /// Asks for a line of text. Returns `None` when the user cancels.
    fn line(&mut self, out: &mut dyn Write, prompt: &str) -> Result<Option<String>>;
}

pub fn walk(app: &mut App, input: &mut impl Input, out: &mut impl Write) -> Result<()> {
    let queue = app.untriaged()?;
    if queue.is_empty() {
        writeln!(out, "Nothing to triage.")?;
        return Ok(());
    }
    for (i, queued) in queue.iter().enumerate() {
        // Another process can change the item while an earlier one is on screen.
        let entry = app.show(&queued.item.item_ref)?;
        if !needs_triage(&entry) {
            continue;
        }
        writeln!(out, "{} of {}", i + 1, queue.len())?;
        print::details(out, &entry)?;
        if !ask(app, &entry, input, out)? {
            writeln!(out, "Stopped. Every answer so far is saved.")?;
            return Ok(());
        }
        writeln!(out)?;
    }
    writeln!(out, "That was the last one.")?;
    Ok(())
}

pub fn needs_triage(entry: &Entry) -> bool {
    matches!(entry.group(), Some(Group::New | Group::Stale))
}

/// Asks until an answer is saved or the item is skipped. Returns false when the user quits.
fn ask(app: &mut App, entry: &Entry, input: &mut impl Input, out: &mut impl Write) -> Result<bool> {
    let item_ref = &entry.item.item_ref;
    loop {
        writeln!(out, "{KEYS}")?;
        out.flush()?;
        let (result, saved) = match input.key()? {
            Key::Char('n') => ("Set", app.set(item_ref, Some(Urgency::Now), None)),
            Key::Char('s') => ("Set", app.set(item_ref, Some(Urgency::Soon), None)),
            Key::Char('l') => ("Set", app.set(item_ref, Some(Urgency::Later), None)),
            Key::Char('z') => {
                let prompt =
                    format!("Until (tomorrow, friday, 3d, YYYY-MM-DD) [{DEFAULT_SNOOZE}]: ");
                let Some(text) = input.line(out, &prompt)? else { continue };
                let text = if text.trim().is_empty() { DEFAULT_SNOOZE } else { &text };
                let when = text.parse::<When>().map_err(anyhow::Error::msg);
                ("Snoozed", when.and_then(|when| app.snooze(item_ref, when)))
            }
            Key::Char('w') => {
                let Some(who) = input.line(out, "Waiting on: ")? else { continue };
                ("Waiting", app.wait(item_ref, &who))
            }
            Key::Char('d') => ("Done", app.done(item_ref).map(|(entry, _)| entry)),
            Key::Char(' ') => {
                writeln!(out, "Skipped")?;
                return Ok(true);
            }
            Key::Char('q') | Key::Escape | Key::Interrupt => return Ok(false),
            _ => continue,
        };
        match saved {
            Ok(entry) => {
                print::result(out, result, &entry)?;
                return Ok(true);
            }
            // A bad date, or another process finished the item. The user can still skip it.
            Err(e) => writeln!(out, "{e:#}")?,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;
    use crate::item::ItemRef;
    use crate::paths::Paths;
    use std::collections::VecDeque;

    struct Script {
        keys: VecDeque<char>,
        lines: VecDeque<Option<&'static str>>,
    }

    impl Input for Script {
        fn key(&mut self) -> Result<Key> {
            Ok(Key::Char(self.keys.pop_front().expect("the script ran out of keys")))
        }

        fn line(&mut self, _: &mut dyn Write, _: &str) -> Result<Option<String>> {
            Ok(self.lines.pop_front().expect("the script ran out of lines").map(Into::into))
        }
    }

    /// Answers with `keys` and `lines`, and returns what was printed.
    fn run(app: &mut App, keys: &str, lines: &[Option<&'static str>]) -> String {
        let mut script =
            Script { keys: keys.chars().collect(), lines: lines.iter().copied().collect() };
        let mut out = Vec::new();
        walk(app, &mut script, &mut out).unwrap();
        assert!(script.keys.is_empty() && script.lines.is_empty(), "the script did not finish");
        String::from_utf8(out).unwrap()
    }

    fn empty_app() -> (tempfile::TempDir, App) {
        let home = tempfile::tempdir().unwrap();
        let app = App::open(&Paths::in_home(home.path().into()).unwrap()).unwrap();
        (home, app)
    }

    fn reason(app: &App, id: i64) -> String {
        app.show(&ItemRef::Task(id)).unwrap().verdict.map_or("done".into(), |v| v.reason)
    }

    #[test]
    fn each_key_saves_its_answer() {
        let (_home, mut app) = empty_app();
        for title in ["a", "b", "c", "d", "e", "f", "g"] {
            app.add(title, None, None, None).unwrap();
        }
        // `x` does nothing.
        run(&mut app, "nxslzwd ", &[Some("3d"), Some("Sam")]);
        let reasons: Vec<_> = (1..=7).map(|id| reason(&app, id)).collect();
        let expected = [
            "marked now",
            "marked soon",
            "marked later",
            "snoozed for 3 days",
            "waiting on Sam",
            "done",
            "not triaged yet",
        ];
        assert_eq!(reasons, expected);
        assert!(run(&mut app, "d", &[]).starts_with("1 of 1\ntask:7"));
        assert_eq!(run(&mut app, "", &[]), "Nothing to triage.\n");
    }

    #[test]
    fn a_bad_or_cancelled_answer_asks_again() {
        let (_home, mut app) = empty_app();
        app.add("a", None, None, None).unwrap();
        let lines = [Some("someday"), Some("today"), None, Some(" "), Some("Sam")];
        let text = run(&mut app, "zzzww", &lines);
        for message in ["expected today", "after today", "name a person"] {
            assert!(text.contains(message), "{message}: {text}");
        }
        assert_eq!(reason(&app, 1), "waiting on Sam");
    }

    #[test]
    fn an_empty_day_uses_the_default_snooze() {
        let (_home, mut app) = empty_app();
        app.add("a", None, None, None).unwrap();
        run(&mut app, "z", &[Some("")]);
        assert_eq!(reason(&app, 1), "snoozed for 3 days");
    }

    #[test]
    fn quitting_keeps_the_answers_so_far() {
        let (_home, mut app) = empty_app();
        app.add("a", None, None, None).unwrap();
        app.add("b", None, None, None).unwrap();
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
        app.add("newest", None, None, None).unwrap();

        let titles: Vec<_> = app.untriaged().unwrap().into_iter().map(|e| e.item.title).collect();
        let expected = [
            "Plan the picnic (soon-and-stale)",
            "Paint the shed (started-and-stale)",
            "Learn to juggle (new)",
            "newest",
        ];
        assert_eq!(titles, expected);
        run(&mut app, "ssss", &[]);
        assert!(app.untriaged().unwrap().is_empty());
    }
}
