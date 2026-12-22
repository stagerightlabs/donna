//! Decides which group an item belongs to, and why. Nothing here does I/O.

use jiff::civil::Date;
use jiff::{Unit, ZonedDateTime};
use serde::Serialize;

use crate::item::{Item, Progress, Urgency};

/// An item untouched for this many days is stale.
const STALE_DAYS: i32 = 7;
/// An item due within this many days is soon.
const SOON_DAYS: i32 = 7;

/// In the order that lists print them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Group {
    Now,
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
            Self::Now => "NOW",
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
}

/// The first rule that matches wins. Days are calendar days in the time zone of `now`.
pub fn classify(item: &Item, now: &ZonedDateTime) -> Verdict {
    let verdict = |group, reason: String| Verdict { group, reason };
    let today = now.date();
    let attention = &item.attention;
    let due_in = attention.due.map(|due| days_between(today, due));
    let in_progress = item.progress == Progress::InProgress;
    let soon = attention.urgency == Some(Urgency::Soon);

    // A deadline beats a snooze.
    if let Some(days) = due_in.filter(|days| *days <= 1) {
        return verdict(Group::Now, due_reason(days));
    }
    if let Some(back) = attention.attention_at {
        if back > today {
            let reason = match days_between(today, back) {
                1 => "snoozed until tomorrow".into(),
                days => format!("snoozed for {days} days"),
            };
            return verdict(Group::Snoozed, reason);
        }
        return verdict(
            Group::Now,
            match &attention.waiting_on {
                Some(who) => format!("still waiting on {who}"),
                None => "back from a snooze".into(),
            },
        );
    }
    if attention.urgency == Some(Urgency::Now) {
        return verdict(Group::Now, "marked now".into());
    }
    if let Some(who) = &attention.waiting_on {
        return verdict(Group::Waiting, format!("waiting on {who}"));
    }
    if item.progress == Progress::InQa {
        return verdict(Group::Waiting, "in QA".into());
    }
    let touched = attention.last_touched.to_zoned_datetime(now.time_zone().clone()).date();
    let untouched = days_between(touched, today);
    if (in_progress || soon) && untouched >= STALE_DAYS {
        return verdict(Group::Stale, format!("untouched for {untouched} days"));
    }
    if let Some(days) = due_in.filter(|days| *days <= SOON_DAYS) {
        return verdict(Group::Soon, due_reason(days));
    }
    if soon {
        return verdict(Group::Soon, "marked soon".into());
    }
    if in_progress {
        return verdict(Group::Soon, "in progress".into());
    }
    match (due_in, attention.urgency) {
        (Some(days), _) => verdict(Group::Later, due_reason(days)),
        (None, Some(_)) => verdict(Group::Later, "marked later".into()),
        (None, None) => verdict(Group::New, "not triaged yet".into()),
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
            let expected = Verdict { group, reason: reason.into() };
            assert_eq!(classify(&case.item, &now), expected, "{}", case.name);
        }
    }

    #[test]
    fn qa_is_waiting() {
        let now = at("2026-03-10T12:00[America/New_York]");
        let mut item = blank(&now);
        item.progress = Progress::InQa;
        assert_eq!(classify(&item, &now).group, Group::Waiting);
    }

    #[test]
    fn days_change_at_local_midnight() {
        // Both times are 11 March in UTC.
        let before = at("2026-03-10T23:59:59[America/New_York]");
        let after = at("2026-03-11T00:00:00[America/New_York]");

        let mut due = blank(&before);
        due.attention.due = Some("2026-03-12".parse().unwrap());
        assert_eq!(classify(&due, &before).reason, "due in 2 days");
        assert_eq!(classify(&due, &after).reason, "due tomorrow");

        let mut snoozed = blank(&before);
        snoozed.attention.attention_at = Some("2026-03-11".parse().unwrap());
        assert_eq!(classify(&snoozed, &before).group, Group::Snoozed);
        assert_eq!(classify(&snoozed, &after).group, Group::Now);

        let mut started = blank(&before);
        started.progress = Progress::InProgress;
        started.attention.last_touched = at("2026-03-04T23:30[America/New_York]").timestamp();
        assert_eq!(classify(&started, &before).group, Group::Soon);
        assert_eq!(classify(&started, &after).group, Group::Stale);
    }
}
