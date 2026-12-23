//! Decides which group an item belongs to, and why. Nothing here does I/O.

use jiff::civil::Date;
use jiff::{Unit, ZonedDateTime};
use serde::Serialize;

use crate::blockers::Release;
use crate::item::{Item, Progress, Urgency};

/// An item untouched for this many days is stale.
const STALE_DAYS: i32 = 7;
/// An item due within this many days is soon.
const SOON_DAYS: i32 = 7;

/// In the order that lists print them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Group {
    Today,
    Waiting,
    Stale,
    Soon,
    New,
    Later,
    /// Hidden until its date arrives, except from `list --all`.
    Snoozed,
}

impl Group {
    pub fn name(self) -> &'static str {
        match self {
            Self::Today => "TODAY",
            Self::Waiting => "WAITING",
            Self::Stale => "STALE",
            Self::Soon => "SOON",
            Self::New => "NEW",
            Self::Later => "LATER",
            Self::Snoozed => "SNOOZED",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Verdict {
    pub group: Group,
    pub reason: String,
    /// The reason without what the group's name already says.
    #[serde(skip)]
    pub note: Option<String>,
    #[serde(skip)]
    pub overdue: bool,
    /// In TODAY only because of an earlier decision: a day that has passed, or a snooze or a
    /// wait that is over.
    #[serde(skip)]
    pub leftover: bool,
}

impl Verdict {
    /// The note is the whole reason.
    fn new(group: Group, reason: String) -> Self {
        Self { group, note: Some(reason.clone()), reason, overdue: false, leftover: false }
    }

    fn leftover(reason: String) -> Self {
        Self { leftover: true, ..Self::new(Group::Today, reason) }
    }

    /// The group's name says it all.
    fn plain(group: Group, reason: &str) -> Self {
        Self { group, reason: reason.into(), note: None, overdue: false, leftover: false }
    }

    /// The reason is `prefix`, which repeats the group's name, and then the note.
    fn prefixed(group: Group, prefix: &str, note: String) -> Self {
        Self {
            group,
            reason: format!("{prefix} {note}"),
            note: Some(note),
            overdue: false,
            leftover: false,
        }
    }
}

/// The first rule that matches wins. Days are calendar days in the time zone of `now`.
/// `release` says how a wait on another task ended, if it did.
pub fn classify(item: &Item, release: Option<Release>, now: &ZonedDateTime) -> Verdict {
    let today = now.date();
    let attention = &item.attention;
    let due_in = attention.due.map(|due| days_between(today, due));
    let in_progress = item.progress == Progress::InProgress;
    let soon = attention.urgency == Some(Urgency::Soon);

    if let Some(days) = due_in.filter(|days| *days <= 0) {
        return Verdict { overdue: days < 0, ..Verdict::new(Group::Today, due_reason(days)) };
    }
    if let Some(day) = attention.planned_for {
        return match days_between(day, today) {
            // A change of time zone can put the day in the future.
            ..=0 => Verdict::plain(Group::Today, "planned for today"),
            1 => Verdict::leftover("planned for yesterday".into()),
            days => Verdict::leftover(format!("planned {days} days ago")),
        };
    }
    // A snooze hides an item until its day, even when its wait is over.
    let is_snoozed = attention.attention_at.is_some_and(|back| back > today);
    if let (Some(blocker), Some(release), false) = (&attention.waiting_on, release, is_snoozed) {
        return Verdict::leftover(match release {
            Release::Done => format!("{blocker} is done"),
            Release::Deleted => format!("{blocker} was deleted"),
        });
    }
    if attention.attention_at.is_some_and(|back| back <= today) {
        return Verdict::leftover(match &attention.waiting_on {
            Some(who) => format!("still waiting on {who}"),
            None => "back from a snooze".into(),
        });
    }
    // One day of warning, whatever hides the item.
    if due_in == Some(1) {
        return Verdict::new(Group::Soon, due_reason(1));
    }
    if let Some(back) = attention.attention_at {
        let note = match days_between(today, back) {
            1 => "until tomorrow".into(),
            days => format!("for {days} days"),
        };
        return Verdict::prefixed(Group::Snoozed, "snoozed", note);
    }
    if let Some(who) = &attention.waiting_on {
        return Verdict::prefixed(Group::Waiting, "waiting on", who.clone());
    }
    if item.progress == Progress::InQa {
        return Verdict::new(Group::Waiting, "in QA".into());
    }
    let touched = attention.last_touched.to_zoned_datetime(now.time_zone().clone()).date();
    let untouched = days_between(touched, today);
    if (in_progress || soon) && untouched >= STALE_DAYS {
        return Verdict::new(Group::Stale, format!("untouched for {untouched} days"));
    }
    if let Some(days) = due_in.filter(|days| *days <= SOON_DAYS) {
        return Verdict::new(Group::Soon, due_reason(days));
    }
    if soon {
        return Verdict::plain(Group::Soon, "marked soon");
    }
    if in_progress {
        return Verdict::new(Group::Soon, "in progress".into());
    }
    match (due_in, attention.urgency) {
        (Some(days), _) => Verdict::new(Group::Later, due_reason(days)),
        (None, Some(_)) => Verdict::plain(Group::Later, "marked later"),
        (None, None) => Verdict::plain(Group::New, "not triaged yet"),
    }
}

fn due_reason(days: i32) -> String {
    match days {
        ..-1 => format!("overdue by {} days", -days),
        -1 => "overdue by 1 day".into(),
        0 => "due today".into(),
        1 => "due tomorrow".into(),
        _ => format!("due in {days} days"),
    }
}

fn days_between(from: Date, to: Date) -> i32 {
    from.until((Unit::Day, to)).expect("days between two dates always fit").get_days()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;

    fn at(text: &str) -> ZonedDateTime {
        text.parse().unwrap()
    }

    fn blank(now: &ZonedDateTime) -> Item {
        let mut item = fixtures::named(now).remove(0).item;
        item.progress = Progress::NotStarted;
        item.attention = crate::item::Attention::new(now.timestamp());
        item
    }

    #[test]
    fn named_cases_get_their_group_and_reason() {
        let now = at("2026-03-10T12:00[America/New_York]");
        for case in fixtures::named(&now) {
            let Some((group, reason)) = case.expected else { continue };
            let verdict = classify(&case.item, None, &now);
            assert_eq!((verdict.group, &*verdict.reason), (group, reason), "{}", case.name);
        }
    }

    #[test]
    fn notes_do_not_repeat_the_group() {
        let now = at("2026-03-10T12:00[America/New_York]");
        let cases = fixtures::named(&now);
        for (name, note, overdue) in [
            ("overdue", Some("overdue by 3 days"), true),
            ("due-today", Some("due today"), false),
            ("snoozed", Some("until tomorrow"), false),
            ("waiting-and-back", Some("still waiting on the bike shop"), false),
            ("planned-today", None, false),
            ("planned-yesterday", Some("planned for yesterday"), false),
            ("waiting", Some("Robin"), false),
            ("marked-soon", None, false),
            ("started", Some("in progress"), false),
            ("new", None, false),
            ("later", None, false),
        ] {
            let case = cases.iter().find(|case| case.name == name).unwrap();
            let verdict = classify(&case.item, None, &now);
            assert_eq!((verdict.note.as_deref(), verdict.overdue), (note, overdue), "{name}");
        }
    }

    #[test]
    fn leftovers_are_in_today_only_because_of_an_earlier_decision() {
        let now = at("2026-03-10T12:00[America/New_York]");
        let cases = fixtures::named(&now);
        let leftover = |name: &str| {
            let case = cases.iter().find(|case| case.name == name).unwrap();
            classify(&case.item, None, &now).leftover
        };
        for name in
            ["planned-yesterday", "planned-days-ago", "waiting-and-back", "due-tomorrow-and-back"]
        {
            assert!(leftover(name), "{name}");
        }
        for name in ["overdue", "due-today", "planned-today", "snoozed", "started-and-stale"] {
            assert!(!leftover(name), "{name}");
        }

        let mut item = blank(&now);
        item.attention.planned_for = Some("2026-03-08".parse().unwrap());
        assert!(classify(&item, None, &now).leftover);
        item.attention.due = Some("2026-03-10".parse().unwrap());
        assert!(!classify(&item, None, &now).leftover);
    }

    #[test]
    fn a_finished_blocker_brings_an_item_back() {
        let now = at("2026-03-10T12:00[America/New_York]");
        let day = |text: &str| Some(text.parse().unwrap());
        let mut item = blank(&now);
        item.attention.waiting_on = Some("task:3".into());
        assert_eq!(classify(&item, None, &now).reason, "waiting on task:3");
        let verdict = classify(&item, Some(Release::Done), &now);
        assert_eq!((verdict.group, &*verdict.reason), (Group::Today, "task:3 is done"));
        assert!(verdict.leftover);

        item.attention.attention_at = day("2026-03-12");
        assert_eq!(classify(&item, Some(Release::Done), &now).group, Group::Snoozed);
        item.attention.attention_at = day("2026-03-10");
        assert_eq!(classify(&item, Some(Release::Done), &now).reason, "task:3 is done");
        item.attention.due = day("2026-03-11");
        assert_eq!(classify(&item, Some(Release::Done), &now).reason, "task:3 is done");
        item.attention.due = day("2026-03-10");
        assert_eq!(classify(&item, Some(Release::Done), &now).reason, "due today");
    }

    #[test]
    fn json_has_only_the_group_and_reason() {
        let now = at("2026-03-10T12:00[America/New_York]");
        let json = serde_json::to_value(classify(&blank(&now), None, &now)).unwrap();
        assert_eq!(json, serde_json::json!({ "group": "new", "reason": "not triaged yet" }));
    }

    #[test]
    fn a_planned_day_in_the_future_counts_as_today() {
        let now = at("2026-03-10T12:00[America/New_York]");
        let mut item = blank(&now);
        item.attention.planned_for = Some("2026-03-11".parse().unwrap());
        assert_eq!(classify(&item, None, &now).reason, "planned for today");
    }

    #[test]
    fn qa_is_waiting() {
        let now = at("2026-03-10T12:00[America/New_York]");
        let mut item = blank(&now);
        item.progress = Progress::InQa;
        assert_eq!(classify(&item, None, &now).group, Group::Waiting);
    }

    #[test]
    fn days_change_at_local_midnight() {
        // Both times are 11 March in UTC.
        let before = at("2026-03-10T23:59:59[America/New_York]");
        let after = at("2026-03-11T00:00:00[America/New_York]");

        let mut due = blank(&before);
        due.attention.due = Some("2026-03-12".parse().unwrap());
        assert_eq!(classify(&due, None, &before).reason, "due in 2 days");
        assert_eq!(classify(&due, None, &after).reason, "due tomorrow");

        let mut snoozed = blank(&before);
        snoozed.attention.attention_at = Some("2026-03-11".parse().unwrap());
        assert_eq!(classify(&snoozed, None, &before).group, Group::Snoozed);
        assert_eq!(classify(&snoozed, None, &after).group, Group::Today);

        let mut started = blank(&before);
        started.progress = Progress::InProgress;
        started.attention.last_touched = at("2026-03-04T23:30[America/New_York]").timestamp();
        assert_eq!(classify(&started, None, &before).group, Group::Soon);
        assert_eq!(classify(&started, None, &after).group, Group::Stale);
    }
}
