use std::io::{self, IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;

use anyhow::{Result, bail};
use clap::error::ErrorKind;
use clap::{ArgGroup, CommandFactory, Parser, Subcommand};
use donna::app::{App, Due, Entry};
use donna::config::Config;
use donna::dates::{DEFAULT_SNOOZE, When};
use donna::item::{ItemRef, Urgency};
use donna::paths::Paths;
use donna::print;
use donna::terminal::Terminal;
use donna::triage::Group;
use donna::viewer;
use donna::walk::walk;
use serde_json::json;

/// What needs attention now, and why.
#[derive(Parser)]
#[command(name = "donna", version)]
struct Cli {
    /// Print JSON, and never prompt or start another program
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Add a personal task
    Add {
        title: String,
        /// A row ID, file or URL that the task is about
        #[arg(long)]
        link: Option<String>,
        /// The deadline: today, tomorrow, a weekday, 3d or YYYY-MM-DD
        #[arg(long, value_name = "WHEN")]
        due: Option<When>,
        /// Mark the task as soon
        #[arg(long)]
        soon: bool,
    },
    /// Show what needs attention now (the default)
    Next,
    /// List open items in groups, with only a count of later and snoozed items
    List {
        /// Print the later and snoozed items too
        #[arg(long)]
        all: bool,
    },
    /// Answer for each new or stale item with one key
    Triage,
    /// Show one item
    Show {
        #[arg(value_name = "REF")]
        item_ref: ItemRef,
    },
    /// Change an item's urgency or deadline
    #[command(group = ArgGroup::new("change").required(true).multiple(true))]
    Set {
        #[arg(value_name = "REF")]
        item_ref: ItemRef,
        /// Also ends a snooze or a wait
        #[arg(long, group = "change")]
        urgency: Option<Urgency>,
        /// The deadline: today, tomorrow, a weekday, 3d or YYYY-MM-DD
        #[arg(long, value_name = "WHEN", group = "change")]
        due: Option<When>,
        /// Remove the deadline
        #[arg(long, group = "change", conflicts_with = "due")]
        no_due: bool,
    },
    /// Hide an item until a day, unless its deadline comes first
    Snooze {
        #[arg(value_name = "REF")]
        item_ref: ItemRef,
        /// Tomorrow, a weekday, 3d or YYYY-MM-DD
        #[arg(default_value = DEFAULT_SNOOZE)]
        when: When,
    },
    /// Mark an item as waiting on a person or event
    Wait {
        #[arg(value_name = "REF")]
        item_ref: ItemRef,
        who: String,
    },
    /// Mark an item as in progress, and end a snooze or a wait
    Start {
        #[arg(value_name = "REF")]
        item_ref: ItemRef,
    },
    /// Open the file that an item links to
    Open {
        #[arg(value_name = "REF")]
        item_ref: ItemRef,
    },
    /// Complete a personal task
    Done {
        #[arg(value_name = "REF")]
        item_ref: ItemRef,
    },
}

/// Exit codes: 0 success, 1 failure, 2 bad usage (from clap).
fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        // The reader closed the pipe, as `head` does. That is not a failure.
        Err(e) if is_broken_pipe(&e) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("donna: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<()> {
    let mut out = io::stdout().lock();
    let interactive = io::stdin().is_terminal() && out.is_terminal();
    if let Some(Command::Triage) = cli.command {
        if cli.json {
            let message = "triage asks questions, so it cannot be used with --json";
            Cli::command().error(ErrorKind::ArgumentConflict, message).exit();
        }
        if !interactive {
            bail!("triage needs a terminal");
        }
    }
    let paths = Paths::from_env()?;
    let mut app = App::open(&paths)?;

    match cli.command.unwrap_or(Command::Next) {
        Command::Add { title, link, due, soon } => {
            let urgency = soon.then_some(Urgency::Soon);
            let entry = app.add(&title, link.as_deref(), due, urgency)?;
            write_result(&mut out, cli.json, "Added", &entry)?;
        }
        Command::Next => {
            let entries = app.next()?;
            if cli.json {
                writeln!(out, "{}", json!({ "items": entries }))?;
            } else if entries.is_empty() {
                writeln!(out, "Nothing needs attention now.")?;
            } else {
                print::groups(&mut out, &entries, false)?;
            }
        }
        Command::List { all } => {
            let mut entries = app.list()?;
            if cli.json {
                // JSON has no counts, so it leaves out only what is hidden on purpose.
                entries.retain(|entry| all || entry.group() != Some(Group::Snoozed));
                writeln!(out, "{}", json!({ "items": entries }))?;
            } else if entries.is_empty() {
                writeln!(out, "Nothing is open.")?;
            } else {
                print::groups(&mut out, &entries, all)?;
            }
        }
        Command::Triage => walk(&mut app, &mut Terminal, &mut out)?,
        Command::Show { item_ref } => {
            let entry = app.show(&item_ref)?;
            if cli.json {
                writeln!(out, "{}", json!(entry))?;
            } else {
                print::details(&mut out, &entry)?;
            }
        }
        Command::Set { item_ref, urgency, due, no_due } => {
            let due = if no_due { Some(Due::Clear) } else { due.map(Due::On) };
            let entry = app.set(&item_ref, urgency, due)?;
            write_result(&mut out, cli.json, "Set", &entry)?;
        }
        Command::Snooze { item_ref, when } => {
            let entry = app.snooze(&item_ref, when)?;
            write_result(&mut out, cli.json, "Snoozed", &entry)?;
        }
        Command::Wait { item_ref, who } => {
            let entry = app.wait(&item_ref, &who)?;
            write_result(&mut out, cli.json, "Waiting", &entry)?;
        }
        Command::Start { item_ref } => {
            let entry = app.start(&item_ref)?;
            write_result(&mut out, cli.json, "Started", &entry)?;
        }
        Command::Open { item_ref } => {
            let files = app.files(&item_ref)?;
            if cli.json {
                writeln!(out, "{}", json!({ "ref": item_ref, "paths": files }))?;
                return Ok(());
            }
            for file in files {
                if !(interactive && open_file(&paths, &file)?) {
                    writeln!(out, "{}", file.display())?;
                }
            }
        }
        Command::Done { item_ref } => {
            let (entry, changed) = app.done(&item_ref)?;
            let result = if changed { "Done" } else { "Already done" };
            write_result(&mut out, cli.json, result, &entry)?;
        }
    }
    Ok(())
}

fn open_file(paths: &Paths, file: &Path) -> Result<bool> {
    let config = Config::load(&paths.config)?;
    let pager = std::env::var("PAGER").ok();
    viewer::view(&config.viewer, pager.as_deref(), file)
}

fn write_result(out: &mut impl Write, json: bool, result: &str, entry: &Entry) -> io::Result<()> {
    if json { writeln!(out, "{}", json!(entry)) } else { print::result(out, result, entry) }
}

fn is_broken_pipe(error: &anyhow::Error) -> bool {
    error.downcast_ref::<io::Error>().is_some_and(|e| e.kind() == io::ErrorKind::BrokenPipe)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }
}
