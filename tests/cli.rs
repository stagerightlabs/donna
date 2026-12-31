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

    /// Runs a command that reads `input` from a pipe. Returns stdout and stderr.
    fn pipe(&self, input: &str, args: &[&str], code: i32) -> (String, String) {
        let mut command = self.command(args);
        let output = command.write_stdin(input).assert().code(code).get_output().clone();
        (String::from_utf8(output.stdout).unwrap(), String::from_utf8(output.stderr).unwrap())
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

    let expected = "  NEW  2\n\n  1.  Call the printer  ENG-245\n  2.  Buy milk\n";
    assert_eq!(donna.text(&["list"], 0).0, expected);
    assert_eq!(donna.json(&["show", "1"]), added);
    assert!(donna.text(&["show", "task:1"], 0).0.contains("Link     ENG-245"));

    let mut done = donna.json(&["done", "task:1"]);
    assert!(done["done_at"].is_string());
    assert_eq!(done.as_object_mut().unwrap().remove("released"), Some(serde_json::json!([])));
    assert!(donna.text(&["done", "task:1"], 0).0.starts_with("Already done"));
    assert_eq!(donna.json(&["show", "task:1"]), done);

    let open = donna.json(&["list"]);
    assert_eq!(open["items"].as_array().unwrap().len(), 1);
    assert_eq!(open["items"][0]["ref"], "task:2");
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
        &["edit", "1"],
        &["edit", "1", "--due", "someday"],
        &["edit", "1", "--urgency", "soon"],
        &["edit", "1", "--today"],
        &["today", "1", "-p", "home"],
        &["-p", "home", "today", "1"],
        &["soon"],
        &["later"],
        &["find"],
        &["set", "1", "--today"],
        &["day"],
        &["open", "1"],
        &["move", "1", "p1"],
        &["add", "Two", "--soon", "--later"],
        &["next", "p1"],
        &["next", "1", "-p", "home"],
        &["-p", "home", "next", "1"],
        &["done", "p1"],
        &["rank", "1", "1"],
        &["rank", "p1", "p2"],
        &["rank", "1", "p0"],
        &["add", "Two", "-p", "two words"],
        &["edit", "1", "-p", "home", "--no-project"],
        &["-p", "home", "add", "Two"],
        &["-p", "home", "done", "1"],
        &["-p", "home", "projects"],
        &["-p", "home", "list", "-p", "home"],
        &["edit", "1", "--due", "3d", "--no-due"],
        &["edit", "1", "--link", "ENG-245", "--no-link"],
        &["snooze"],
        &["done"],
        &["done", "1", "-"],
        &["done", "-", "-"],
        &["done", "1", "nope"],
        &["done", "1", "2", "--trash"],
        &["done", "-", "--trash"],
        &["delete", "-"],
        &["today", "1", "2", "-p", "home"],
        &["-p", "home", "today", "-"],
        &["edit", "1", "2", "--title", "Two"],
        &["edit", "1", "2", "--link", "ENG-1"],
        &["edit", "-", "--title", "Two"],
        &["show", "1", "2"],
        &["show", "-"],
        &["next", "-"],
        &["rank", "-", "p1"],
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
    assert_eq!(donna.text(&[], 0).0, "  Nothing is planned for today.\n");
    check(&donna, &["add", "Pay rent", "--due", "tomorrow"], "soon", "due tomorrow");
    let snoozed = donna.json(&["snooze", "1", "3d"]);
    assert_eq!(snoozed["group"], "soon");
    assert!(snoozed["attention_at"].is_string());
    assert_eq!(donna.text(&["list"], 0).0, "  SOON  1\n\n  1.  Pay rent   due tomorrow\n");
    donna.json(&["edit", "1", "--due", "today"]);
    assert_eq!(donna.text(&[], 0).0, "  TODAY  1\n\n  1.  P1  Pay rent   due today\n");
    assert_eq!(donna.json(&["today"]), donna.json(&[]));

    donna.json(&["edit", "1", "--no-due"]);
    assert_eq!(donna.text(&["list"], 0).0, "  1 snoozed\n");
    let all = donna.text(&["list", "--all"], 0).0;
    assert_eq!(all, "  SNOOZED  1\n\n  1.  Pay rent   for 3 days\n");
    assert_eq!(donna.json(&["list", "--all"])["items"][0]["group"], "snoozed");
    assert!(donna.json(&["list"])["items"].as_array().unwrap().is_empty());
    assert_eq!(donna.json(&["show", "1"])["group"], "snoozed");
}

#[test]
fn each_decision_replaces_the_one_before() {
    let donna = Donna::new();
    check(&donna, &["add", "Fix the gate", "--soon"], "soon", "marked soon");
    check(&donna, &["today", "1"], "today", "planned for today");
    check(&donna, &["wait", "1", "Sam\n"], "waiting", "waiting on Sam");
    check(&donna, &["start", "1"], "soon", "in progress");
    donna.json(&["snooze", "1", "3d"]);
    check(&donna, &["soon", "1"], "soon", "marked soon");
    donna.json(&["wait", "1", "Sam"]);
    check(&donna, &["snooze", "1"], "snoozed", "snoozed for 3 days");
    assert_eq!(donna.json(&["show", "1"])["waiting_on"], "Sam");

    assert!(donna.text(&["snooze", "1", "today"], 1).1.contains("after today"));
    donna.json(&["done", "1"]);
    assert!(donna.text(&["start", "1"], 1).1.contains("already done"));
    assert!(donna.json(&["show", "1"]).get("group").is_none());
}

/// Edits the database, for states that take days to reach.
#[test]
fn a_finished_task_releases_what_waits_on_it() {
    let donna = Donna::new();
    donna.json(&["add", "Buy paint", "--link", "ENG-1"]);
    for title in ["Paint the gate", "Oil the gate", "Plant the hedge", "Hang the sign"] {
        donna.json(&["add", title, "--soon"]);
    }
    let is = |args: &[&str], group: &str, reason: &str| {
        let entry = donna.json(args);
        assert_eq!((&entry["group"], &entry["reason"]), (&group.into(), &reason.into()));
    };
    // A bare number is saved as a ref. A row ID stays as typed.
    is(&["wait", "2", "1"], "waiting", "waiting on task:1");
    is(&["wait", "3", "ENG-1"], "waiting", "waiting on ENG-1");
    is(&["wait", "4", "task:2"], "waiting", "waiting on task:2");
    donna.json(&["wait", "5", "1"]);
    donna.json(&["snooze", "5", "2d"]);

    for (args, error) in [
        (["wait", "2", "2"], "can't wait on itself"),
        (["wait", "2", "9"], "task:9 does not exist"),
        (["wait", "1", "4"], "task:4 already waits on task:1"),
    ] {
        assert!(donna.text(&args, 1).1.contains(error), "{args:?}");
    }

    let expected = "Done 1  Buy paint  ENG-1\n\
                    Ready 2  Paint the gate  → TODAY, task:1 is done\n\
                    Ready 3  Oil the gate  → TODAY, ENG-1 is done\n\
                    Ready 5  Hang the sign  → SNOOZED, for 2 days\n";
    assert_eq!(donna.text(&["done", "1"], 0).0, expected);
    // Only the first time.
    assert_eq!(donna.json(&["done", "1"])["released"], serde_json::json!([]));
    assert_eq!(donna.json(&["show", "4"])["group"], "waiting");
    assert!(donna.text(&["wait", "4", "ENG-1"], 1).1.contains("task:1 is already done"));
    assert!(donna.text(&["wait", "1", "2"], 1).1.contains("task:1 is already done"));

    // A new title does not answer it, and a new deadline does.
    is(&["edit", "2", "--title", "Paint it"], "today", "task:1 is done");
    is(&["edit", "2", "--due", "30d"], "soon", "marked soon");
    assert!(donna.json(&["show", "2"])["waiting_on"].is_null());
    let released = donna.json(&["done", "2"])["released"].clone();
    assert_eq!((released.as_array().unwrap().len(), &released[0]["ref"]), (1, &"task:4".into()));
}

#[test]
fn a_reopened_task_continues_where_it_was() {
    let donna = Donna::new();
    let today = donna.json(&["add", "Paint the gate", "--today", "-p", "garden"]);
    donna.json(&["add", "Hang the sign", "--today"]);
    donna.json(&["add", "Oil the gate", "--soon"]);
    donna.json(&["add", "Lock the gate", "--soon"]);
    donna.json(&["start", "1"]);
    donna.json(&["wait", "3", "1"]);
    donna.json(&["wait", "4", "1"]);
    donna.json(&["done", "1"]);
    // This answers the end of the wait, so task 4 must not wait again.
    donna.json(&["start", "4"]);
    let error = donna.text(&["start", "1"], 1).1;
    assert!(error.contains("already done. To bring it back: donna reopen 1"), "{error}");

    let text = donna.text(&["reopen", "1"], 0).0;
    let expected = "Reopened 1  garden: Paint the gate  → TODAY\n\
                    Waiting 3  Oil the gate  → WAITING, task:1\n";
    assert_eq!(text, expected);
    let shown = donna.json(&["show", "1"]);
    assert_eq!(shown["done_at"], Value::Null);
    assert_eq!(shown["progress"], "in_progress");
    assert_eq!(shown["planned_for"], today["planned_for"]);
    assert_eq!(order(&donna, &["today"]), ["2:P1", "1:P2"]);
    assert!(donna.json(&["history"])["items"].as_array().unwrap().is_empty());
    assert_eq!(donna.json(&["show", "4"])["waiting_on"], Value::Null);

    // Again changes nothing.
    donna.json(&["rank", "1", "p1"]);
    let text = donna.text(&["reopen", "1"], 0).0;
    assert_eq!(text, "Already open 1  garden: Paint the gate  → TODAY\n");
    assert_eq!(order(&donna, &["today"]), ["1:P1", "2:P2"]);

    let released = donna.json(&["done", "1"])["released"].clone();
    assert_eq!(released.as_array().unwrap().len(), 1);
    assert_eq!(donna.json(&["reopen", "1"])["held"][0]["ref"], "task:3");
}

#[test]
fn reopening_keeps_a_wait_and_does_not_make_a_task_stale() {
    let donna = Donna::new();
    donna.json(&["add", "Call the printer", "--soon"]);
    donna.json(&["done", "1"]);
    set_attention(&donna, "last_touched = '2026-01-01T12:00:00Z'");
    donna.json(&["reopen", "1"]);
    check(&donna, &["show", "1"], "soon", "marked soon");

    donna.json(&["wait", "1", "Sam"]);
    donna.json(&["done", "1"]);
    donna.json(&["reopen", "1"]);
    check(&donna, &["show", "1"], "waiting", "waiting on Sam");

    donna.json(&["delete", "1"]);
    for id in ["1", "9"] {
        assert!(donna.text(&["reopen", id], 1).1.contains("does not exist"));
    }
}

