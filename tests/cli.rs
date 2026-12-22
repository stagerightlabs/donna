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
    assert_eq!(donna.text(&["list"], 0).0, "Nothing is open.\n");

    let added = donna.json(&["add", "Call the printer", "--link", "ENG-245"]);
    assert_eq!(added["ref"], "task:1");
    assert_eq!(added["link"], "ENG-245");
    donna.json(&["add", "Buy milk"]);

    let expected = "task:1  Call the printer  [ENG-245]\ntask:2  Buy milk\n";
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
    for args in [&["show", "9"][..], &["done", "9"], &["add", " "]] {
        let (stdout, stderr) = donna.text(args, 1);
        assert!(stdout.is_empty() && stderr.starts_with("donna: "), "{args:?}: {stderr}");
    }
    for args in [&["show", "nope"][..], &["add"], &["nope"], &["list", "--nope"]] {
        donna.text(args, 2);
    }
}
