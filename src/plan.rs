//! `donna plan`: clears what is left over, adds tasks to TODAY, and puts them in order.

use std::io::Write;

use anyhow::{Result, anyhow, bail};

use crate::app::{App, Entry, already_done};
use crate::item::{ItemRef, Place, Project};
use crate::print;
use crate::style::Style;
use crate::triage::Group;
use crate::walk::{Input, ask_each, stopped};

pub fn plan(
    app: &mut App,
    input: &mut impl Input,
    out: &mut impl Write,
    project: Option<&Project>,
    style: Style,
) -> Result<()> {
    let finished = clear(app, input, out, project, style)?
        && add(app, input, out, project, style)?
        && order(app, input, out, project, style)?;
    if finished { finish(app, out, project) } else { stopped(out) }
}

/// Starts a step. `about` can have several lines, which must fit in a narrow terminal.
fn heading(
    out: &mut impl Write,
    number: usize,
    name: &str,
    about: &str,
    style: Style,
) -> Result<()> {
    writeln!(out, "  {}", style.bold(&format!("Step {number} of 3: {name}")))?;
    for line in about.lines() {
        writeln!(out, "  {line}")?;
    }
    Ok(())
}

/// Asks what to do with each leftover. Returns false when the user quits.
fn clear(
    app: &mut App,
    input: &mut impl Input,
    out: &mut impl Write,
    project: Option<&Project>,
    style: Style,
) -> Result<bool> {
    let leftovers = app.leftovers(project)?;
    let name = "Clear the leftovers";
    if leftovers.is_empty() {
        heading(out, 1, name, &format!("Nothing is left over{}.", print::scope(project)), style)?;
        write!(out, "\n\n")?;
        return Ok(true);
    }
    let about = "You planned these for a previous day, or they\n\
                 are back from a snooze or a wait.\n\
                 Press a key for each.";
    heading(out, 1, name, about, style)?;
    writeln!(out)?;
    ask_each(app, input, out, &leftovers, is_leftover, style)
}

/// Whether an item is in TODAY only because of an earlier decision.
pub fn is_leftover(entry: &Entry) -> bool {
    entry.verdict.as_ref().is_some_and(|verdict| verdict.leftover)
}

/// Asks once which items to add to TODAY. They go to the bottom, in the order that they were typed.
/// Returns false when the user quits.
fn add(
    app: &mut App,
    input: &mut impl Input,
    out: &mut impl Write,
    project: Option<&Project>,
    style: Style,
) -> Result<bool> {
    let entries = app.list(project)?;
    let name = "Add tasks to today";
    let mut soon = entries.iter().filter(|entry| entry.group() == Some(Group::Soon));
    let Some(first) = soon.next() else {
        heading(out, 2, name, &format!("Nothing is in SOON{}.", print::scope(project)), style)?;
        write!(out, "\n\n")?;
        return Ok(true);
    };
    let example: Vec<_> = [first].into_iter().chain(soon.next()).map(short).collect();
    let about = if entries.iter().any(|entry| entry.group() == Some(Group::Today)) {
        "TODAY is your plan so far. Pick the SOON tasks\n\
         that you want to do today as well."
    } else {
        "TODAY is still empty. Pick the SOON tasks\n\
         that you want to do today."
    };
    heading(out, 2, name, about, style)?;
    writeln!(out)?;
    let shown = |group| matches!(group, Group::Today | Group::Soon);
    print::groups(out, &entries, shown, project, style)?;
    let tasks = if example.len() == 1 { "task" } else { "tasks" };
    writeln!(out, "\n\n  To add tasks to TODAY, type their numbers from")?;
    writeln!(out, "  the list above, in the order to do them.")?;
    writeln!(out, "  For example, {} adds {tasks} {}.", example.join(" "), example.join(" and "))?;
    writeln!(out, "  Press Enter to add none, or q to stop.\n")?;
    let picked = loop {
        let Some(text) = answer(input, out, "  Tasks to add: ")? else { return Ok(false) };
        match pick(app, &text, project) {
            Ok(picked) => break picked,
            Err(e) => writeln!(out, "  {e:#}")?,
        }
    };
    for entry in picked {
        // Choosing today again would end a wait.
        if entry.group() == Some(Group::Today) {
            writeln!(out, "  {} is already in TODAY", entry.item.item_ref)?;
            continue;
        }
        match app.put_last(&entry.item.item_ref) {
            Ok(entry) => {
                write!(out, "  ")?;
                print::result(out, "Added", &entry, style.indented(2))?;
            }
            // Another process finished the item.
            Err(e) => writeln!(out, "  {e:#}")?,
        }
    }
    write!(out, "\n\n")?;
    Ok(true)
}