#[test]
fn a_wait_that_nothing_ends_gives_a_warning() {
    let donna = Donna::new();
    for (title, link) in [("a", "ENG-1"), ("b", "ENG-2"), ("c", "ENG-2"), ("d", "ENG-4")] {
        donna.json(&["add", title, "--link", link]);
    }
    for (who, saved, warning) in [
        ("ENG-9", "ENG-9", "no other task links to ENG-9"),
        ("ENG-4", "ENG-4", "no other task links to ENG-4"),
        ("ENG-2", "ENG-2", "several open tasks link to ENG-2"),
        ("eng-2", "ENG-2", "donna wait 4 <number>"),
        ("eng-1", "ENG-1", ""),
        ("1", "task:1", ""),
        ("covid-19", "covid-19", ""),
        ("Sam", "Sam", ""),
    ] {
        // The JSON on stdout stays whole.
        let (stdout, stderr) = donna.text(&["wait", "4", who, "--json"], 0);
        let entry: Value = serde_json::from_str(&stdout).unwrap();
        assert_eq!(entry["waiting_on"], saved);
        assert!(stderr.contains(warning) && stderr.is_empty() == warning.is_empty(), "{stderr}");
    }
}

#[test]
fn a_deleted_task_is_gone_and_releases_what_waits_on_it() {
    let donna = Donna::new();
    let title = "Buy Sam's paint";
    donna.json(&["add", title, "--link", "ENG-1", "-p", "home", "--due", "2027-01-08", "--soon"]);
    for title in ["Paint the gate", "Oil the gate", "Plant the hedge"] {
        donna.json(&["add", title]);
    }
    donna.json(&["wait", "2", "1"]);
    donna.json(&["wait", "3", "ENG-1"]);

    let (stdout, stderr) = donna.text(&["delete", "1"], 0);
    let command = r"donna add -p home --due 2027-01-08 --soon --link=ENG-1 'Buy Sam'\''s paint'";
    let expected = format!(
        "Deleted 1  home: {title}  ENG-1\n\
         Ready 2  Paint the gate  → TODAY, task:1 was deleted\n\
         To add it again: {command}\n"
    );
    assert_eq!(stdout, expected);
    assert!(stderr.starts_with("donna: warning: task:3: no other task links to ENG-1"), "{stderr}");
    for args in [&["show", "1"], &["delete", "1"], &["done", "1"]] {
        assert!(donna.text(args, 1).1.contains("task:1 does not exist"), "{args:?}");
    }

    // The command works in a shell, and the number is not used again.
    let script = command.replacen("donna", "\"$0\"", 1) + " --json";
    let program = assert_cmd::cargo::cargo_bin("donna");
    let mut shell = Command::new("sh");
    shell.arg("-c").arg(script).arg(program).env("DONNA_HOME", donna.home.path());
    let output = shell.assert().success().get_output().clone();
    let added: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!((&added["ref"], &added["title"]), (&"task:5".into(), &title.into()));

    // A finished task can go too.
    donna.json(&["done", "4"]);
    let deleted = donna.json(&["delete", "4"]);
    assert_eq!((&deleted["ref"], &deleted["released"]), (&"task:4".into(), &serde_json::json!([])));
    assert_eq!(donna.json(&["export"])["tasks"].as_array().unwrap().len(), 3);
}

#[test]
fn an_import_does_not_reuse_the_number_of_a_deleted_task() {
    let old = Donna::new();
    old.json(&["add", "Paint the gate"]);
    old.json(&["add", "Buy paint"]);
    old.json(&["wait", "1", "2"]);
    old.json(&["delete", "2"]);
    let backup = old.text(&["export"], 0).0;

    let new = Donna::new();
    std::fs::write(new.home.path().join("backup.json"), backup).unwrap();
    new.json(&["import", "backup.json"]);
    assert_eq!(new.json(&["show", "1"])["reason"], "task:2 was deleted");
    assert_eq!(new.json(&["add", "Something else"])["ref"], "task:3");
}

#[test]
fn next_shows_or_sets_the_first_task() {
    let donna = Donna::new();
    let empty = "  Nothing is planned for today. To choose: donna plan\n";
    assert_eq!(donna.text(&["next"], 0).0, empty);
    assert_eq!(donna.json(&["next"]), Value::Null);

    std::fs::write(donna.home.path().join("tap.md"), "").unwrap();
    donna.json(&["add", "Fix the tap", "--today", "-p", "home", "--link", "tap.md"]);
    let text = donna.text(&["next"], 0).0;
    assert!(text.starts_with("  1.  P1  home: Fix the tap\n      "), "{text}");
    assert!(text.ends_with("/tap.md\n"), "{text}");

    donna.json(&["add", "Pay the rent", "--due", "2026-01-01"]);
    donna.json(&["add", "Oil the gate", "-p", "garden", "--link", "ENG-245"]);
    assert!(donna.text(&["next"], 0).0.ends_with("\n\n  1 more today, 1 overdue\n"));

    // It joins TODAY, which ends its snooze.
    donna.json(&["snooze", "3"]);
    let text = donna.text(&["next", "3"], 0).0;
    assert_eq!(text, "  3.  P1  garden: Oil the gate  ENG-245\n\n  2 more today, 1 overdue\n");
    assert_eq!(order(&donna, &["today"]), ["3:P1", "1:P2", "2:P3"]);
    assert_eq!(donna.json(&["show", "3"])["attention_at"], Value::Null);
    assert_eq!(donna.json(&["next", "-p", "home"])["ref"], "task:1");

    // One that is there already keeps its wait.
    donna.json(&["wait", "2", "Sam"]);
    let next = donna.json(&["next", "2"]);
    assert_eq!((&next["ref"], &next["waiting_on"]), (&"task:2".into(), &"Sam".into()));
    assert_eq!(next["planned_for"], Value::Null);
    assert_eq!(next["priority"], 1);

    for id in ["1", "2", "3"] {
        donna.json(&["done", id]);
    }
    assert!(donna.text(&["next"], 0).0.starts_with("  Nothing is left for today."));
    let text = donna.text(&["next", "-p", "garden"], 0).0;
    assert_eq!(text, "  Nothing is left for today in garden. To choose: donna plan -p garden\n");
    assert!(donna.text(&["next", "1"], 1).1.contains("donna reopen 1"));
    assert!(donna.text(&["next", "9"], 1).1.contains("does not exist"));
}

