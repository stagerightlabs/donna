//! Invented data for the tests and the sandbox. Nothing here comes from a real item.
//!
//! The same seed and "now" always give the same data, and every date is relative to "now".

mod sandbox;

use jiff::{ToSpan, ZonedDateTime};

use crate::item::{Attention, Item, ItemRef, Progress, Urgency};
use crate::triage::Group;

pub use sandbox::{MARKER, write};

/// An item that shows one rule, or one awkward overlap of rules.
#[derive(Debug, Clone, PartialEq)]
pub struct Case {
    pub name: &'static str,
    pub item: Item,
    /// The group and reason it must get. A finished item has none.
    pub expected: Option<(Group, &'static str)>,
}

/// The dates are in days from now.
#[derive(Default)]
struct Spec {
    due: Option<i32>,
    planned: Option<i32>,
    back: Option<i32>,
    urgency: Option<Urgency>,
    waiting_on: Option<&'static str>,
    started: bool,
    untouched: i32,
    done: bool,
    project: Option<&'static str>,
}

/// How long ago the first item was added. No item is untouched for longer.
const OLDEST_DAYS: i32 = 40;

fn build(id: usize, title: String, spec: Spec, now: &ZonedDateTime) -> Item {
    let day = |days: i32| now.date().saturating_add(days.days());
    // Later items are newer, but all are older than any `untouched` value.
    let created = now.saturating_sub(OLDEST_DAYS.days()).saturating_add((id as i64).seconds());
    let touched = now.saturating_sub(spec.untouched.days());
    let to_second = |time: ZonedDateTime| {
        jiff::Timestamp::from_second(time.timestamp().as_second()).expect("the time is in range")
    };
    Item {
        item_ref: ItemRef::Task(id as i64),
        title,
        link: None,
        task: None,
        created_at: to_second(created),
        done_at: spec.done.then(|| to_second(touched.clone())),
        progress: if spec.started { Progress::InProgress } else { Progress::NotStarted },
        attention: Attention {
            due: spec.due.map(day),
            planned_for: spec.planned.map(day),
            attention_at: spec.back.map(day),
            urgency: spec.urgency,
            waiting_on: spec.waiting_on.map(Into::into),
            project: spec.project.map(|name| name.parse().expect("the name is valid")),
            last_touched: to_second(touched),
            position: None,
        },
    }
}

/// At least one item for each rule, with ids from 1.
pub fn named(now: &ZonedDateTime) -> Vec<Case> {
    use Group::*;
    let d = Spec::default;
    let soon = Some(Urgency::Soon);
    let (home, garden) = (Some("home"), Some("garden"));
    let (party, crafts) = (Some("party"), Some("crafts"));
    let specs = [
        (
            "overdue",
            "Return the library books",
            Spec { due: Some(-3), ..d() },
            Some((Today, "overdue by 3 days")),
        ),
        (
            "overdue-and-snoozed",
            "Renew the parking permit",
            Spec { due: Some(-1), back: Some(5), ..d() },
            Some((Today, "overdue by 1 day")),
        ),
        (
            "due-today",
            "Post the birthday card",
            Spec { due: Some(0), project: party, ..d() },
            Some((Today, "due today")),
        ),
        (
            "due-tomorrow",
            "Pay the window cleaner",
            Spec { due: Some(1), waiting_on: Some("Alex"), project: home, ..d() },
            Some((Soon, "due tomorrow")),
        ),
        (
            "snoozed",
            "Sort the photo box",
            Spec { back: Some(1), urgency: soon, project: home, ..d() },
            Some((Snoozed, "snoozed until tomorrow")),
        ),
        (
            "snooze-over",
            "Try the new bakery",
            Spec { back: Some(0), ..d() },
            Some((Today, "back from a snooze")),
        ),
        (
            "waiting-and-back",
            "Collect the repaired bike",
            Spec { back: Some(-2), waiting_on: Some("the bike shop"), ..d() },
            Some((Today, "still waiting on the bike shop")),
        ),
        (
            "planned-today",
            "Fix the dripping tap",
            Spec { planned: Some(0), project: home, ..d() },
            Some((Today, "planned for today")),
        ),
        (
            "waiting",
            "Book the band",
            Spec {
                waiting_on: Some("Robin"),
                urgency: soon,
                started: true,
                untouched: 20,
                project: party,
                ..d()
            },
            Some((Waiting, "waiting on Robin")),
        ),
        (
            "started-and-stale",
            "Paint the shed",
            Spec { started: true, untouched: 7, project: garden, ..d() },
            Some((Stale, "untouched for 7 days")),
        ),
        (
            "soon-and-stale",
            "Plan the picnic",
            Spec { urgency: soon, due: Some(4), untouched: 12, ..d() },
            Some((Stale, "untouched for 12 days")),
        ),
        (
            "due-this-week",
            "Order the seeds",
            Spec { due: Some(7), urgency: Some(Urgency::Later), project: garden, ..d() },
            Some((Soon, "due in 7 days")),
        ),
        (
            "marked-soon",
            "Clean the gutters",
            Spec { urgency: soon, untouched: 6, project: home, ..d() },
            Some((Soon, "marked soon")),
        ),
        (
            "started",
            "Knit the scarf with the striped pattern from the library book, and leave enough wool for the matching hat",
            Spec { started: true, untouched: 1, project: crafts, ..d() },
            Some((Soon, "in progress")),
        ),
        (
            "new",
            "Learn to juggle",
            Spec { untouched: OLDEST_DAYS - 1, ..d() },
            Some((New, "not triaged yet")),
        ),
        (
            "later",
            "Build a kite",
            Spec { urgency: Some(Urgency::Later), untouched: 20, project: crafts, ..d() },
            Some((Later, "marked later")),
        ),
        (
            "due-next-week",
            "Return the ladder",
            Spec { due: Some(8), project: garden, ..d() },
            Some((Later, "due in 8 days")),
        ),
        (
            "done",
            "Water the plants",
            Spec { done: true, due: Some(-1), project: crafts, ..d() },
            None,
        ),
        (
            "planned-yesterday",
            "Iron the tablecloth",
            Spec { planned: Some(-1), untouched: 1, project: home, ..d() },
            Some((Today, "planned for yesterday")),
        ),
        (
            "planned-days-ago",
            "Oil the garden gate",
            Spec { planned: Some(-9), started: true, untouched: 9, project: garden, ..d() },
            Some((Today, "planned 9 days ago")),
        ),
        (
            "due-tomorrow-and-snoozed",
            "Wrap the present",
            Spec { due: Some(1), back: Some(4), project: party, ..d() },
            Some((Soon, "due tomorrow")),
        ),
        (
            "due-tomorrow-and-back",
            "Bake the bread",
            Spec { due: Some(1), back: Some(0), project: party, ..d() },
            Some((Today, "back from a snooze")),
        ),
    ];
    let cases = specs.into_iter().enumerate().map(|(i, (name, title, spec, expected))| Case {
        name,
        item: build(i + 1, title.into(), spec, now),
        expected,
    });
    cases.collect()
}

/// The named cases at the top of the sandbox's order. The order differs from the ids on purpose,
/// or a list would look the same with the order broken. The other items follow by id.
const FIRST: [&str; 6] = [
    "planned-today",
    "due-tomorrow-and-back",
    "due-this-week",
    "due-today",
    "planned-days-ago",
    "overdue",
];

/// The ids of the first items in the order.
pub fn first(now: &ZonedDateTime) -> Vec<ItemRef> {
    let cases = named(now);
    let find = |name| cases.iter().find(|case| case.name == name).expect("the case exists");
    FIRST.map(|name| find(name).item.item_ref.clone()).into()
}

/// The named cases, then random filler up to `count` items. Tests never check the filler.
pub fn tasks(seed: u64, count: usize, now: &ZonedDateTime) -> Vec<Item> {
    const VERBS: [&str; 6] = ["Clean", "Mend", "Sketch", "Move", "Label", "Measure"];
    const THINGS: [&str; 7] = [
        "the greenhouse",
        "the kayak",
        "the attic",
        "the puppet",
        "the map",
        "the clock",
        "the tent",
    ];
    let mut random = Random(seed);
    let mut items: Vec<_> = named(now).into_iter().map(|case| case.item).collect();
    for id in items.len() + 1..=count {
        let title = format!("{} {}", random.pick(&VERBS), random.pick(&THINGS));
        let mut spec = Spec { untouched: random.below(20) as i32, ..Spec::default() };
        match random.below(6) {
            0 => spec.due = Some(random.below(30) as i32 - 3),
            1 => spec.back = Some(random.below(10) as i32 + 1),
            2 => spec.waiting_on = Some(random.pick(&["Alex", "Robin", "the delivery"])),
            3 => spec.started = true,
            4 => spec.urgency = Some(random.pick(&[Urgency::Soon, Urgency::Later])),
            _ => {}
        }
        spec.project = random.pick(&[None, Some("home"), Some("garden"), Some("crafts")]);
        items.push(build(id, title, spec, now));
    }
    items
}

/// SplitMix64. It is small, and its output never changes with a dependency.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) % limit
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len() as u64) as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_seed_gives_the_same_data_twice() {
        let now: ZonedDateTime = "2026-03-10T12:00[America/New_York]".parse().unwrap();
        assert_eq!(tasks(7, 60, &now), tasks(7, 60, &now));
        assert_ne!(tasks(7, 60, &now), tasks(8, 60, &now));
        assert_eq!(tasks(7, 60, &now).len(), 60);
    }

    #[test]
    fn every_group_has_a_named_case() {
        use Group::*;
        let cases = named(&ZonedDateTime::now());
        for group in [Today, Waiting, Stale, Soon, New, Later, Snoozed] {
            assert!(cases.iter().any(|c| c.expected.is_some_and(|e| e.0 == group)), "{group:?}");
        }
    }
}
