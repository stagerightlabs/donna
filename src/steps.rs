//! Reads the steps of the plans in a doc, and works out which one is next. Nothing here is saved,
//! because a plan changes all the time.

use std::path::Path;

use serde::Serialize;

use crate::app::one_line;
use crate::docs::plain_lines;
use crate::sources::Folder;

/// What the first words of a status say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Done,
    Blocked,
    NotStarted,
    /// Any other text, such as "In progress".
    Other,
}

impl State {
    /// `Not started. Blocked by Step 1.` is blocked too, because one of its sentences starts with
    /// that word. A part of a step that is blocked does not count: `Not started. The test is
    /// blocked by Step 1.`
    fn of(status: &str) -> Self {
        let starts = |text: &str, words: &str| {
            let start = text.get(..words.len()).filter(|start| start.eq_ignore_ascii_case(words));
            start.is_some() && !text[words.len()..].starts_with(char::is_alphanumeric)
        };
        if starts(status, "done") {
            Self::Done
        } else if starts(status, "blocked") {
            Self::Blocked
        } else if !starts(status, "not started") {
            Self::Other
        } else if status.split(". ").any(|sentence| starts(sentence.trim(), "blocked")) {
            Self::Blocked
        } else {
            Self::NotStarted
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Blocked => "blocked",
            Self::NotStarted => "not started",
            Self::Other => "other",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Step {
    /// The heading above the status.
    pub title: String,
    pub state: State,
    /// The status as it is written.
    pub status: String,
}

/// The place of a plan among the plans of its doc, from the name of its file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Number {
    /// `garden-5-pond.md` in the source folder `garden`.
    Order(u64),
    /// `pond-pr2.md`.
    Pr(u64),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Plan {
    pub path: String,
    pub steps: Vec<Step>,
    #[serde(skip)]
    order: Option<u64>,
    #[serde(skip)]
    pr: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NextStep {
    /// The plan that has the step.
    pub path: String,
    /// Such as `PR 2, step 1: Buy paint`.
    pub title: String,
}

/// The plans of a doc, in their order when that is clear.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Plans {
    pub plans: Vec<Plan>,
    pub next_step: Option<NextStep>,
    /// Why there is no next step.
    #[serde(skip)]
    pub note: Option<String>,
}

impl Plans {
    /// Reads the plans at `paths`. Leaves out one that can't be read, which the scan reports.
    pub fn read(paths: &[String], source: &Folder) -> Self {
        let read = |path: &String| {
            let text = String::from_utf8_lossy(&std::fs::read(path).ok()?).into_owned();
            Some(Plan::new(path, &text, source))
        };
        Self::new(paths.iter().filter_map(read).collect())
    }

    fn new(mut plans: Vec<Plan>) -> Self {
        let mut numbers = numbers(&plans);
        if let Some(numbers) = &mut numbers {
            let mut pairs: Vec<_> = numbers.iter().copied().zip(plans).collect();
            pairs.sort_by_key(|(number, _)| *number);
            (*numbers, plans) = pairs.into_iter().unzip();
        }
        let (next_step, note) = match next_step(&plans, numbers) {
            Ok(next) => (Some(next), None),
            Err(note) => (None, Some(note)),
        };
        Self { plans, next_step, note }
    }

    /// The file to work in: the plan with the next step, or the only plan.
    pub fn file(&self) -> Option<&str> {
        match (&self.next_step, self.plans.as_slice()) {
            (Some(next), _) => Some(&next.path),
            (None, [plan]) => Some(&plan.path),
            _ => None,
        }
    }

    pub fn open_steps(&self) -> usize {
        let steps = self.plans.iter().flat_map(|plan| &plan.steps);
        steps.filter(|step| step.state != State::Done).count()
    }
}

impl Plan {
    fn new(path: &str, text: &str, source: &Folder) -> Self {
        let name = Path::new(path).file_stem().unwrap_or_default().to_string_lossy();
        let steps = read_steps(text, &name, source);
        let (order, pr) = (order_number(&name, &source.name), pr_number(&name));
        Self { path: path.into(), steps, order, pr }
    }
}

/// The number of each plan, all of one kind and all different. `None` when several plans have no
/// clear order.
fn numbers(plans: &[Plan]) -> Option<Vec<Number>> {
    let distinct = |of: fn(&Plan) -> Option<Number>| {
        let numbers: Vec<_> = plans.iter().map(of).collect::<Option<_>>()?;
        let is_new = |(i, number)| !numbers[..i].contains(number);
        numbers.iter().enumerate().all(is_new).then_some(numbers)
    };
    distinct(|plan| plan.order.map(Number::Order)).or(distinct(|plan| plan.pr.map(Number::Pr)))
}

/// The first step that can be worked on, in the first plan with a step left. The error says why
/// there is none.
fn next_step(plans: &[Plan], numbers: Option<Vec<Number>>) -> Result<NextStep, String> {
    if plans.len() > 1 && numbers.is_none() {
        return Err("not clear, because the names of the plans give no order".into());
    }
    let left = |plan: &Plan| plan.steps.iter().any(|step| step.state != State::Done);
    let Some((i, plan)) = plans.iter().enumerate().find(|(_, plan)| left(plan)) else {
        let has_steps = plans.iter().any(|plan| !plan.steps.is_empty());
        return Err(if has_steps { "every step is done" } else { "no step has a status" }.into());
    };
    // `numbers` has none for the only plan when its name has no number.
    let name = match numbers.map(|numbers| numbers[i]) {
        Some(Number::Order(number)) => Some(format!("Plan {number}")),
        Some(Number::Pr(number)) => Some(format!("PR {number}")),
        None => None,
    };
    let is_ready = |step: &&Step| !matches!(step.state, State::Done | State::Blocked);
    let Some(step) = plan.steps.iter().find(is_ready) else {
        let place = name.map(|name| format!(" in {name}")).unwrap_or_default();
        return Err(format!("every step left{place} is blocked"));
    };
    let title = match name {
        Some(name) => match step.title.strip_prefix("Step ") {
            Some(rest) => format!("{name}, step {rest}"),
            None => format!("{name}, {}", step.title),
        },
        None => step.title.clone(),
    };
    Ok(NextStep { path: plan.path.clone(), title })
}

/// The number right after the name of the source folder.
fn order_number(name: &str, source: &str) -> Option<u64> {
    let (name, source) = (name.to_lowercase(), source.to_lowercase());
    let rest = name.strip_prefix(&source)?.strip_prefix('-')?;
    rest.split('-').next()?.parse().ok()
}

/// The number in `pr2` or `pr-2`. In `eng-168-kite`, 168 is a part of a row ID.
fn pr_number(name: &str) -> Option<u64> {
    let name = name.to_lowercase();
    let words: Vec<_> = name.split(|c: char| !c.is_alphanumeric()).collect();
    words.iter().enumerate().find_map(|(i, word)| match word.strip_prefix("pr")? {
        "" => words.get(i + 1)?.parse().ok(),
        digits => digits.parse().ok(),
    })
}

struct Heading {
    id: usize,
    level: usize,
    title: String,
}

/// Each heading with a status. A status about the whole plan, under its title, counts only when
/// there is no other. `name` is the title of a plan that has none.
fn read_steps(text: &str, name: &str, source: &Folder) -> Vec<Step> {
    // The heading that a line is under, and the ones that hold that heading.
    let mut open: Vec<Heading> = Vec::new();
    let mut count = 0;
    let mut steps: Vec<(usize, Step)> = Vec::new();
    // The last status has no text yet, so it is on the next line with text.
    let mut is_empty = false;
    for line in plain_lines(text) {
        let level = heading_level(line);
        if let Some(status) = source.status(line) {
            // A marker can be a heading too, such as `## Status`.
            let mut above = open.iter().filter(|h| level.is_none_or(|level| h.level < level));
            let step = above.clone().rfind(|h| h.title.to_lowercase().starts_with("step "));
            let heading = step.or(above.next_back());
            let id = heading.map_or(0, |heading| if heading.level == 1 { 0 } else { heading.id });
            is_empty = false;
            if steps.iter().all(|(other, _)| *other != id) {
                let title = heading.map_or(name, |heading| &heading.title).to_owned();
                is_empty = status.is_empty();
                steps.push((id, Step { title, state: State::Other, status: one_line(status) }));
            }
        } else if let Some(level) = level {
            is_empty = false;
            count += 1;
            open.retain(|heading| heading.level < level);
            open.push(Heading { id: count, level, title: one_line(line[level..].trim()) });
        } else if is_empty && !line.is_empty() {
            is_empty = false;
            if let Some((_, step)) = steps.last_mut() {
                step.status = one_line(line);
            }
        }
    }
    if steps.iter().any(|(id, _)| *id != 0) {
        steps.retain(|(id, _)| *id != 0);
    }
    let steps = steps.into_iter().map(|(_, step)| Step { state: State::of(&step.status), ..step });
    steps.collect()
}

fn heading_level(line: &str) -> Option<usize> {
    let level = line.bytes().take_while(|b| *b == b'#').count();
    ((1..=6).contains(&level) && line[level..].starts_with(' ')).then_some(level)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(markers: Option<&[&str]>) -> Folder {
        let markers = markers.map(|markers| markers.iter().map(|m| (*m).into()).collect());
        Folder::new("/plans/garden".into(), markers)
    }

    fn plans(files: &[(&str, &str)]) -> Plans {
        let plan = |(name, text): &(&str, &str)| Plan::new(name, text, &source(None));
        Plans::new(files.iter().map(plan).collect())
    }

    /// The title of the next step, or why there is none.
    fn next(files: &[(&str, &str)]) -> String {
        let plans = plans(files);
        plans.next_step.map(|next| next.title).or(plans.note).unwrap()
    }

    #[test]
    fn the_first_words_give_the_state() {
        for (status, expected) in [
            ("Done.", State::Done),
            ("done, merged", State::Done),
            ("Blocked by Step 1.", State::Blocked),
            ("Not started. Blocked by Step 1.", State::Blocked),
            ("Not started. PR 2. Blocked by a question.", State::Blocked),
            ("Not started", State::NotStarted),
            ("Not started. The test is blocked by Step 1.", State::NotStarted),
            ("Not started. Nothing blocks it.", State::NotStarted),
            ("In progress. Blocked soon.", State::Other),
            ("Donezo", State::Other),
            ("Dön", State::Other),
            ("", State::Other),
        ] {
            assert_eq!(State::of(status), expected, "{status}");
        }
    }

    #[test]
    fn a_step_is_a_heading_with_a_status() {
        let steps = |text: &str, markers: Option<&[&str]>| {
            let steps = read_steps(text, "kite", &source(markers)).into_iter();
            steps.map(|step| (step.title, step.status)).collect::<Vec<_>>()
        };
        let pair = |title: &str, status: &str| (title.to_owned(), status.to_owned());
        // The status under the title is about the whole plan. A note inside a step is no step.
        let text = "# Kite\n**Status**: Started.\n\n## Steps\n### Step 1: Buy *paper*\n\
                    #### Notes\nBlue.\n- **Status:** Done.\n**Status**: Again.\n\
                    ### Step 2: Fly\n```\n# Code\n**Status**: x\n```\n**Status**:\n\nNot started.\n";
        let expected = [pair("Step 1: Buy *paper*", "Done."), pair("Step 2: Fly", "Not started.")];
        assert_eq!(steps(text, None), expected);
        assert_eq!(steps("# Kite\n**Status**: Done.", None), [pair("Kite", "Done.")]);
        assert_eq!(steps("**Status**: Done.", None), [pair("kite", "Done.")]);
        assert_eq!(steps("# Kite\n**Status**:\n## End\nText", None), [pair("Kite", "")]);

        let text = "# Kite\n## Why\nWind.\n## Status\n\nDone.\n";
        assert_eq!(steps(text, Some(&["## Status"])), [pair("Kite", "Done.")]);
        let text = "# Kite\n## Buy\n### Status\nDone.\n## Fly\n### Status\nBlocked.\n";
        let expected = [pair("Buy", "Done."), pair("Fly", "Blocked.")];
        assert_eq!(steps(text, Some(&["### Status"])), expected);
        // Every file is a plan, so the usual markers say what a status is.
        assert_eq!(steps("# Kite\n**Status**: Done.", Some(&[])), [pair("Kite", "Done.")]);
        assert!(steps("# Kite\nText", Some(&[])).is_empty());
    }

    #[test]
    fn the_name_of_a_file_can_have_a_number() {
        for (name, order, pr) in [
            ("garden-5-pond", Some(5), None),
            ("Garden-3-eng-277-pond-pr2", Some(3), Some(2)),
            ("eng-168-pond", None, None),
            ("pond-pr-12-hedge", None, Some(12)),
            ("garden-pond-5", None, None),
            ("gardens-5", None, None),
            ("garden-2027x", None, None),
            ("sprint-3", None, None),
        ] {
            assert_eq!((order_number(name, "garden"), pr_number(name)), (order, pr), "{name}");
        }
    }

    const OPEN: &str = "# Pond\n## Step 1: Dig\n**Status**: Done.\n\
                        ## Step 2: Wait\n**Status**: Blocked by the rain.\n\
                        ## Step 3: Fill\n**Status**: Not started.\n";
    const DONE: &str = "# Hedge\n**Status**: Done.\n";
    const STUCK: &str = "# Hut\n**Status**: Blocked by the pond.\n";

    #[test]
    fn the_next_step_is_in_the_first_plan_with_steps_left() {
        assert_eq!(next(&[("pond.md", OPEN)]), "Step 3: Fill");
        assert_eq!(next(&[("garden-4-pond.md", OPEN)]), "Plan 4, step 3: Fill");
        // Numbers, not text, and a plan that is done does not count.
        let files = [("garden-10-a.md", OPEN), ("garden-2-b.md", OPEN), ("garden-1-c.md", DONE)];
        assert_eq!(next(&files), "Plan 2, step 3: Fill");
        assert_eq!(plans(&files).file(), Some("garden-2-b.md"));
        assert_eq!(next(&[("a-pr2.md", OPEN), ("z-pr-1.md", "**Status**: x")]), "PR 1, z-pr-1");
        // One order number for the work, and a number for each of its pull requests.
        let files = [("garden-3-a-pr2.md", OPEN), ("garden-3-b-pr1.md", DONE)];
        assert_eq!(next(&files), "PR 2, step 3: Fill");
    }

    #[test]
    fn a_next_step_that_is_not_clear_is_not_guessed() {
        let unclear = "not clear, because the names of the plans give no order";
        for names in [["a.md", "b-pr1.md"], ["garden-1-a.md", "b-pr2.md"], ["a-pr1.md", "b-pr1.md"]]
        {
            let files = names.map(|name| (name, OPEN));
            assert_eq!(next(&files), unclear, "{names:?}");
            assert_eq!(plans(&files).file(), None);
        }
        // The next plan probably needs the one that is blocked.
        let files = [("a-pr1.md", STUCK), ("b-pr2.md", OPEN)];
        assert_eq!(next(&files), "every step left in PR 1 is blocked");
        assert_eq!(next(&[("a.md", DONE)]), "every step is done");
        assert_eq!(next(&[("a.md", "# A note")]), "no step has a status");
        assert_eq!(plans(&files).open_steps(), 3);
        assert_eq!(plans(&[("a.md", STUCK)]).file(), Some("a.md"));
    }
}