#[test]
fn find_prints_one_short_list() {
    let donna = Donna::new();
    std::fs::write(donna.home.path().join("latch.md"), "").unwrap();
    donna.json(&["add", "Paint the Gate", "--due", "30d", "-p", "garden", "--link", "ENG-245"]);
    donna.json(&["add", "Oil the gate hinges", "--today"]);
    donna.json(&["add", "Call the printer", "--link", "latch.md"]);
    donna.json(&["add", "Sell the old gate", "-p", "garden"]);
    donna.json(&["snooze", "2"]);
    donna.json(&["wait", "3", "Sam"]);
    donna.json(&["done", "4"]);

    let text = donna.text(&["find", "gate"], 0).0;
    let expected = "  1.  garden: Paint the Gate  ENG-245   LATER    due in 30 days\n  \
                    2.  Oil the gate hinges               SNOOZED  for 3 days\n\n  1 done\n";
    assert_eq!(text, expected);
    let all = donna.text(&["find", "gate", "--all"], 0).0;
    assert!(
        all.contains("\n  4.  garden: Sell the old gate") && all.contains("   DONE     20"),
        "{all}"
    );
    assert!(!all.contains("1 done"), "{all}");

    let refs = |args: &[&str]| -> Vec<String> {
        let found = donna.json(args);
        let items = found["items"].as_array().unwrap().iter();
        items.map(|item| item["ref"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!(refs(&["find", "hinge", "OIL"]), ["task:2"]);
    assert_eq!(refs(&["find", "hinge oil"]), ["task:2"]);
    assert_eq!(refs(&["find", "garden", "paint"]), ["task:1"]);
    assert_eq!(refs(&["find", "eng-245"]), ["task:1"]);
    assert_eq!(refs(&["find", "sam"]), ["task:3"]);
    assert_eq!(refs(&["find", "latch"]), ["task:3"]);
    assert_eq!(refs(&["find", "gate", "-p", "garden"]), ["task:1"]);
    assert_eq!(refs(&["find", "gate", "-p", "garden", "--all"]), ["task:1", "task:4"]);
    donna.json(&["wait", "3", "1"]);
    assert!(refs(&["find", "task"]).is_empty());

    assert_eq!(donna.text(&["find", "boat"], 0).0, "  Nothing matches.\n");
    assert_eq!(donna.text(&["find", "sell"], 0).0, "  Nothing open matches.\n\n  1 done\n");
    assert!(donna.text(&["find", " "], 1).1.contains("type a word"));
}

/// Moves the time that a task was finished back by whole days.
fn finish_days_ago(donna: &Donna, id: i64, days: i64) {
    let database = rusqlite::Connection::open(donna.home.path().join("donna.db")).unwrap();
    let sql = "UPDATE tasks SET done_at = strftime('%Y-%m-%dT%H:%M:%SZ', done_at, ?2)
               WHERE id = ?1";
    assert_eq!(database.execute(sql, (id, format!("-{days} days"))).unwrap(), 1);
}

#[test]
fn today_shows_what_was_finished_today() {
    let donna = Donna::new();
    donna.json(&["add", "Paint the gate", "--today", "-p", "garden"]);
    donna.json(&["add", "Buy paint", "-p", "home"]);
    donna.json(&["add", "Oil the gate"]);
    donna.json(&["add", "Hang the sign"]);
    assert!(!donna.text(&[], 0).0.contains("DONE"));

    donna.json(&["done", "2"]);
    donna.json(&["done", "3"]);
    finish_days_ago(&donna, 3, 1);
    let expected = "  TODAY  1\n\n  1.  P1  garden: Paint the gate\n\n\n  \
                    DONE  1\n\n  2.      home: Buy paint\n\n\n  1 new\n";
    assert_eq!(donna.text(&[], 0).0, expected);
    assert!(!donna.text(&["-p", "garden"], 0).0.contains("DONE"));
    let json = donna.json(&["today"]);
    assert_eq!(
        (&json["items"][0]["ref"], &json["done"][0]["ref"]),
        (&"task:1".into(), &"task:2".into())
    );
    assert_eq!(json["done"].as_array().unwrap().len(), 1);

    donna.json(&["done", "1"]);
    let text = donna.text(&[], 0).0;
    assert!(text.starts_with("  Nothing is left for today.\n\n  DONE  2\n"), "{text}");
}

#[test]
fn history_groups_finished_tasks_by_day() {
    let donna = Donna::new();
    assert_eq!(donna.text(&["history", "--all"], 0).0, "  Nothing is finished.\n");
    for (id, days) in [(1, 0), (2, 1), (3, 6), (4, 7)] {
        donna.json(&["add", &format!("Task {id}"), "-p", if id == 2 { "home" } else { "garden" }]);
        donna.json(&["done", &id.to_string()]);
        finish_days_ago(&donna, id, days);
    }
    donna.json(&["add", "Still open"]);

    let text = donna.text(&["history"], 0).0;
    let start = "  DONE TODAY  1\n\n  1.  garden: Task 1\n\n\n  \
                 DONE YESTERDAY  1\n\n  2.  home: Task 2\n\n\n  DONE ";
    assert!(text.starts_with(start), "{text}");
    assert!(text.ends_with("\n\n  3.  garden: Task 3\n\n\n  1 older\n"), "{text}");
    assert!(!text.contains("open"));

    let refs = |args: &[&str]| -> Vec<String> {
        let list = donna.json(args);
        let items = list["items"].as_array().unwrap().iter();
        items.map(|item| item["ref"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!(refs(&["history"]), ["task:1", "task:2", "task:3"]);
    assert_eq!(refs(&["history", "--all"]), ["task:1", "task:2", "task:3", "task:4"]);
    assert_eq!(refs(&["history", "-p", "home"]), ["task:2"]);
    finish_days_ago(&donna, 2, 20);
    let text = donna.text(&["history", "-p", "home"], 0).0;
    assert_eq!(text, "  Nothing was finished in the last 7 days in home.\n\n  1 older\n");
}

fn set_attention(donna: &Donna, assignment: &str) {
    let database = rusqlite::Connection::open(donna.home.path().join("donna.db")).unwrap();
    database.execute(&format!("UPDATE attention SET {assignment}"), []).unwrap();
}

#[test]
fn leftovers_stay_in_today_until_the_next_choice() {
    let donna = Donna::new();
    let today = donna.json(&["add", "Oil the gate", "--today"])["planned_for"].clone();
    assert!(today.is_string());
    let plan_for_january = || set_attention(&donna, "planned_for = '2026-01-01'");
    let is_left_over = |entry: Value| {
        assert_eq!(
            (&entry["group"], &entry["planned_for"]),
            (&"today".into(), &"2026-01-01".into())
        );
    };

    plan_for_january();
    is_left_over(donna.json(&["show", "1"]));
    is_left_over(donna.json(&["start", "1"]));
    is_left_over(donna.json(&["edit", "1", "--due", "30d"]));
    assert_eq!(donna.json(&["today", "1"])["planned_for"], today);

    for (args, group) in [
        (&["soon", "1"][..], "soon"),
        (&["later", "1"], "soon"), // It is started, so it can't be in LATER.
        (&["snooze", "1"], "snoozed"),
        (&["wait", "1", "Sam"], "waiting"),
    ] {
        donna.json(&["today", "1"]);
        plan_for_january();
        let entry = donna.json(args);
        assert_eq!((&entry["group"], &entry["planned_for"]), (&group.into(), &Value::Null));
    }
    check(&donna, &["today", "1"], "today", "planned for today");
    assert_eq!(donna.json(&["show", "1"])["waiting_on"], Value::Null);
}

#[test]
fn a_snooze_that_is_over_ends_with_the_next_decision() {
    let donna = Donna::new();
    donna.json(&["add", "Fix the gate"]);
    donna.json(&["snooze", "1", "tomorrow"]);
    set_attention(&donna, "attention_at = '2026-01-01'");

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
        "  TODAY  2",
        "",
        "  4.  P1  Today       due today",
        "  5.  P2  Late     ",
        "",
        "",
        "  SOON  1",
        "",
        "  3.      This week   due in 5 days",
        "",
        "",
        "  NEW  1",
        "",
        "  2.      Untriaged",
        "",
        "",
        "  1 later",
    ];
    assert_eq!(lines, expected);
    let all = donna.text(&["list", "--all"], 0).0;
    assert!(all.ends_with("  LATER  1\n\n  1.      Someday     due in 60 days\n"), "{all}");
    let today = donna.text(&["today"], 0).0;
    assert!(today.ends_with("days\n\n\n  1 soon · 1 new · 1 later\n"), "{today}");
    let items = donna.json(&["list"])["items"].clone();
    assert_eq!(items.as_array().unwrap().len(), 5);
    assert_eq!(items[4]["reason"], "due in 60 days");
}

#[test]
fn today_counts_the_rest_when_it_is_empty() {
    let donna = Donna::new();
    assert_eq!(donna.text(&[], 0).0, "  Nothing is planned for today.\n");
    donna.json(&["add", "Untriaged", "--link", "https://example.test/a"]);
    assert_eq!(donna.text(&[], 0).0, "  Nothing is planned for today.\n\n  1 new\n");
    assert!(!donna.text(&["list"], 0).0.contains("example.test"));
    assert!(donna.text(&["show", "1"], 0).0.contains("https://example.test/a"));
}

#[test]
fn commands_that_ask_refuse_to_run_without_a_terminal() {
    let donna = Donna::new();
    for name in ["triage", "plan", "ui"] {
        let error = donna.text(&[name], 1).1;
        assert!(error.contains(&format!("{name} needs a terminal")), "{error}");
        donna.text(&[name, "--json"], 2);
    }
}

#[test]
fn an_export_moves_everything_to_another_home() {
    let (old, new) = (Donna::new(), Donna::new());
    old.json(&["add", "Oil the gate", "--today", "--link", "ENG-245"]);
    old.json(&["add", "Paint the shed", "-p", "garden"]);
    old.json(&["snooze", "2", "3d"]);
    old.json(&["add", "Water the plants"]);
    old.json(&["done", "3"]);

    let (export, _) = old.text(&["export"], 0);
    let file = new.home.path().join("backup.json");
    std::fs::write(&file, &export).unwrap();
    assert_eq!(new.text(&["import", "backup.json"], 0).0, "Imported 3 tasks\n");
    let all = ["list", "--all"];
    assert_eq!(new.json(&all), old.json(&all));
    assert_eq!(new.json(&["show", "3"]), old.json(&["show", "3"]));

    let error = new.text(&["import", "backup.json"], 1).1;
    assert!(error.contains("needs an empty database") && error.contains("donna.db"), "{error}");
    assert_eq!(new.json(&all), old.json(&all));
    assert_eq!(new.json(&["add", "One more"])["ref"], "task:4");

    let piped = Donna::new();
    let output = piped.command(&["import", "-", "--json"]).write_stdin(export).assert().success();
    assert_eq!(output.get_output().stdout, b"{\"imported\":3}\n");
}

#[test]
fn a_bad_import_changes_nothing() {
    let donna = Donna::new();
    let good = include_str!("data/export-v2.json");
    let newer = good.replace("\"format\": 2", "\"format\": 99");
    for (text, expected) in
        [(&good[..good.len() / 2], "not a complete Donna export"), (&newer, "from a newer Donna")]
    {
        std::fs::write(donna.home.path().join("bad.json"), text).unwrap();
        let error = donna.text(&["import", "bad.json"], 1).1;
        assert!(error.contains("bad.json") && error.contains(expected), "{error}");
    }
    assert!(donna.text(&["import", "missing.json"], 1).1.contains("could not read missing.json"));
    assert_eq!(donna.text(&["list", "--all"], 0).0, "  Nothing is open.\n");
}

/// When this fails because the fields changed, raise the format, unless this release already did.
/// Then add a file for the new format, and keep the old one: Donna must always import it.
#[test]
fn an_export_has_the_documented_fields() {
    let donna = Donna::new();
    let original = include_str!("data/export-v3.json");
    donna.command(&["import", "-"]).write_stdin(original).assert().success();
    let mut exported = donna.json(&["export"]);
    let mut original: Value = serde_json::from_str(original).unwrap();
    for field in ["donna_version", "exported_at"] {
        assert!(exported[field].is_string());
        exported[field] = Value::Null;
        original[field] = Value::Null;
    }
    assert_eq!(exported, original);
}

#[test]
fn a_backup_from_the_first_format_still_works() {
    let donna = Donna::new();
    let original = include_str!("data/export-v1.json");
    donna.command(&["import", "-"]).write_stdin(original).assert().success();
    let exported = donna.json(&["export"]);
    let mut original: Value = serde_json::from_str(original).unwrap();
    for task in original["tasks"].as_array_mut().unwrap() {
        task["doc"] = Value::Null;
    }
    assert_eq!(exported["tasks"], original["tasks"]);
    assert_eq!(exported["attention"][0]["project"], Value::Null);
}

#[test]
fn a_project_limits_a_list() {
    let donna = Donna::new();
    donna.json(&["add", "Oil the gate", "--today", "-p", "Garden"]);
    donna.json(&["add", "Paint the shed", "--project", "garden", "--soon"]);
    let plain = donna.json(&["add", "Reminder: call Sam", "--today"]);
    assert_eq!((&plain["title"], &plain["project"]), (&"Reminder: call Sam".into(), &Value::Null));
    donna.json(&["add", "Iron the cloth", "-p", "home"]);

    let expected = "  Project  garden\n\n  TODAY  1\n\n  1.  P1  Oil the gate\n\n\n  1 soon\n";
    for args in [&["-p", "garden"][..], &["today", "-p", "GARDEN"], &["-p", "garden", "today"]] {
        assert_eq!(donna.text(args, 0).0, expected, "{args:?}");
    }
    assert!(donna.text(&[], 0).0.contains("  1.  P1  garden: Oil the gate\n"));
    let list = donna.json(&["list", "-p", "garden"]);
    assert_eq!(list["items"].as_array().unwrap().len(), 2);
    assert_eq!(donna.json(&["-p", "garden", "list"]), list);

    let empty = donna.text(&["-p", "home"], 0).0;
    assert_eq!(empty, "  Nothing is planned for today in home.\n\n  1 new\n");
    donna.json(&["done", "4"]);
    assert_eq!(donna.text(&["list", "-p", "home"], 0).0, "  Nothing is open in home.\n");
    for args in [&["-p", "gadren"][..], &["list", "-p", "gadren", "--json"]] {
        let error = donna.text(args, 1).1;
        assert!(error.contains("no project gadren. The open ones are garden."), "{error}");
    }
}

#[test]
fn filing_an_item_is_not_a_decision() {
    let donna = Donna::new();
    donna.json(&["add", "Oil the gate", "--soon"]);
    set_attention(&donna, "last_touched = '2026-01-01T12:00:00Z'");
    let filed = donna.json(&["edit", "1", "-p", "garden"]);
    assert_eq!((&filed["group"], &filed["project"]), (&"stale".into(), &"garden".into()));
    set_attention(&donna, "attention_at = '2026-01-01'");
    check(&donna, &["edit", "1", "--no-project"], "today", "back from a snooze");
    assert_eq!(donna.json(&["show", "1"])["project"], Value::Null);

    // With a deadline beside it, the item is touched as usual.
    check(&donna, &["edit", "1", "-p", "home", "--due", "30d"], "soon", "marked soon");
    assert_eq!(donna.json(&["show", "1"])["project"], "home");
}

#[test]
fn a_title_and_a_link_can_change() {
    let donna = Donna::new();
    std::fs::create_dir(donna.home.path().join("plans")).unwrap();
    std::fs::create_dir(donna.home.path().join("ENG-245")).unwrap();
    donna.json(&["add", "Oil the gate", "--link", "old.md"]);
    // Stale, so a touch would show.
    set_attention(&donna, "urgency = 'soon', last_touched = '2026-01-05T12:00:00Z'");
    let before = donna.json(&["show", "1"]);
    assert_eq!(before["group"], "stale");

    let changed = donna.json(&["edit", "1", "--title", " Paint\nthe gate ", "--link", "plans"]);
    assert_eq!(changed["title"], "Paint the gate");
    let link = changed["link"].as_str().unwrap();
    assert!(link.starts_with('/') && link.ends_with("/plans"), "{link}");
    assert_eq!(changed["last_touched"], before["last_touched"]);
    assert_eq!(changed["group"], "stale");
    assert_eq!(donna.json(&["show", "1"]), changed);

    // A row ID is not the folder with the same name.
    assert_eq!(donna.json(&["edit", "1", "--link", "ENG-245"])["link"], "ENG-245");
    for args in [&["edit", "1", "--title", " "][..], &["edit", "1", "--no-due", "--link", " "]] {
        donna.text(args, 1);
    }
    let cleared = donna.json(&["edit", "1", "--no-link", "--no-due"]);
    assert!(cleared["link"].is_null());
    assert_eq!((&cleared["title"], &cleared["group"]), (&changed["title"], &"soon".into()));

    donna.json(&["done", "1"]);
    assert!(donna.text(&["edit", "1", "--title", "Late"], 1).1.contains("already done"));
}

#[test]
fn projects_are_counted_by_name() {
    let donna = Donna::new();
    assert_eq!(donna.text(&["projects"], 0).0, "  No open task has a project.\n");
    donna.json(&["add", "Learn to juggle"]);
    let none = "  No open task has a project.\n\n  1 open with no project\n";
    assert_eq!(donna.text(&["projects"], 0).0, none);

    donna.json(&["add", "Iron the cloth", "-p", "home", "--today"]);
    donna.json(&["add", "Oil the gate", "-p", "garden"]);
    donna.json(&["add", "Paint the shed", "-p", "garden", "--due", "today"]);
    donna.json(&["add", "Mend the kite", "-p", "crafts"]);
    donna.json(&["snooze", "3"]);
    donna.json(&["done", "5"]);

    let expected = "  garden   2 open   1 today\n  home     1 open   1 today\n\n  \
                    1 open with no project\n";
    assert_eq!(donna.text(&["projects"], 0).0, expected);
    let all = donna.text(&["projects", "--all"], 0).0;
    assert!(all.starts_with("  crafts   0 open\n  garden   2 open"), "{all}");
    let json = donna.json(&["projects"]);
    assert_eq!(json["no_project"], 1);
    let garden = serde_json::json!({ "project": "garden", "open": 2, "today": 1 });
    assert_eq!(json["projects"][0], garden);
}

/// The refs and numbers of a list, such as `3:P1`.
fn order(donna: &Donna, args: &[&str]) -> Vec<String> {
    let list = donna.json(args);
    let items = list["items"].as_array().unwrap().iter();
    let label = |item: &Value| {
        let id = item["ref"].as_str().unwrap().strip_prefix("task:").unwrap().to_owned();
        item["priority"].as_u64().map_or(id.clone(), |number| format!("{id}:P{number}"))
    };
    items.map(label).collect()
}

#[test]
fn moving_an_item_changes_one_shared_order() {
    let donna = Donna::new();
    for (title, project) in [("a", "garden"), ("b", "home"), ("c", "garden"), ("d", "garden")] {
        donna.json(&["add", title, "-p", project, "--today"]);
    }
    donna.json(&["soon", "3"]);
    let garden = ["list", "-p", "garden"];
    assert_eq!(order(&donna, &["today"]), ["1:P1", "2:P2", "4:P3"]);
    assert_eq!(order(&donna, &garden), ["1:P1", "3:P2", "4:P3"]);
    assert_eq!(order(&donna, &["today", "-p", "garden"]), ["1:P1", "4:P3"]);

    assert_eq!(order(&donna, &["rank", "4", "p1"]), ["4:P1", "1:P2", "2:P3"]);
    assert_eq!(order(&donna, &garden), ["4:P1", "1:P2", "3:P3"]);
    assert_eq!(order(&donna, &["rank", "4", "P2"]), ["1:P1", "4:P2", "2:P3"]);
    assert_eq!(order(&donna, &["rank", "4", "p2"]), ["1:P1", "4:P2", "2:P3"]);
    assert_eq!(order(&donna, &["rank", "1", "p99"]), ["4:P1", "2:P2", "1:P3"]);
    let moved = order(&donna, &["rank", "3", "p1", "-p", "garden"]);
    assert_eq!(moved, ["3:P1", "4:P2", "1:P3"]);
    assert_eq!(order(&donna, &["-p", "garden", "rank", "3", "p3"]), ["4:P1", "1:P2", "3:P3"]);
    assert_eq!(order(&donna, &["today"]), ["4:P1", "2:P2", "1:P3"]);

    // It keeps its place when it joins TODAY, and a new deadline moves nothing.
    donna.json(&["rank", "3", "p1", "-p", "garden"]);
    donna.json(&["today", "3"]);
    donna.json(&["edit", "1", "--due", "2026-01-01"]);
    assert_eq!(order(&donna, &["today"]), ["3:P1", "4:P2", "2:P3", "1:P4"]);
    donna.json(&["done", "3"]);
    assert_eq!(order(&donna, &["today"]), ["4:P1", "2:P2", "1:P3"]);
    donna.json(&["add", "e", "--today", "--due", "2026-01-01"]);
    assert_eq!(order(&donna, &["today"]), ["4:P1", "2:P2", "1:P3", "5:P4"]);
}

#[test]
fn items_that_cannot_be_worked_on_lose_their_number_but_not_their_place() {
    let donna = Donna::new();
    for title in ["a", "b", "c", "d"] {
        donna.json(&["add", title, "-p", "garden"]);
    }
    donna.json(&["wait", "1", "Sam"]);
    donna.json(&["snooze", "2"]);
    assert_eq!(order(&donna, &["list", "-p", "garden"]), ["3:P1", "4:P2", "1"]);
    assert_eq!(order(&donna, &["list", "-p", "garden", "--all"]), ["3:P1", "4:P2", "1", "2"]);
    for (args, expected) in [
        (&["rank", "3", "p1"][..], "donna today 3"),
        (&["rank", "1", "p1", "-p", "garden"], "while it is waiting on Sam"),
        (&["rank", "2", "p1", "-p", "garden"], "donna start 2"),
        (&["rank", "9", "p1"], "does not exist"),
        (&["done", "p1"], "Use the number at the start of the row"),
    ] {
        let code = if args[0] == "done" { 2 } else { 1 };
        let error = donna.text(args, code).1;
        assert!(error.contains(expected), "{args:?}: {error}");
    }
    donna.json(&["add", "e", "-p", "home"]);
    let error = donna.text(&["rank", "5", "p1", "-p", "garden"], 1).1;
    assert!(error.contains("donna edit 5 -p garden"), "{error}");

    donna.json(&["start", "1"]);
    donna.json(&["start", "2"]);
    assert_eq!(order(&donna, &["list", "-p", "garden"]), ["1:P1", "2:P2", "3:P3", "4:P4"]);
}

#[test]
fn moving_an_item_does_not_touch_it() {
    let donna = Donna::new();
    donna.json(&["add", "a", "-p", "garden", "--soon"]);
    donna.json(&["add", "b", "-p", "garden"]);
    set_attention(&donna, "last_touched = '2026-01-01T12:00:00Z'");
    donna.json(&["rank", "1", "p2", "-p", "garden"]);
    assert_eq!(donna.json(&["show", "1"])["group"], "stale");
}

/// Adds a task for each title, from `task:1`.
fn add_all(donna: &Donna, titles: &[&str]) {
    for title in titles {
        donna.json(&["add", title]);
    }
}

fn refs(items: &Value) -> Vec<&str> {
    items.as_array().unwrap().iter().map(|item| item["ref"].as_str().unwrap()).collect()
}

#[test]
fn several_tasks_change_together_or_not_at_all() {
    let donna = Donna::new();
    add_all(&donna, &["Paint the gate", "Oil the gate", "Buy milk", "Sort photos"]);
    let before = donna.json(&["export"])["attention"].clone();

    for args in [
        &["done", "1", "2", "9"][..],
        &["soon", "1", "9"],
        &["reopen", "1", "9"],
        &["edit", "1", "9", "--due", "3d"],
        &["delete", "1", "2", "9"],
    ] {
        let (stdout, stderr) = donna.text(args, 1);
        assert_eq!(stdout, "", "{args:?}");
        assert_eq!(stderr, "donna: task:9 does not exist\nNothing was changed.\n", "{args:?}");
    }
    // One task has no more to say.
    assert_eq!(donna.text(&["done", "9"], 1).1, "donna: task:9 does not exist\n");
    assert_eq!(donna.json(&["export"])["attention"], before);

    assert_eq!(
        donna.text(&["soon", "2", "1", "2"], 0).0,
        "Set 2  Oil the gate  → SOON\nSet 1  Paint the gate  → SOON\n"
    );
    donna.text(&["edit", "1", "2", "-p", "garden", "--due", "30d"], 0);
    assert_eq!(donna.json(&["list", "-p", "garden"])["items"].as_array().unwrap().len(), 2);
    assert_eq!(donna.text(&["start", "1", "2"], 0).0.matches("Started").count(), 2);
    assert_eq!(donna.text(&["done", "3", "4"], 0).0, "Done 3  Buy milk\nDone 4  Sort photos\n");
    assert_eq!(
        donna.text(&["done", "3", "1"], 0).0,
        "Already done 3  Buy milk\nDone 1  garden: Paint the gate\n"
    );
    let error = donna.text(&["start", "2", "3"], 1).1;
    assert!(error.contains("task:3 is already done"), "{error}");

    let text = donna.text(&["delete", "2", "3"], 0).0;
    assert!(text.starts_with("Deleted 2  garden: Oil the gate\nDeleted 3  Buy milk\n"), "{text}");
    assert_eq!(text.matches("To add it again").count(), 1, "{text}");
}

#[test]
fn waits_are_compared_once_for_all_the_tasks() {
    let donna = Donna::new();
    add_all(&donna, &["Buy paint", "Paint the gate", "Hang the sign"]);
    donna.json(&["wait", "2", "1"]);
    donna.json(&["wait", "3", "2"]);
    // Task 2 waited on task 1, but it is finished too.
    let expected = "Done 1  Buy paint\nDone 2  Paint the gate\n\
                    Ready 3  Hang the sign  → TODAY, task:2 is done\n";
    assert_eq!(donna.text(&["done", "1", "2"], 0).0, expected);
    let text = donna.text(&["reopen", "2", "1"], 0).0;
    let expected = "Reopened 2  Paint the gate  → WAITING, task:1\n\
                    Reopened 1  Buy paint  → NEW\n\
                    Waiting 3  Hang the sign  → WAITING, task:2\n";
    assert_eq!(text, expected);
    let deleted = donna.json(&["delete", "1", "2"]);
    assert_eq!(refs(&deleted["items"]), ["task:1", "task:2"]);
    assert_eq!(refs(&deleted["released"]), ["task:3"]);
}

#[test]
fn a_command_reads_the_output_of_another() {
    let donna = Donna::new();
    add_all(&donna, &["Paint the gate", "Oil the gate", "Buy 3. milk", "Sort photos"]);
    donna.text(&["edit", "1", "2", "-p", "garden"], 0);
    donna.text(&["today", "2", "3"], 0);
    donna.text(&["done", "4"], 0);
    for (source, expected) in [
        (&["find", "gate"][..], &["task:2", "task:1"][..]),
        (&["list"], &["task:2", "task:3", "task:1"]),
        (&["list", "-p", "garden"], &["task:1", "task:2"]),
        (&["next"], &["task:2"]),
    ] {
        let rows = donna.text(source, 0).0;
        let (stdout, _) = donna.pipe(&rows, &["edit", "-", "--no-due", "--json"], 0);
        let edited: Value = serde_json::from_str(&stdout).unwrap();
        assert_eq!(refs(&edited["items"]), expected, "{rows}");
    }
    // `history` has the finished task, and `today` has it too, below the open ones.
    let rows = donna.text(&["history"], 0).0;
    assert!(donna.pipe(&rows, &["done", "-"], 0).0.starts_with("Already done 4"));
    let rows = donna.text(&[], 0).0;
    assert_eq!(donna.pipe(&rows, &["done", "-"], 0).0.lines().count(), 3, "{rows}");

    let (_, stderr) = donna.pipe("  Nothing matches.\n", &["reopen", "-"], 1);
    assert_eq!(stderr, "donna: no task in the input\n");
    let (_, stderr) = donna.pipe("", &["soon", "-"], 1);
    assert_eq!(stderr, "donna: no task in the input\n");
    let text = donna.pipe("task:2\n3\n", &["reopen", "-"], 0).0;
    assert_eq!(text.matches("Reopened").count(), 2, "{text}");
    let text = donna.pipe("2\n3\n", &["snooze", "-", "3d"], 0).0;
    assert_eq!(text.matches("→ SNOOZED, for 3 days").count(), 2, "{text}");
    let text = donna.pipe("2\n3\n", &["wait", "-", "1"], 0).0;
    assert_eq!(text.matches("Waiting").count(), 2, "{text}");
}

#[test]
fn each_line_of_a_pipe_becomes_a_task() {
    let donna = Donna::new();
    let args = ["add", "-", "--soon", "-p", "home", "--link", "ENG-1", "--due", "30d"];
    let text = donna.pipe("Buy milk\n\n - Call Sam\r\n", &args, 0).0;
    let expected = "Added 1  home: Buy milk  ENG-1  → SOON\n\
                    Added 2  home: - Call Sam  ENG-1  → SOON\n";
    assert_eq!(text, expected);
    let (one, two) = (donna.json(&["show", "1"]), donna.json(&["show", "2"]));
    assert!(one["due"].is_string());
    assert_eq!((&one["due"], &two["title"]), (&two["due"], &"- Call Sam".into()));

    let added = donna.pipe("Buy milk\n", &["add", "-", "--json"], 0).0;
    let added: Value = serde_json::from_str(&added).unwrap();
    assert_eq!(refs(&added["items"]), ["task:3"]);
    // Without the `-`, a pipe is not read.
    let one = donna.pipe("Not this\n", &["add", "Buy eggs", "--json"], 0).0;
    assert_eq!(serde_json::from_str::<Value>(&one).unwrap()["title"], "Buy eggs");

    // The tasks keep the order of the lines, below the older ones.
    donna.pipe("c\na\nb\n", &["add", "-", "--today"], 0);
    assert_eq!(order(&donna, &["today"]), ["5:P1", "6:P2", "7:P3"]);

    let before = donna.json(&["export"])["tasks"].clone();
    for input in ["", "\n  \n"] {
        assert_eq!(donna.pipe(input, &["add", "-"], 1).1, "donna: no title in the input\n");
    }
    donna.pipe("a\nb\n", &["add", "-", "--link", " "], 1);
    assert_eq!(donna.json(&["export"])["tasks"], before);
}

#[test]
fn the_shape_of_the_json_follows_what_was_typed() {
    let donna = Donna::new();
    add_all(&donna, &["a", "b", "c"]);
    let one = donna.json(&["done", "1"]);
    assert_eq!((&one["ref"], &one["released"]), (&"task:1".into(), &serde_json::json!([])));
    assert!(one.get("items").is_none());
    assert_eq!(refs(&donna.json(&["done", "2", "3"])["items"]), ["task:2", "task:3"]);
    // One task in a pipe still gives a list.
    for (args, field) in [
        (&["reopen", "-"][..], Some("held")),
        (&["soon", "-"], None),
        (&["done", "-"], Some("released")),
    ] {
        let args = [args, &["--json"]].concat();
        let result: Value = serde_json::from_str(&donna.pipe("1\n", &args, 0).0).unwrap();
        assert_eq!(refs(&result["items"]), ["task:1"], "{args:?}");
        assert!(field.is_none_or(|field| result[field].is_array()), "{args:?}");
        assert!(result["items"][0].get("released").is_none(), "{args:?}");
    }
}

/// Runs a command with only these clipboard programs, so the tests never change the real
/// clipboard. `desktop` has the variables that say which desktop is running.
#[cfg(target_os = "linux")]
fn with_clipboard(
    donna: &Donna,
    programs: &[(&str, &str)],
    desktop: &[&str],
    args: &[&str],
    code: i32,
) -> (String, String) {
    use std::os::unix::fs::PermissionsExt;
    let bin = tempfile::tempdir().unwrap();
    for (name, script) in programs {
        let program = bin.path().join(name);
        std::fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut command = donna.command(args);
    command.env("PATH", bin.path()).env_remove("WAYLAND_DISPLAY").env_remove("DISPLAY");
    command.envs(desktop.iter().map(|name| (name, "test")));
    let output = command.assert().code(code).get_output().clone();
    (String::from_utf8(output.stdout).unwrap(), String::from_utf8(output.stderr).unwrap())
}

#[cfg(target_os = "linux")]
#[test]
fn copy_puts_the_whole_link_on_the_clipboard() {
    let donna = Donna::new();
    std::fs::write(donna.home.path().join("my plan.md"), "").unwrap();
    donna.json(&["add", "Build a kite", "--link", "my plan.md"]);
    donna.json(&["add", "Buy milk"]);
    donna.json(&["add", "Fix it", "--link", "ENG-245"]);
    donna.json(&["done", "3"]);
    let path = donna.json(&["show", "1"])["link"].as_str().unwrap().to_owned();
    assert!(path.starts_with('/') && path.ends_with("/my plan.md"), "{path}");

    let copied = donna.home.path().join("copied");
    let script = format!("/bin/cat > '{}'", copied.display());
    let run = |args: &[&str], code: i32| {
        with_clipboard(&donna, &[("wl-copy", &script)], &["WAYLAND_DISPLAY"], args, code)
    };
    assert_eq!(run(&["copy", "1"], 0).0, format!("Copied {path}\n"));
    // No quotes and no line break.
    assert_eq!(std::fs::read_to_string(&copied).unwrap(), path);
    let json: Value = serde_json::from_str(&run(&["copy", "3", "--json"], 0).0).unwrap();
    assert_eq!(json, serde_json::json!({ "copied": "ENG-245" }));
    assert_eq!(std::fs::read_to_string(&copied).unwrap(), "ENG-245");
    let error = run(&["copy", "2"], 1).1;
    assert!(error.contains("task:2 has no link to copy. To add one: donna edit 2"), "{error}");
}

#[cfg(target_os = "linux")]
#[test]
fn copy_finds_the_plan_with_the_next_step() {
    let donna = Donna::new();
    let home = donna.home.path().canonicalize().unwrap();
    std::fs::create_dir_all(home.join("plans/shed")).unwrap();
    let path = |name: &str| home.join("plans").join(name).to_str().unwrap().to_owned();
    let write = |name: &str, status: &str| {
        std::fs::write(path(name), format!("# Shed\n\n**Status**: {status}\n")).unwrap();
    };
    write("shed/a-pr2.md", "Not started.");
    write("shed/b-pr1.md", "Done.");
    write("kite.md", "Done.");
    donna.json(&["source", "add", "folder", "plans"]);
    donna.json(&["add", "Paint the shed", "--link", "plans/shed"]);
    let copied = |item: &str| {
        let programs = [("wl-copy", "/bin/cat > /dev/null")];
        let args = ["copy", item, "--json"];
        let text = with_clipboard(&donna, &programs, &["WAYLAND_DISPLAY"], &args, 0).0;
        serde_json::from_str::<Value>(&text).unwrap()["copied"].as_str().unwrap().to_owned()
    };
    assert_eq!(copied("doc:1"), path("kite.md"));
    assert_eq!((copied("1"), copied("doc:2")), (path("shed/a-pr2.md"), path("shed/a-pr2.md")));
    // With no next step, it is the folder, or the only file in it.
    write("shed/a-pr2.md", "Done.");
    assert_eq!(copied("1"), path("shed"));
    std::fs::remove_file(path("shed/b-pr1.md")).unwrap();
    assert_eq!(copied("1"), path("shed/a-pr2.md"));
    // A finished doc has its files until they are gone.
    donna.json(&["done", "1"]);
    assert_eq!(copied("1"), path("shed/a-pr2.md"));
    std::fs::remove_dir_all(path("shed")).unwrap();
    assert_eq!(copied("1"), path("shed"));
}

#[cfg(target_os = "linux")]
#[test]
fn copy_uses_the_clipboard_program_of_the_desktop() {
    let donna = Donna::new();
    donna.json(&["add", "Fix it", "--link", "ENG-245"]);
    let copied = donna.home.path().join("copied");
    // It must read its input, or Donna can find the pipe closed.
    let named =
        |name: &str| format!("/bin/cat > /dev/null; echo \"{name} $*\" > '{}'", copied.display());
    let (wl_copy, xclip, xsel) = (named("wl-copy"), named("xclip"), named("xsel"));
    let all = [("wl-copy", &*wl_copy), ("xclip", &*xclip), ("xsel", &*xsel)];
    let broken = [("wl-copy", "exit 3"), ("xclip", &*xclip)];
    let (wayland, x11) = ("WAYLAND_DISPLAY", "DISPLAY");
    for (programs, desktop, expected) in [
        (&all[..], &[wayland, x11][..], "wl-copy --type text/plain\n"),
        (&all, &[x11], "xclip -selection clipboard\n"),
        (&all[2..], &[x11], "xsel --clipboard --input\n"),
        // The one that fits best is missing, or fails.
        (&all[1..], &[wayland, x11], "xclip -selection clipboard\n"),
        (&broken, &[wayland, x11], "xclip -selection clipboard\n"),
    ] {
        with_clipboard(&donna, programs, desktop, &["copy", "1"], 0);
        assert_eq!(std::fs::read_to_string(&copied).unwrap(), expected);
    }

    // The link is still printed, so it can be selected by hand.
    for (programs, desktop, expected) in [
        (&[][..], &[wayland, x11][..], "Install wl-clipboard (Wayland) or xclip (X11)."),
        (&broken[..1], &[wayland, x11], "wl-copy could not copy to the clipboard (exit status: 3)"),
        (&all, &[], "no desktop session"),
    ] {
        let (text, error) = with_clipboard(&donna, programs, desktop, &["copy", "1"], 1);
        assert_eq!(text, "ENG-245\n");
        assert!(error.starts_with("donna: ") && error.contains(expected), "{error}");
        assert_eq!(with_clipboard(&donna, programs, desktop, &["copy", "1", "--json"], 1).0, "");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_clipboard_program_that_stops_early_is_an_error() {
    let donna = Donna::new();
    // More than a pipe holds, so the write always fails.
    let link = "a".repeat(100_000);
    donna.json(&["add", "Fix it", "--link", &link]);
    let programs = [("wl-copy", "exit 0")];
    let (text, error) = with_clipboard(&donna, &programs, &["WAYLAND_DISPLAY"], &["copy", "1"], 1);
    assert_eq!(text, format!("{link}\n"));
    assert!(error.contains("wl-copy stopped before it had the whole text"), "{error}");
}

#[cfg(unix)]
#[test]
fn a_file_has_one_link_however_it_was_typed() {
    let donna = Donna::new();
    let home = donna.home.path().canonicalize().unwrap();
    std::fs::create_dir(home.join("plans")).unwrap();
    std::fs::write(home.join("plans/a.md"), "").unwrap();
    std::os::unix::fs::symlink(home.join("plans"), home.join("alias")).unwrap();
    let in_home = |args: &[&str]| {
        let output = donna.command(args).env("HOME", &home).assert().success().get_output().clone();
        String::from_utf8(output.stdout).unwrap()
    };
    let link =
        |text: &str| -> Value { serde_json::from_str::<Value>(text).unwrap()["link"].clone() };
    donna.json(&["add", "Build a kite"]);
    let file = home.join("plans/a.md").display().to_string();
    for typed in ["plans/a.md", "plans/../plans/a.md", "alias/a.md", "~/plans/a.md", &file] {
        let edited = link(&in_home(&["edit", "1", "--link", typed, "--json"]));
        assert_eq!(edited, file.as_str(), "{typed}");
    }
    // Text has the short form, and JSON has the whole path.
    assert!(in_home(&["show", "1"]).contains("Link     ~/plans/a.md\n"));
    assert_eq!(link(&in_home(&["show", "1", "--json"])), file.as_str());
    let folder = link(&in_home(&["edit", "1", "--link", "plans/", "--json"]));
    assert_eq!(folder, home.join("plans").to_str().unwrap());

    // An older version could save these. Only whole paths change.
    let mut backup = donna.json(&["export"]);
    for (saved, expected) in [
        (home.join("alias/a.md").to_str().unwrap(), file.as_str()),
        ("~/plans/", home.join("plans").to_str().unwrap()),
        // There is a folder with this name here, but that is a coincidence.
        ("plans", "plans"),
        ("./plans", "./plans"),
        ("ENG-245", "ENG-245"),
    ] {
        backup["tasks"][0]["link"] = saved.into();
        let new = Donna::new();
        let mut import = new.command(&["import", "-"]);
        import.env("HOME", &home).current_dir(&home).write_stdin(backup.to_string());
        import.assert().success();
        assert_eq!(new.json(&["show", "1"])["link"], expected, "{saved}");
    }
}

#[test]
fn sources_are_listed_added_and_removed() {
    let donna = Donna::new();
    let empty = donna.text(&["source", "list"], 0).0;
    assert!(
        empty.contains("no sources yet") && empty.contains("donna source add folder"),
        "{empty}"
    );
    let home = donna.home.path().canonicalize().unwrap();
    std::fs::create_dir_all(home.join("plans/inner")).unwrap();
    std::fs::create_dir(home.join("work")).unwrap();

    let path = home.join("plans");
    let (text, _) = donna.text(&["source", "add", "folder", "plans/"], 0);
    assert_eq!(text, format!("Added {}\n", path.display()));
    let work = donna.json(&["source", "add", "folder", "work"]);
    let expected = serde_json::json!({ "name": "work", "path": home.join("work"), "exists": true });
    assert_eq!(work, expected);
    let error = donna.text(&["source", "add", "folder", "plans/inner"], 1).1;
    assert!(error.contains("is inside") && error.starts_with("donna: "), "{error}");
    donna.text(&["source", "add", "folder", "nowhere"], 1);

    std::fs::remove_dir(home.join("work")).unwrap();
    let list = donna.text(&["source", "list"], 0).0;
    let rows: Vec<_> = list.lines().collect();
    assert!(rows[0].starts_with("  plans   ") && !rows[0].contains("missing"), "{list}");
    assert!(rows[1].starts_with("  work    ") && rows[1].ends_with("   missing"), "{list}");

    assert_eq!(donna.json(&["source", "remove", "work"])["name"], "work");
    assert!(donna.text(&["source", "remove", "work"], 1).1.contains("donna source list"));
    let folders = donna.json(&["source", "list"])["folders"].clone();
    assert_eq!(folders.as_array().unwrap().len(), 1);
    for args in [&["source"][..], &["source", "add"], &["-p", "home", "source", "list"]] {
        donna.text(args, 2);
    }

    // It only needs the list. A mistake in it names the file.
    assert!(!home.join("donna.db").exists());
    std::fs::write(home.join("sources.toml"), "[[folder]]\npath = 'plans'\n").unwrap();
    let error = donna.text(&["source", "list"], 1).1;
    assert!(
        error.contains("sources.toml has a mistake") && error.contains("must start"),
        "{error}"
    );
}

#[test]
fn plans_in_a_source_are_items() {
    let donna = Donna::new();
    let home = donna.home.path().canonicalize().unwrap();
    let plan = "# Build a kite\n\n**Status**: Not started.\n";
    std::fs::create_dir_all(home.join("plans/shed")).unwrap();
    std::fs::write(home.join("plans/kite.md"), plan).unwrap();
    std::fs::write(home.join("plans/shed/one.md"), "# Paint the shed\n**Status:** Done.\n")
        .unwrap();
    std::fs::write(home.join("plans/note.md"), "# A note\n").unwrap();
    std::fs::write(home.join("plans/shed/colors.txt"), "").unwrap();
    donna.json(&["add", "Buy milk", "--link", "plans/shed/colors.txt"]);
    donna.json(&["source", "add", "folder", "plans"]);

    let list = donna.text(&["list"], 0).0;
    assert!(list.contains("doc:1.  Build a kite ↗") && list.contains("doc:2.  Paint the shed ↗"));
    assert!(list.contains("     1.  Buy milk") && !list.contains("A note"), "{list}");
    let doc = donna.json(&["show", "doc:1"]);
    assert_eq!((&doc["ref"], &doc["group"]), (&"doc:1".into(), &"new".into()));
    assert_eq!(doc["link"], home.join("plans/kite.md").to_str().unwrap());

    // The commands work on it, and it keeps its answers when the file moves.
    donna.json(&["edit", "doc:1", "--due", "2099-01-31", "-p", "crafts"]);
    donna.json(&["wait", "1", "doc:1"]);
    donna.json(&["today", "doc:2"]);
    assert_eq!(donna.json(&["next"])["ref"], "doc:2");
    std::fs::rename(home.join("plans/kite.md"), home.join("plans/kite-2.md")).unwrap();
    std::fs::rename(home.join("plans/shed"), home.join("plans/hut")).unwrap();
    let doc = donna.json(&["show", "doc:1"]);
    assert_eq!((&doc["due"], &doc["project"]), (&"2099-01-31".into(), &"crafts".into()));
    assert_eq!(doc["link"], home.join("plans/kite-2.md").to_str().unwrap());
    let link = donna.json(&["show", "1"])["link"].clone();
    assert_eq!(link, home.join("plans/hut/colors.txt").to_str().unwrap());

    for (args, expected) in [
        (&["edit", "doc:1", "--title", "x"][..], "come from its file"),
        (&["edit", "doc:1", "--no-link"], "come from its file"),
        (&["delete", "doc:1"], "donna done doc:1"),
        (&["show", "doc:9"], "doc:9 does not exist"),
        (&["wait", "doc:1", "1"], "task:1 already waits on doc:1"),
    ] {
        let error = donna.text(args, 1).1;
        assert!(error.contains(expected), "{args:?}: {error}");
    }

    // Finished work releases what waited on it. The file stays.
    let done = donna.json(&["done", "doc:1"]);
    assert_eq!(done["released"][0]["reason"], "doc:1 is done");
    assert!(home.join("plans/kite-2.md").exists());
    donna.json(&["reopen", "doc:1"]);
    std::fs::remove_file(home.join("plans/kite-2.md")).unwrap();
    assert!(donna.text(&["today"], 0).0.contains("Build a kite"));
    assert!(donna.text(&["reopen", "doc:1"], 1).1.contains("the files of doc:1 are gone"));

    // A problem with a source is a warning, and hides nothing.
    std::fs::rename(home.join("plans"), home.join("away")).unwrap();
    let (list, warning) = donna.text(&["list"], 0);
    assert!(list.contains("Paint the shed") && warning.contains("plans is missing"), "{warning}");
    std::fs::rename(home.join("away"), home.join("plans")).unwrap();
    donna.json(&["source", "remove", "plans"]);
    assert!(!donna.text(&["list", "--all"], 0).0.contains("Paint the shed"));
    std::fs::write(home.join("sources.toml"), "nonsense").unwrap();
    let (list, warning) = donna.text(&["list", "--all"], 0);
    assert!(list.contains("Buy milk") && warning.contains("docs were not updated"), "{warning}");
}

#[test]
fn a_source_can_say_what_marks_a_plan() {
    let donna = Donna::new();
    let home = donna.home.path().canonicalize().unwrap();
    std::fs::create_dir(home.join("plans")).unwrap();
    std::fs::write(home.join("plans/kite.md"), "# Build a kite\n\nStatus: started\n").unwrap();
    std::fs::write(home.join("plans/note.md"), "# A note\n").unwrap();
    let write = |markers: &str| {
        let path = home.join("plans");
        let text = format!("[[folder]]\npath = '{}'\nplan_markers = {markers}\n", path.display());
        std::fs::write(home.join("sources.toml"), text).unwrap();
    };
    write("['Status:', '## Status']");
    donna.json(&["edit", "doc:1", "--due", "2099-01-31"]);
    let list = donna.text(&["source", "list"], 0).0;
    assert!(list.contains("starts with \"Status:\" or \"## Status\""), "{list}");
    let folder = donna.json(&["source", "list"])["folders"][0].clone();
    assert_eq!(folder["plan_markers"], serde_json::json!(["Status:", "## Status"]));

    // A typo hides the doc, but does not finish it.
    write("['Sttaus:']");
    assert!(!donna.text(&["list", "--all"], 0).0.contains("kite"));
    assert!(!donna.text(&["history"], 0).0.contains("kite"));
    assert!(donna.text(&["show", "doc:1"], 1).1.contains("not a plan"));
    write("['']");
    assert!(donna.text(&["list"], 0).1.contains("is empty"));

    write("[]");
    assert_eq!(donna.json(&["show", "doc:1"])["due"], "2099-01-31");
    assert_eq!(donna.json(&["show", "doc:2"])["title"], "A note");
    assert!(donna.text(&["source", "list"], 0).0.contains("every markdown file is a plan"));
}

#[test]
fn a_task_and_its_plan_are_one_item() {
    let donna = Donna::new();
    let home = donna.home.path().canonicalize().unwrap();
    let write = |name: &str, title: &str| {
        let path = home.join("plans").join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, format!("# {title}\n\n**Status**: Not started.\n")).unwrap();
    };
    write("eng-28-shed/one.md", "Shed plan");
    write("kite.md", "Kite plan");
    // Row 281 is not row 28.
    write("eng-281-pond.md", "Pond plan");
    donna.json(&["add", "Paint the shed", "--link", "ENG-28", "--soon", "-p", "home"]);
    donna.json(&["add", "Build a kite", "--due", "2099-01-31", "--link", "plans/kite.md"]);
    donna.json(&["add", "Buy milk"]);
    donna.json(&["wait", "3", "1"]);
    donna.json(&["wait", "2", "Robin"]);
    donna.json(&["source", "add", "folder", "plans"]);

    // The item has the title and the choices of the task, and every ref leads to it.
    let list = donna.json(&["list"]);
    assert_eq!(list["items"].as_array().unwrap().len(), 4, "{list}");
    let shed = donna.json(&["show", "1"]);
    assert_eq!((&shed["ref"], &shed["title"]), (&"doc:1".into(), &"Paint the shed".into()));
    assert_eq!((&shed["urgency"], &shed["project"]), (&"soon".into(), &"home".into()));
    assert_eq!(shed["link"], home.join("plans/eng-28-shed").to_str().unwrap());
    assert_eq!(shed["task"], serde_json::json!({ "ref": "task:1", "link": "ENG-28" }));
    for name in ["doc:1", "task:1", "ENG-28", "eng-28"] {
        assert_eq!(donna.json(&["show", name]), shed, "{name}");
    }
    let kite = donna.json(&["show", "2"]);
    assert_eq!((&kite["due"], &kite["waiting_on"]), (&"2099-01-31".into(), &"Robin".into()));
    let text = donna.text(&["list"], 0).0;
    assert!(text.contains("Paint the shed  ENG-28") && !text.contains("Shed plan"), "{text}");
    let text = donna.text(&["show", "1"], 0).0;
    assert!(text.contains("Task     1\n  Row      ENG-28\n"), "{text}");
    assert_eq!(donna.json(&["show", "ENG-281"])["title"], "Pond plan");
    assert!(donna.text(&["show", "ENG-2"], 1).1.contains("no task links to ENG-2"));

    // A name used twice is one change, and a row ID works from a pipe.
    let done = donna.json(&["done", "1", "doc:1"]);
    assert_eq!(done["items"].as_array().unwrap().len(), 1);
    assert_eq!(done["released"][0]["ref"], "task:3");
    assert!(donna.text(&["wait", "3", "doc:1"], 1).1.contains("already done"));
    donna.command(&["reopen", "-"]).write_stdin("eng-28\n").assert().success();
    assert_eq!(donna.json(&["show", "3"])["group"], "waiting");
    assert!(donna.text(&["wait", "doc:1", "1"], 1).1.contains("can't wait on itself"));
    assert!(donna.text(&["wait", "1", "3"], 1).1.contains("already waits on doc:1"));

    // The title and link are those of the task. A new link takes the choices along.
    donna.json(&["edit", "doc:1", "--title", "Paint the old shed"]);
    let task = donna.json(&["edit", "1", "--no-link"]);
    assert_eq!((&task["ref"], &task["urgency"]), (&"task:1".into(), &"soon".into()));
    assert_eq!(task["title"], "Paint the old shed");
    let doc = donna.json(&["show", "doc:1"]);
    assert_eq!((&doc["title"], &doc["group"]), (&"Shed plan".into(), &"new".into()));
    assert_eq!(donna.json(&["edit", "1", "--link", "eng-28"])["ref"], "doc:1");

    // Two tasks for one plan are not guessed. A choice that is needed is an error.
    donna.json(&["add", "Sweep the shed", "--link", "ENG-28"]);
    assert_eq!(donna.json(&["show", "1"])["ref"], "task:1");
    let error = donna.text(&["done", "ENG-28"], 1).1;
    assert!(error.contains("can mean several items") && error.contains("\n  doc:1  "), "{error}");
    let deleted = donna.json(&["delete", "4"]);
    assert_eq!(deleted["ref"], "task:4");
    assert_eq!(donna.json(&["show", "1"])["ref"], "doc:1");

    // Deleting the task leaves the plan with its choices.
    assert!(donna.text(&["delete", "doc:1"], 1).1.contains("is a file"));
    let deleted = donna.json(&["delete", "2"]);
    assert_eq!((&deleted["ref"], &deleted["title"]), (&"task:2".into(), &"Build a kite".into()));
    let kite = donna.json(&["show", "doc:3"]);
    assert_eq!((&kite["title"], &kite["due"]), (&"Kite plan".into(), &"2099-01-31".into()));

    // A backup keeps the pair. Without the source, the task is an item again.
    let backup = donna.text(&["export"], 0).0;
    let new = Donna::new();
    new.command(&["import", "-"]).write_stdin(backup).assert().success();
    for donna in [&donna, &new] {
        let _ = donna.command(&["source", "remove", "plans"]).assert();
        let task = donna.json(&["show", "1"]);
        assert_eq!((&task["ref"], &task["urgency"]), (&"task:1".into(), &"soon".into()));
        assert_eq!(donna.json(&["list", "--all"])["items"].as_array().unwrap().len(), 2);
    }
    donna.json(&["source", "add", "folder", "plans"]);
    assert_eq!(donna.json(&["show", "1"])["ref"], "doc:1");

    // When the files are gone, the task is done with them. When they are back, so is the task.
    std::fs::rename(home.join("plans/eng-28-shed"), home.join("away")).unwrap();
    assert!(donna.json(&["show", "1"])["done_at"].is_string());
    std::fs::rename(home.join("away"), home.join("plans/eng-28-shed")).unwrap();
    assert_eq!(donna.json(&["show", "1"])["urgency"], "soon");
    // Another plan for the same row takes over.
    write("eng-28-roof.md", "Roof plan");
    std::fs::remove_dir_all(home.join("plans/eng-28-shed")).unwrap();
    let roof = donna.json(&["show", "1"]);
    assert_eq!((&roof["title"], &roof["urgency"]), (&"Paint the old shed".into(), &"soon".into()));
    assert!(roof["done_at"].is_null() && roof["ref"] != "doc:1", "{roof}");
}

#[test]
fn a_source_can_give_new_docs_a_project() {
    let donna = Donna::new();
    let home = donna.home.path().canonicalize().unwrap();
    std::fs::create_dir(home.join("plans")).unwrap();
    let write = |name: &str| {
        let text = format!("# {name}\n\n**Status**: Not started.\n");
        std::fs::write(home.join("plans").join(name), text).unwrap();
    };
    let source = |rest: &str| {
        let path = home.join("plans");
        let text = format!("[[folder]]\npath = '{}'\n{rest}\n", path.display());
        std::fs::write(home.join("sources.toml"), text).unwrap();
    };
    let project = |item: &str| donna.json(&["show", item])["project"].clone();
    write("old.md");
    source("");
    assert_eq!(project("doc:1"), Value::Null);

    // Only a new doc gets it, and that is no decision.
    source("project = 'Crafts'");
    write("kite.md");
    donna.json(&["add", "Paint the shed", "--link", "./plans/shed.md", "-p", "home"]);
    donna.json(&["add", "Dig a pond", "--link", "./plans/pond.md"]);
    write("pond.md");
    write("shed.md");
    assert_eq!((project("doc:1"), project("doc:2")), (Value::Null, "crafts".into()));
    assert_eq!(donna.json(&["show", "doc:2"])["group"], "new");
    let (shed, pond) = (donna.json(&["show", "1"]), donna.json(&["show", "2"]));
    assert_eq!((&shed["project"], &pond["project"]), (&"home".into(), &"crafts".into()));
    assert!(shed["ref"].as_str().unwrap().starts_with("doc:"));
    assert!(donna.text(&["source", "list"], 0).0.contains("new docs go to the project crafts"));
    assert_eq!(donna.json(&["source", "list"])["folders"][0]["project"], "crafts");

    // A later scan does not put it back, and a task that comes later wins too.
    donna.json(&["edit", "doc:2", "--no-project"]);
    assert_eq!(project("doc:2"), Value::Null);
    donna.json(&["edit", "2", "--no-link"]);
    let pond = pond["ref"].as_str().unwrap();
    assert_eq!((project("2"), project(pond)), ("crafts".into(), "crafts".into()));
    donna.json(&["edit", "2", "-p", "garden"]);
    donna.json(&["edit", "2", "--link", "plans/pond.md"]);
    assert_eq!(project(pond), "garden");
    donna.json(&["edit", "1", "--no-link"]);
    assert_eq!(project(shed["ref"].as_str().unwrap()), "crafts");

    // A project that somebody chose for the doc stays.
    donna.json(&["edit", "doc:2", "-p", "sky"]);
    donna.json(&["add", "Fly it", "--link", "plans/kite.md", "-p", "home"]);
    assert_eq!(project("doc:2"), "sky");

    source("project = 'two words'");
    let (list, warning) = donna.text(&["list"], 0);
    assert!(list.contains("Fly it") && warning.contains("a project is one word"), "{warning}");
}

#[test]
fn show_has_the_steps_of_a_plan() {
    let donna = Donna::new();
    let home = donna.home.path().canonicalize().unwrap();
    std::fs::create_dir_all(home.join("garden/shed")).unwrap();
    let write = |name: &str, steps: &[&str]| {
        let mut text = format!("# {name}\n");
        for (i, status) in steps.iter().enumerate() {
            text += &format!("\n### Step {}: Part {}\n\n**Status**: {status}\n", i + 1, i + 1);
        }
        std::fs::write(home.join("garden").join(name), text).unwrap();
    };
    write("shed/hut-pr10.md", &["Not started."]);
    write("shed/shed-pr2.md", &["Done.", "In progress, one tin left.", "Blocked by Step 2."]);
    donna.json(&["source", "add", "folder", "garden"]);
    donna.json(&["add", "Paint the shed", "--link", "garden/shed"]);

    let text = donna.text(&["show", "1"], 0).0;
    for expected in [
        "garden/shed/shed-pr2.md\n           3 steps: 1 done, 1 other, 1 blocked\n",
        "           Step 2: Part 2 · In progress, one tin left.\n",
        "           Step 3: Part 3 · Blocked by Step 2.\n",
        "  Next     PR 2, step 2: Part 2\n",
    ] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
    let item = donna.json(&["show", "1"]);
    let pr2 = home.join("garden/shed/shed-pr2.md");
    let next = serde_json::json!({ "path": pr2, "title": "PR 2, step 2: Part 2" });
    assert_eq!(item["next_step"], next);
    let step = serde_json::json!({ "title": "Step 1: Part 1", "state": "done", "status": "Done." });
    assert_eq!(item["plans"][0]["steps"][0], step);

    // The next plan takes over when the first is gone.
    std::fs::remove_file(pr2).unwrap();
    assert!(donna.text(&["show", "1"], 0).0.contains("  Next     PR 10, step 1: Part 1\n"));
    write("shed/notes.md", &["Not started."]);
    assert_eq!(donna.json(&["show", "1"])["next_step"], Value::Null);
    assert!(donna.text(&["show", "1"], 0).0.contains("  Next     not clear"));

    // The path of a loose file is printed once. A plain task has no plans.
    write("garden-3-pond.md", &["Not started."]);
    let text = donna.text(&["show", "doc:2"], 0).0;
    assert!(
        text.ends_with("  Plan     1 step: 1 not started\n\n  Next     Plan 3, step 1: Part 1\n")
    );
    donna.json(&["add", "Buy milk"]);
    assert!(donna.json(&["show", "2"]).get("plans").is_none());
}

#[test]
fn an_edit_of_a_plan_counts_as_work() {
    use std::time::{Duration, SystemTime};
    let donna = Donna::new();
    std::fs::create_dir(donna.home.path().join("plans")).unwrap();
    let path = donna.home.path().join("plans/kite.md");
    std::fs::write(&path, "# Kite\n\n**Status**: Not started.\n").unwrap();
    donna.json(&["source", "add", "folder", "plans"]);
    donna.json(&["soon", "doc:1"]);
    let age = |days: u64| {
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(days * 24 * 60 * 60)).unwrap();
    };
    age(20);
    let database = rusqlite::Connection::open(donna.home.path().join("donna.db")).unwrap();
    let touched = "UPDATE attention
                   SET last_touched = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-10 days')";
    database.execute(touched, []).unwrap();
    assert_eq!(donna.json(&["show", "doc:1"])["group"], "stale");
    age(2);
    assert_eq!(donna.json(&["show", "doc:1"])["group"], "soon");
}

#[test]
fn a_finished_plan_stays_done_until_there_is_a_new_one() {
    let donna = Donna::new();
    let home = donna.home.path().canonicalize().unwrap();
    std::fs::create_dir_all(home.join("plans/shed")).unwrap();
    let steps = "# Shed\n## Step 1\n**Status**: Done.\n## Step 2\n**Status**: Not started.\n\
                 ## Step 3\n**Status**: Blocked by Step 2.\n";
    std::fs::write(home.join("plans/shed/one.md"), steps).unwrap();
    donna.json(&["source", "add", "folder", "plans"]);
    donna.json(&["add", "Paint the shed", "--link", "plans/shed"]);
    let text = donna.text(&["done", "1"], 0).0;
    assert_eq!(text.lines().nth(1), Some("2 steps in the doc are still open"), "{text}");
    assert!(!donna.text(&["done", "1"], 0).0.contains("still open"));
    assert!(home.join("plans/shed/one.md").exists());
    assert!(!donna.text(&["list", "--all"], 0).0.contains("Paint the shed"));

    std::fs::write(home.join("plans/shed/two.md"), "# Roof\n**Status**: Not started.\n").unwrap();
    let item = donna.json(&["show", "1"]);
    assert_eq!((&item["ref"], &item["group"]), (&"doc:1".into(), &"new".into()));
    assert_eq!(donna.json(&["done", "doc:1"])["open_steps"], 3);
}

/// Runs a command with a fake program for the trash, which moves files to the folder `trash`.
#[cfg(target_os = "linux")]
fn with_trash(donna: &Donna, script: &str, args: &[&str], code: i32) -> (String, String) {
    use std::os::unix::fs::PermissionsExt;
    let bin = tempfile::tempdir().unwrap();
    let program = bin.path().join("gio");
    std::fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let output =
        donna.command(args).env("PATH", bin.path()).assert().code(code).get_output().clone();
    (String::from_utf8(output.stdout).unwrap(), String::from_utf8(output.stderr).unwrap())
}

#[cfg(target_os = "linux")]
#[test]
fn done_can_move_a_plan_to_the_trash() {
    let donna = Donna::new();
    let home = donna.home.path().canonicalize().unwrap();
    std::fs::create_dir_all(home.join("plans/eng-28-shed/notes")).unwrap();
    std::fs::create_dir(home.join("trash")).unwrap();
    let plan = "# Shed\n**Status**: Not started.\n";
    for file in ["eng-28-shed/one.md", "kite.md", "pond.md"] {
        std::fs::write(home.join("plans").join(file), plan).unwrap();
    }
    std::fs::write(home.join("plans/eng-28-shed/notes/colors.txt"), "Blue").unwrap();
    std::fs::write(home.join("code.rs"), "// TODO").unwrap();
    donna.json(&["source", "add", "folder", "plans"]);
    donna.json(&["add", "Paint the shed", "--link", "ENG-28"]);
    donna.json(&["add", "Fix it", "--link", "code.rs"]);
    donna.json(&["wait", "2", "1"]);
    let works = format!("[ \"$1\" = trash ] && /bin/mv \"$2\" '{}'", home.join("trash").display());

    // Nothing changes when the trash fails, or when the program only says that it worked.
    for (script, expected) in [
        ("echo 'no space' >&2; exit 1", "gio could not move"),
        ("exit 0", "is still there"),
        ("echo 'no space' >&2; exit 1", "no space"),
    ] {
        let error = with_trash(&donna, script, &["done", "1", "--trash"], 1).1;
        assert!(error.contains(expected), "{error}");
        assert_eq!(donna.json(&["show", "1"])["done_at"], Value::Null);
    }
    let error = with_trash(&donna, &works, &["done", "2", "--trash"], 1).1;
    assert!(error.contains("has no plan in a source folder") && home.join("code.rs").exists());
    assert_eq!(donna.json(&["show", "2"])["done_at"], Value::Null);

    // The whole folder goes, with its notes.
    let text = with_trash(&donna, &works, &["done", "eng-28", "--trash"], 0).0;
    for expected in [
        "Done doc:1  Paint the shed",
        "1 step in the doc is still open\n",
        "Moved to the trash: ",
        "/eng-28-shed/notes/colors.txt\n",
        "/eng-28-shed/one.md\n",
        "Ready 2  Fix it",
    ] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
    assert!(home.join("trash/eng-28-shed/notes/colors.txt").exists());
    assert!(!home.join("plans/eng-28-shed").exists() && home.join("plans/kite.md").exists());
    let error = donna.text(&["reopen", "1"], 1).1;
    assert!(error.contains("for example from the trash"), "{error}");
    let error = with_trash(&donna, &works, &["done", "1", "--trash"], 1).1;
    assert!(error.contains("are gone already"), "{error}");
    std::fs::rename(home.join("trash/eng-28-shed"), home.join("plans/eng-28-shed")).unwrap();
    assert!(donna.json(&["show", "1"])["done_at"].is_string());
    donna.json(&["reopen", "1"]);

    // A new file with the name of finished work is not the old one.
    donna.json(&["done", "doc:2"]);
    std::fs::remove_file(home.join("plans/kite.md")).unwrap();
    donna.json(&["list"]);
    std::fs::write(home.join("plans/kite.md"), plan).unwrap();
    let error = with_trash(&donna, &works, &["done", "doc:2", "--trash"], 1).1;
    assert!(error.contains("are gone already") && home.join("plans/kite.md").exists(), "{error}");

    // One that is done already can still go, but not after its folder left the list.
    donna.json(&["done", "doc:3"]);
    let args = ["done", "doc:3", "--trash", "--json"];
    donna.json(&["source", "remove", "plans"]);
    let error = with_trash(&donna, &works, &args, 1).1;
    assert!(error.contains("is not in a source folder now"), "{error}");
    donna.json(&["source", "add", "folder", "plans"]);
    let done: Value = serde_json::from_str(&with_trash(&donna, &works, &args, 0).0).unwrap();
    let pond = home.join("plans/pond.md");
    assert_eq!((&done["trashed"], &done["ref"]), (&serde_json::json!([pond]), &"doc:3".into()));
    assert!(!pond.exists());
}