/// Reads the numbers of open items. One bad number refuses the whole line.
fn pick(app: &App, text: &str, project: Option<&Project>) -> Result<Vec<Entry>> {
    let mut picked: Vec<Entry> = Vec::new();
    let words = text.split(|c: char| c == ',' || c.is_whitespace());
    for word in words.filter(|word| !word.is_empty()) {
        let entry = app.show(&item_ref(word)?)?;
        let item_ref = &entry.item.item_ref;
        if entry.item.done_at.is_some() {
            bail!(already_done(item_ref));
        }
        if let Some(project) = project
            && entry.item.attention.project.as_ref() != Some(project)
        {
            bail!("{item_ref} is not in {project}");
        }
        if !picked.iter().any(|other| other.item.item_ref == *item_ref) {
            picked.push(entry);
        }
    }
    Ok(picked)
}

/// Prints TODAY and asks for a move, until there is none. Returns false when the user quits.
fn order(
    app: &mut App,
    input: &mut impl Input,
    out: &mut impl Write,
    project: Option<&Project>,
    style: Style,
) -> Result<bool> {
    let mut entries = app.today(project)?;
    let about = match entries.len() {
        0 => format!("Nothing is planned for today{}.", print::scope(project)),
        1 => "There is only one task.".into(),
        _ => "P1 is what you do first.".into(),
    };
    heading(out, 3, "Put today in order", &about, style)?;
    if entries.is_empty() {
        return Ok(true);
    }
    writeln!(out)?;
    let mut moved = false;
    loop {
        print::groups(out, &entries, |_| true, project, style)?;
        if entries.len() == 1 {
            return Ok(true);
        }
        write!(out, "\n\n")?;
        if let Some(last) = entries.last().filter(|_| !moved) {
            let id = short(last);
            writeln!(out, "  To move a task, type its number and new place.")?;
            writeln!(out, "  For example, {id} p1 makes task {id} the first.")?;
        }
        writeln!(out, "  Press Enter when the order is right.\n")?;
        loop {
            let Some(text) = answer(input, out, "  Move: ")? else { return Ok(false) };
            if text.is_empty() {
                return Ok(true);
            }
            match move_item(app, &text, project) {
                Ok(()) => break,
                Err(e) => writeln!(out, "  {e:#}")?,
            }
        }
        moved = true;
        entries = app.today(project)?;
        write!(out, "\n\n")?;
    }
}

/// The number to type for an item.
fn short(entry: &Entry) -> String {
    entry.item.item_ref.short()
}

fn move_item(app: &mut App, text: &str, project: Option<&Project>) -> Result<()> {
    let words: Vec<_> = text.split_whitespace().collect();
    let [item, place] = words[..] else {
        bail!("expected a task and its new place, such as 4 p1");
    };
    let item_ref = item_ref(item)?;
    app.move_to(&item_ref, place.parse::<Place>().map_err(|e| anyhow!("{place}: {e}"))?, project)
}

fn item_ref(word: &str) -> Result<ItemRef> {
    word.parse().map_err(|e: String| {
        // The message for a place names it already.
        if e.starts_with(word) { anyhow!(e) } else { anyhow!("{word}: {e}") }
    })
}

/// Reads one trimmed line. Returns `None` when the user quits.
fn answer(input: &mut impl Input, out: &mut impl Write, prompt: &str) -> Result<Option<String>> {
    let text = input.line(out, prompt)?.map(|text| text.trim().to_owned());
    Ok(text.filter(|text| text != "q"))
}

