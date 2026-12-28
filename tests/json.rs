//! Snapshots of what `--json` prints, because scripts and agents read it. A failure here means
//! that the output changed. When that is on purpose, run `INSTA_UPDATE=always cargo test`, and
//! read the diff of `tests/snapshots` before you commit it.

use assert_cmd::Command;
use insta::assert_json_snapshot;
use jiff::civil::Date;
use jiff::{Timestamp, Unit, ZonedDateTime};
use serde_json::Value;
use tempfile::TempDir;

struct Donna {
    home: TempDir,
}

impl Donna {
    /// A home with a task in each group, and a finished one.
    fn new() -> Self {
        let donna = Self { home: tempfile::tempdir().unwrap() };
        let tap = "Fix the dripping tap";
        donna.json(&["add", tap, "--today", "--due", "5d", "-p", "home", "--link", "ENG-245"]);
        donna.json(&["start", "1"]);
        donna.json(&["add", "Paint the wall", "-p", "home"]);
        donna.json(&["wait", "2", "1"]);
        donna.json(&["add", "Oil the gate", "--soon", "-p", "garden"]);
        donna.json(&["add", "Plant the hedge", "--soon", "-p", "garden"]);
        donna.json(&["add", "Buy milk"]);
        donna.json(&["add", "Build a kite", "--later"]);
        donna.json(&["add", "Sort the photos"]);
        donna.json(&["snooze", "7", "3d"]);
        donna.json(&["add", "Sweep the shed", "-p", "shed"]);
        donna.json(&["done", "8"]);
        // It takes a week to become stale.
        let database = rusqlite::Connection::open(donna.home.path().join("donna.db")).unwrap();
        let touched = "UPDATE attention
                       SET last_touched = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-10 days')
                       WHERE ref = 'task:3'";
        assert_eq!(database.execute(touched, []).unwrap(), 1);
        donna
    }

    fn json(&self, args: &[&str]) -> Value {
        self.pipe("", args)
    }

    fn pipe(&self, input: &str, args: &[&str]) -> Value {
        let mut command = Command::cargo_bin("donna").unwrap();
        command.env("DONNA_HOME", self.home.path()).current_dir(self.home.path());
        command.args(args).arg("--json").write_stdin(input.to_owned());
        let output = command.assert().success().get_output().clone();
        let mut value = serde_json::from_slice(&output.stdout).unwrap();
        hide_dates(&mut value, ZonedDateTime::now().date());
        value
    }
}

/// Makes a result the same on every day: `[today+3]` for a day, and `[time]` for a moment.
fn hide_dates(value: &mut Value, today: Date) {
    match value {
        Value::Array(values) => values.iter_mut().for_each(|value| hide_dates(value, today)),
        Value::Object(fields) => fields.values_mut().for_each(|value| hide_dates(value, today)),
        Value::String(text) => {
            if text.parse::<Timestamp>().is_ok() {
                *text = "[time]".into();
            } else if let Ok(day) = text.parse::<Date>() {
                let days = today.until((Unit::Day, day)).unwrap().get_days();
                *text = if days == 0 { "[today]".into() } else { format!("[today{days:+}]") };
            }
        }
        _ => {}
    }
}

#[test]
fn commands_that_show_tasks() {
    let donna = Donna::new();
    assert_json_snapshot!("show", donna.json(&["show", "1"]));
    assert_json_snapshot!("show_finished", donna.json(&["show", "8"]));
    assert_json_snapshot!("today", donna.json(&["today"]));
    // This has every group.
    assert_json_snapshot!("list_all", donna.json(&["list", "--all"]));
    assert_json_snapshot!("list_project", donna.json(&["list", "-p", "home"]));
    assert_json_snapshot!("find_all", donna.json(&["find", "sweep", "--all"]));
    assert_json_snapshot!("history", donna.json(&["history"]));
    assert_json_snapshot!("next", donna.json(&["next"]));
    assert_json_snapshot!("next_empty", donna.json(&["next", "-p", "garden"]));
    assert_json_snapshot!("projects_all", donna.json(&["projects", "--all"]));
}

#[test]
fn commands_that_change_one_task() {
    let donna = Donna::new();
    assert_json_snapshot!("add", donna.json(&["add", "Call Sam"]));
    assert_json_snapshot!("snooze", donna.json(&["snooze", "9", "2d"]));
    assert_json_snapshot!("wait", donna.json(&["wait", "9", "Sam"]));
    assert_json_snapshot!("done", donna.json(&["done", "1"]));
    assert_json_snapshot!("reopen", donna.json(&["reopen", "1"]));
    assert_json_snapshot!("delete", donna.json(&["delete", "1"]));
}

#[test]
fn every_command_that_returns_the_task_has_the_same_shape() {
    let donna = Donna::new();
    let fields = |value: &Value| value.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    let expected = fields(&donna.json(&["show", "5"]));
    for args in [
        &["today", "5"][..],
        &["soon", "5"],
        &["later", "5"],
        &["start", "5"],
        &["edit", "5", "--title", "Buy oat milk"],
        &["next", "5"],
    ] {
        assert_eq!(fields(&donna.json(args)), expected, "{args:?}");
    }
}

#[test]
fn commands_that_change_several_tasks() {
    let donna = Donna::new();
    assert_json_snapshot!("add_pipe", donna.pipe("Call Sam\n", &["add", "-"]));
    assert_json_snapshot!("soon_several", donna.json(&["soon", "5", "6"]));
    assert_json_snapshot!("done_several", donna.json(&["done", "1", "5"]));
    assert_json_snapshot!("reopen_pipe", donna.pipe("1\n", &["reopen", "-"]));
    assert_json_snapshot!("delete_several", donna.json(&["delete", "1", "5"]));
}

#[test]
fn an_import_counts_the_tasks() {
    let donna = Donna { home: tempfile::tempdir().unwrap() };
    let backup = include_str!("data/export-v2.json");
    assert_json_snapshot!("import", donna.pipe(backup, &["import", "-"]));
}
