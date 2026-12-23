//! Runs the real program against a temporary `DONNA_HOME`.

use assert_cmd::Command;
use serde_json::Value;
use tempfile::TempDir;

struct Donna {
    home: TempDir,
}

impl Donna {
    fn new() -> Self {
        Self { home: tempfile::tempdir().unwrap() }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::cargo_bin("donna").unwrap();
        command.env("DONNA_HOME", self.home.path()).current_dir(self.home.path()).args(args);
        command
    }

    fn json(&self, args: &[&str]) -> Value {
        let output = self.command(args).arg("--json").assert().success().get_output().clone();
        serde_json::from_slice(&output.stdout).unwrap()
    }

    /// Returns stdout and stderr, after a check of the exit code.
    fn text(&self, args: &[&str], code: i32) -> (String, String) {
        let output = self.command(args).assert().code(code).get_output().clone();
        (String::from_utf8(output.stdout).unwrap(), String::from_utf8(output.stderr).unwrap())
    }
}

#[test]
fn a_task_goes_from_added_to_done() {
    let donna = Donna::new();
    assert_eq!(donna.text(&["list"], 0).0, "  Nothing is open.\n");

    let added = donna.json(&["add", "Call the printer", "--link", "ENG-245"]);
    assert_eq!(added["ref"], "task:1");
    assert_eq!(added["link"], "ENG-245");
    donna.json(&["add", "Buy milk"]);

    let expected = "  NEW  2\n\n    1   Call the printer  ENG-245\n    2   Buy milk\n";
    assert_eq!(donna.text(&["list"], 0).0, expected);
    assert_eq!(donna.json(&["show", "1"]), added);
    assert!(donna.text(&["show", "task:1"], 0).0.contains("Link     ENG-245"));

    let done = donna.json(&["done", "task:1"]);
    assert!(done["done_at"].is_string());
    assert!(donna.text(&["done", "task:1"], 0).0.starts_with("Already done"));
    assert_eq!(donna.json(&["show", "task:1"]), done);

    let open = donna.json(&["list"]);
    assert_eq!(open["items"].as_array().unwrap().len(), 1);
    assert_eq!(open["items"][0]["ref"], "task:2");
}

