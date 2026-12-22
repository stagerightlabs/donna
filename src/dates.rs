//! The words that name a day on the command line.

use std::str::FromStr;

use anyhow::{Context, Result};
use jiff::ToSpan;
use jiff::civil::{Date, Weekday};

/// How long a snooze lasts when the user names no day.
pub const DEFAULT_SNOOZE: &str = "3d";

/// A day as typed. `on` turns it into a date.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum When {
    InDays(u32),
    Next(Weekday),
    Date(Date),
}

impl FromStr for When {
    type Err = String;

    /// Accepts `today`, `tomorrow`, a weekday, `3d` or `YYYY-MM-DD`.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let text = text.trim().to_ascii_lowercase();
        let days = text.strip_suffix('d').filter(|n| n.bytes().all(|b| b.is_ascii_digit()));
        if let Some(days) = days.and_then(|n| n.parse().ok()) {
            return Ok(Self::InDays(days));
        }
        Ok(match text.as_str() {
            "today" => Self::InDays(0),
            "tomorrow" => Self::InDays(1),
            "monday" | "mon" => Self::Next(Weekday::Monday),
            "tuesday" | "tue" => Self::Next(Weekday::Tuesday),
            "wednesday" | "wed" => Self::Next(Weekday::Wednesday),
            "thursday" | "thu" => Self::Next(Weekday::Thursday),
            "friday" | "fri" => Self::Next(Weekday::Friday),
            "saturday" | "sat" => Self::Next(Weekday::Saturday),
            "sunday" | "sun" => Self::Next(Weekday::Sunday),
            _ => Date::strptime("%Y-%m-%d", &text).map(Self::Date).map_err(|_| {
                "expected today, tomorrow, a weekday, a number of days such as 3d, or YYYY-MM-DD"
            })?,
        })
    }
}

impl When {
    /// A weekday is always after today, so `friday` on a Friday is a week away.
    pub fn on(self, today: Date) -> Result<Date> {
        match self {
            Self::InDays(days) => {
                let span = 0.days().try_days(days).context("that is too many days")?;
                today.checked_add(span).context("that date is too far away")
            }
            Self::Next(weekday) => Ok(today.nth_weekday(1, weekday)?),
            Self::Date(date) => Ok(date),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn reads_each_form() {
        let friday = date(2026, 1, 30);
        for (text, expected) in [
            ("today", date(2026, 1, 30)),
            ("Tomorrow", date(2026, 1, 31)),
            ("0d", date(2026, 1, 30)),
            ("3d", date(2026, 2, 2)),
            ("sat", date(2026, 1, 31)),
            ("thursday", date(2026, 2, 5)),
            ("friday", date(2026, 2, 6)),
            ("2025-12-31", date(2025, 12, 31)),
        ] {
            assert_eq!(text.parse::<When>().unwrap().on(friday).unwrap(), expected, "{text}");
        }
    }

    #[test]
    fn refuses_anything_else() {
        for text in ["", "d", "-1d", "+1d", "3", "3w", "2026-02-30", "2026-01-02x", "someday"] {
            assert!(text.parse::<When>().is_err(), "{text:?}");
        }
        for days in ["99999999d", "4000000000d"] {
            assert!(days.parse::<When>().unwrap().on(date(2026, 1, 1)).is_err(), "{days}");
        }
    }
}
