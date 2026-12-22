//! Prints items as text.

use std::io::{self, Write};

use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::app::Entry;
use crate::item::Progress;
use crate::triage::Group;

/// Says what a command did, and where the item is now.
pub fn result(out: &mut impl Write, result: &str, entry: &Entry) -> io::Result<()> {
    match &entry.verdict {
        Some(v) => writeln!(out, "{result}: {}  ({}: {})", line(entry), v.group.name(), v.reason),
        None => writeln!(out, "{result}: {}", line(entry)),
    }
}

/// Expects the entries in group order. LATER and SNOOZED are only counts, unless `all` is set.
pub fn groups(out: &mut impl Write, entries: &[Entry], all: bool) -> io::Result<()> {
    for (i, entries) in entries.chunk_by(|a, b| a.group() == b.group()).enumerate() {
        let Some(group) = entries[0].group() else { continue };
        if i > 0 {
            writeln!(out)?;
        }
        if !all && matches!(group, Group::Later | Group::Snoozed) {
            writeln!(out, "{}  {}", group.name(), entries.len())?;
            continue;
        }
        writeln!(out, "{}", group.name())?;
        for entry in entries {
            let reason = entry.verdict.as_ref().map_or("", |verdict| &verdict.reason);
            writeln!(out, "  {}  ({reason})", line(entry))?;
        }
    }
    Ok(())
}

fn line(entry: &Entry) -> String {
    let item = &entry.item;
    match &item.link {
        Some(link) => format!("{}  {}  [{link}]", item.item_ref, item.title),
        None => format!("{}  {}", item.item_ref, item.title),
    }
}

pub fn details(out: &mut impl Write, entry: &Entry) -> io::Result<()> {
    let item = &entry.item;
    let attention = &item.attention;
    writeln!(out, "{}  {}", item.item_ref, item.title)?;
    if let Some(link) = &item.link {
        writeln!(out, "  Link     {link}")?;
    }
    if let Some(verdict) = &entry.verdict {
        writeln!(out, "  Group    {} ({})", verdict.group.name(), verdict.reason)?;
    }
    if item.progress == Progress::InProgress {
        writeln!(out, "  Started  yes")?;
    }
    if let Some(urgency) = attention.urgency {
        writeln!(out, "  Urgency  {}", urgency.as_str())?;
    }
    if let Some(due) = attention.due {
        writeln!(out, "  Due      {due}")?;
    }
    if let Some(back) = attention.attention_at {
        writeln!(out, "  Back on  {back}")?;
    }
    if let Some(who) = &attention.waiting_on {
        writeln!(out, "  Waiting  {who}")?;
    }
    writeln!(out, "  Added    {}", local(item.created_at))?;
    writeln!(out, "  Touched  {}", local(attention.last_touched))?;
    if let Some(done_at) = item.done_at {
        writeln!(out, "  Done     {}", local(done_at))?;
    }
    Ok(())
}

fn local(time: Timestamp) -> String {
    time.to_zoned_datetime(TimeZone::system()).strftime("%Y-%m-%d %H:%M").to_string()
}