#[test]
fn open_prints_paths_without_a_terminal() {
    let donna = Donna::new();
    // A viewer that fails, so the test also fails if anything starts it.
    std::fs::write(donna.home.path().join("config.toml"), r#"viewer = ["false"]"#).unwrap();
    std::fs::write(donna.home.path().join("my plan.md"), "# Plan").unwrap();
    donna.json(&["add", "Has a file", "--link", "my plan.md"]);
    donna.json(&["add", "Has a row", "--link", "ENG-245"]);
    donna.json(&["add", "Has nothing"]);

    let opened = donna.json(&["open", "task:1"]);
    let path = opened["paths"][0].as_str().unwrap();
    assert!(path.starts_with('/') && path.ends_with("/my plan.md"), "{path}");
    assert_eq!(donna.text(&["open", "task:1"], 0).0, format!("{path}\n"));
    assert!(donna.text(&["open", "task:2"], 1).1.contains("ENG-245"));
    assert!(donna.text(&["open", "task:3"], 1).1.contains("no file to open"));
}

#[test]
fn exit_codes_separate_failure_from_bad_usage() {
    let donna = Donna::new();
    for args in
        [&["show", "9"][..], &["done", "9"], &["add", " "], &["start", "9"], &["wait", "9", " "]]
    {
        let (stdout, stderr) = donna.text(args, 1);
        assert!(stdout.is_empty() && stderr.starts_with("donna: "), "{args:?}: {stderr}");
    }
    for args in [
        &["show", "nope"][..],
        &["add"],
        &["nope"],
        &["list", "--nope"],
        &["set", "1"],
        &["set", "1", "--due", "someday"],
        &["set", "1", "--urgency", "never"],
        &["set", "1", "--due", "3d", "--no-due"],
        &["snooze"],
    ] {
        donna.text(args, 2);
    }
}

/// Runs a command on `task:1` and checks where the item is after it.
fn check(donna: &Donna, args: &[&str], group: &str, reason: &str) {
    let entry = donna.json(args);
    assert_eq!((&entry["group"], &entry["reason"]), (&group.into(), &reason.into()), "{args:?}");
    assert_eq!(donna.json(&["show", "1"]), entry);
}

#[test]
fn a_deadline_beats_a_snooze() {
    let donna = Donna::new();
    assert_eq!(donna.text(&[], 0).0, "  Nothing needs attention now.\n");
    check(&donna, &["add", "Pay rent", "--due", "tomorrow"], "now", "due tomorrow");
    let snoozed = donna.json(&["snooze", "1", "3d"]);
    assert_eq!(snoozed["group"], "now");
    assert!(snoozed["attention_at"].is_string());
    assert_eq!(donna.text(&[], 0).0, "  NOW  1\n\n    1   Pay rent   due tomorrow\n");
    assert_eq!(donna.json(&["next"]), donna.json(&[]));

    donna.json(&["set", "1", "--no-due"]);
    assert_eq!(donna.text(&["list"], 0).0, "  1 snoozed\n");
    let all = donna.text(&["list", "--all"], 0).0;
    assert_eq!(all, "  SNOOZED  1\n\n    1   Pay rent   for 3 days\n");
    assert_eq!(donna.json(&["list", "--all"])["items"][0]["group"], "snoozed");
    assert!(donna.json(&["list"])["items"].as_array().unwrap().is_empty());
    assert_eq!(donna.json(&["show", "1"])["group"], "snoozed");
}

#[test]
fn each_decision_replaces_the_one_before() {
    let donna = Donna::new();
    check(&donna, &["add", "Fix the gate", "--soon"], "soon", "marked soon");
    check(&donna, &["set", "1", "--urgency", "now"], "now", "marked now");
    check(&donna, &["wait", "1", "Sam\n"], "waiting", "waiting on Sam");
    check(&donna, &["start", "1"], "soon", "in progress");
    donna.json(&["snooze", "1", "3d"]);
    check(&donna, &["set", "1", "--urgency", "soon"], "soon", "marked soon");
    donna.json(&["wait", "1", "Sam"]);
    check(&donna, &["snooze", "1"], "snoozed", "snoozed for 3 days");
    assert_eq!(donna.json(&["show", "1"])["waiting_on"], "Sam");

    assert!(donna.text(&["snooze", "1", "today"], 1).1.contains("after today"));
    donna.json(&["done", "1"]);
    assert!(donna.text(&["start", "1"], 1).1.contains("already done"));
    assert!(donna.json(&["show", "1"]).get("group").is_none());
}

#[test]
fn a_snooze_that_is_over_ends_with_the_next_decision() {
    let donna = Donna::new();
    donna.json(&["add", "Fix the gate"]);
    donna.json(&["snooze", "1", "tomorrow"]);
    let database = donna.home.path().join("donna.db");
    let sql = "UPDATE attention SET attention_at = '2026-01-01'";
    rusqlite::Connection::open(database).unwrap().execute(sql, []).unwrap();

    assert_eq!(donna.json(&["show", "1"])["reason"], "back from a snooze");
    check(&donna, &["wait", "1", "Sam"], "waiting", "waiting on Sam");
}

#[test]
fn list_prints_groups_in_order_and_counts_later() {
    let donna = Donna::new();
    donna.json(&["add", "Someday", "--due", "60d"]);
    donna.json(&["add", "Untriaged"]);
    donna.json(&["add", "This week", "--due", "5d"]);
    donna.json(&["add", "Today", "--due", "today"]);
    donna.json(&["add", "Late", "--due", "2026-01-01"]);

    let text = donna.text(&["list"], 0).0;
    let lines: Vec<_> = text.lines().map(|l| l.split("   overdue").next().unwrap()).collect();
    let expected = [
        "  NOW  2",
        "",
        "    5   Late     ",
        "    4   Today       due today",
        "",
        "",
        "  SOON  1",
        "",
        "    3   This week   due in 5 days",
        "",
        "",
        "  NEW  1",
        "",
        "    2   Untriaged",
        "",
        "",
        "  1 later",
    ];
    assert_eq!(lines, expected);
    let all = donna.text(&["list", "--all"], 0).0;
    assert!(all.ends_with("  LATER  1\n\n    1   Someday     due in 60 days\n"), "{all}");
    let next = donna.text(&["next"], 0).0;
    assert!(next.ends_with("due today\n\n\n  1 soon · 1 new · 1 later\n"), "{next}");
    let items = donna.json(&["list"])["items"].clone();
    assert_eq!(items.as_array().unwrap().len(), 5);
    assert_eq!(items[4]["reason"], "due in 60 days");
}

#[test]
fn next_counts_the_rest_when_nothing_needs_attention() {
    let donna = Donna::new();
    assert_eq!(donna.text(&[], 0).0, "  Nothing needs attention now.\n");
    donna.json(&["add", "Untriaged", "--link", "https://example.test/a"]);
    assert_eq!(donna.text(&[], 0).0, "  Nothing needs attention now.\n\n  1 new\n");
    assert!(!donna.text(&["list"], 0).0.contains("example.test"));
    assert!(donna.text(&["show", "1"], 0).0.contains("https://example.test/a"));
}

#[test]
fn triage_refuses_to_run_without_a_terminal() {
    let donna = Donna::new();
    assert!(donna.text(&["triage"], 1).1.contains("needs a terminal"));
    donna.text(&["triage", "--json"], 2);
}