/// Says that the day is planned, and counts what `donna triage` would ask about.
fn finish(app: &App, out: &mut impl Write, project: Option<&Project>) -> Result<()> {
    match app.today(project)?.len() {
        0 => {}
        1 => writeln!(out, "\n  Your day is planned: 1 task.")?,
        count => writeln!(out, "\n  Your day is planned: {count} tasks.")?,
    }
    let entries = app.untriaged(project)?;
    let count = |group| entries.iter().filter(|entry| entry.group() == Some(group)).count();
    let counts = [(count(Group::New), "new"), (count(Group::Stale), "stale")];
    let counts: Vec<_> =
        counts.iter().filter(|(n, _)| *n > 0).map(|(n, name)| format!("{n} {name}")).collect();
    if !counts.is_empty() {
        let flag = project.map(|project| format!(" -p {project}")).unwrap_or_default();
        writeln!(out, "  {}. To go through them: donna triage{flag}", counts.join(", "))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Choice;
    use crate::fixtures;
    use crate::paths::Paths;
    use crate::walk::script::{Script, empty_app};

    type Lines<'a> = &'a [Option<&'static str>];

    fn run(app: &mut App, keys: &str, lines: Lines, project: Option<&str>) -> String {
        let project = project.map(|name| name.parse().unwrap());
        let mut script = Script::new(keys, lines);
        let mut out = Vec::new();
        plan(app, &mut script, &mut out, project.as_ref(), Style::new(false, None)).unwrap();
        script.check_finished();
        String::from_utf8(out).unwrap()
    }

    fn sandbox() -> (tempfile::TempDir, App) {
        let home = tempfile::tempdir().unwrap();
        fixtures::write(home.path(), 1, 0, &jiff::ZonedDateTime::now()).unwrap();
        let app = App::open(&Paths::in_home(home.path().into()).unwrap()).unwrap();
        (home, app)
    }

    /// An app with one task for each choice.
    fn app_with(choices: &[Option<Choice>]) -> (tempfile::TempDir, App) {
        let (home, mut app) = empty_app();
        for choice in choices {
            app.add("task", None, None, *choice, None).unwrap();
        }
        (home, app)
    }

    fn today(app: &App) -> Vec<String> {
        app.today(None).unwrap().iter().map(|entry| entry.item.item_ref.short()).collect()
    }

    const TODAY: Option<Choice> = Some(Choice::Today);
    const SOON: Option<Choice> = Some(Choice::Soon);
    const LATER: Option<Choice> = Some(Choice::Later);

    #[test]
    fn a_whole_day() {
        let (_home, mut app) = sandbox();
        let leftovers = app.leftovers(None).unwrap().len();
        assert!(leftovers > 0);
        let before = today(&app).len();
        let text =
            run(&mut app, &"t".repeat(leftovers), &[Some("4, 13"), Some("13 p1"), Some("")], None);
        assert!(text.contains(&format!("\n\n  Task 1 of {leftovers}\n")), "{text}");
        assert!(text.contains("  For example, 4 21 adds tasks 4 and 21.\n"), "{text}");
        assert_eq!(text.matches("To move a task").count(), 1, "{text}");
        assert!(text.ends_with("new, 2 stale. To go through them: donna triage\n"), "{text}");
        assert_eq!(today(&app)[0], "13");
        assert_eq!(today(&app).len(), before + 2);

        // The answers count for the whole day, so nothing is left over now.
        let text = run(&mut app, "", &[Some(""), Some("")], None);
        assert!(text.contains("  Nothing is left over.\n\n\n  Step 2"), "{text}");
    }

    #[test]
    fn a_skipped_leftover_is_asked_about_again() {
        let (_home, mut app) = sandbox();
        let leftovers = app.leftovers(None).unwrap().len();
        run(&mut app, &" ".repeat(leftovers), &[Some(""), Some("")], None);
        assert_eq!(app.leftovers(None).unwrap().len(), leftovers);
    }

    #[test]
    fn steps_with_nothing_to_do_are_skipped() {
        let (_home, mut app) = empty_app();
        let nothing_yet = "  Step 1 of 3: Clear the leftovers
  Nothing is left over.


  Step 2 of 3: Add tasks to today
  Nothing is in SOON.


  Step 3 of 3: Put today in order
";
        let expected = format!("{nothing_yet}  Nothing is planned for today.\n");
        assert_eq!(run(&mut app, "", &[], None), expected);

        let (_home, mut app) = app_with(&[TODAY]);
        let rest = "  There is only one task.

  TODAY  1

  1.  P1  task

  Your day is planned: 1 task.
";
        assert_eq!(run(&mut app, "", &[], None), format!("{nothing_yet}{rest}"));

        let (_home, mut app) = app_with(&[TODAY, TODAY]);
        run(&mut app, "", &[Some("2 p1"), Some("")], None);
        assert_eq!(today(&app), ["2", "1"]);

        let (_home, mut app) = app_with(&[SOON, None]);
        let text = run(&mut app, "", &[Some("")], None);
        assert!(text.contains("TODAY is still empty") && text.contains("1 adds task 1."), "{text}");
        assert!(
            text.ends_with(
                "  Nothing is planned for today.\n  1 new. To go through them: donna triage\n"
            ),
            "{text}"
        );
    }

    #[test]
    fn one_bad_number_adds_nothing() {
        let (_home, mut app) = app_with(&[SOON, SOON, LATER, SOON]);
        app.done(&[ItemRef::Task(4)]).unwrap();
        for (line, message) in [
            ("1 99", "task:99 does not exist"),
            ("1 4", "task:4 is already done"),
            ("1 boat", "boat: expected"),
            ("1 p1", "p1 is a place"),
        ] {
            let text = run(&mut app, "", &[Some(line), Some("q")], None);
            assert!(text.contains(message), "{line}: {text}");
            assert!(today(&app).is_empty(), "{line}");
        }
        // Any open item can be added, and saying it twice changes nothing.
        let text = run(&mut app, "", &[Some(" 3,,1 task:3 "), Some("")], None);
        assert_eq!(text.matches("  Added 3").count(), 1, "{text}");
        assert_eq!(today(&app), ["3", "1"]);
    }

    #[test]
    fn added_tasks_go_below_today_in_the_order_they_were_typed() {
        let (_home, mut app) = app_with(&[SOON, SOON, TODAY, SOON, TODAY, LATER]);
        // Task 5 is in TODAY already, so it stays where it is.
        run(&mut app, "", &[Some("4 5 1 6"), Some("")], None);
        assert_eq!(today(&app), ["3", "5", "4", "1", "6"]);
        // The others keep their order.
        let open: Vec<_> = app.list(None).unwrap().iter().map(short).collect();
        assert_eq!(open, ["3", "5", "4", "1", "6", "2"]);
    }

    #[test]
    fn an_item_already_in_today_is_left_as_it_is() {
        let (_home, mut app) = app_with(&[SOON]);
        app.add("late", None, Some("today".parse().unwrap()), None, None).unwrap();
        app.wait(&ItemRef::Task(2), "Sam").unwrap();
        let text = run(&mut app, "", &[Some("2")], None);
        assert!(text.contains("task:2 is already in TODAY"), "{text}");
        let item = app.show(&ItemRef::Task(2)).unwrap().item;
        assert_eq!(item.attention.waiting_on.as_deref(), Some("Sam"));
    }

    #[test]
    fn a_bad_move_asks_again() {
        let (_home, mut app) = app_with(&[TODAY, TODAY, LATER]);
        let lines = [Some("2 1"), Some("2"), Some("p1 2"), Some("3 p1"), Some("2 p1"), Some("")];
        let text = run(&mut app, "", &lines, None);
        for message in
            ["1: expected a place", "new place, such as", "p1 is a place", "not in TODAY"]
        {
            assert!(text.contains(message), "{message}: {text}");
        }
        // Only the good move prints the list again.
        assert_eq!(text.matches("  TODAY  2").count(), 2, "{text}");
        assert_eq!(today(&app), ["2", "1"]);
    }

    #[test]
    fn quitting_any_step_keeps_the_answers_so_far() {
        let stopped = "\n  Stopped. Every answer so far is saved.\n";
        let (_home, mut app) = sandbox();
        let leftovers = app.leftovers(None).unwrap().len();
        assert!(run(&mut app, "sq", &[], None).ends_with(stopped));
        assert_eq!(app.leftovers(None).unwrap().len(), leftovers - 1);

        let (_home, mut app) = app_with(&[TODAY, SOON]);
        assert!(run(&mut app, "", &[None], None).ends_with(stopped));
        assert!(run(&mut app, "", &[Some("2"), Some("2 p1"), Some("q")], None).ends_with(stopped));
        assert_eq!(today(&app), ["2", "1"]);
    }

    #[test]
    fn instructions_fit_in_a_narrow_terminal() {
        let (_home, mut app) = sandbox();
        let leftovers = app.leftovers(None).unwrap().len();
        let text = run(&mut app, &"t".repeat(leftovers), &[Some(""), Some("")], None);
        for start in [
            "Step",
            "You planned",
            "are back",
            "TODAY is",
            "that you",
            "To add",
            "the list",
            "Press",
            "P1 is",
            "To move",
            "For",
        ] {
            let mut lines = text.lines().filter(|line| line.trim_start().starts_with(start));
            let line = lines.next().unwrap_or_else(|| panic!("{start}: {text}"));
            assert!(crate::style::width(line) <= 50, "{line}");
        }
    }

    #[test]
    fn a_project_limits_every_step() {
        let (_home, mut app) = empty_app();
        for (project, choice) in
            [("home", TODAY), ("garden", SOON), ("garden", TODAY), ("home", SOON), ("garden", None)]
        {
            app.add("task", None, None, choice, Some(project.parse().unwrap())).unwrap();
        }
        let lines = [Some("4"), Some("2"), Some("3 p1"), Some("")];
        let text = run(&mut app, "", &lines, Some("garden"));
        assert!(text.contains("task:4 is not in garden"), "{text}");
        assert!(!text.contains("  1.  "), "{text}");
        assert!(text.ends_with("donna triage -p garden\n"), "{text}");
        assert_eq!(today(&app), ["1", "3", "2"]);
    }
}
