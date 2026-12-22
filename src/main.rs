use std::io::{self, IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;

use anyhow::Result;
use clap::{CommandFactory, Parser, Subcommand};
use donna::app::App;
use donna::config::Config;
use donna::item::{Item, ItemRef};
use donna::paths::Paths;
use donna::viewer;
use jiff::Timestamp;
use jiff::tz::TimeZone;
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
    },
    /// List every open item
    List,
    /// Show one item
    Show {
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
    let Some(command) = cli.command else {
        write!(out, "{}", Cli::command().render_help())?;
        return Ok(());
    };
    let paths = Paths::from_env()?;
    let mut app = App::open(&paths)?;

    match command {
        Command::Add { title, link } => {
            let item = app.add(&title, link.as_deref())?;
            if cli.json {
                writeln!(out, "{}", json!(item))?;
            } else {
                writeln!(out, "Added {}", line(&item))?;
            }
        }
        Command::List => {
            let items = app.list()?;
            if cli.json {
                writeln!(out, "{}", json!({ "items": items }))?;
            } else if items.is_empty() {
                writeln!(out, "Nothing is open.")?;
            }
            for item in items.iter().filter(|_| !cli.json) {
                writeln!(out, "{}", line(item))?;
            }
        }
        Command::Show { item_ref } => {
            let item = app.show(&item_ref)?;
            if cli.json {
                writeln!(out, "{}", json!(item))?;
            } else {
                write_details(&mut out, &item)?;
            }
        }
        Command::Open { item_ref } => {
            let files = app.files(&item_ref)?;
            if cli.json {
                writeln!(out, "{}", json!({ "ref": item_ref, "paths": files }))?;
                return Ok(());
            }
            let interactive = io::stdin().is_terminal() && out.is_terminal();
            for file in files {
                if !(interactive && open_file(&paths, &file)?) {
                    writeln!(out, "{}", file.display())?;
                }
            }
        }
        Command::Done { item_ref } => {
            let (item, changed) = app.done(&item_ref)?;
            if cli.json {
                writeln!(out, "{}", json!(item))?;
            } else {
                let result = if changed { "Done" } else { "Already done" };
                writeln!(out, "{result}: {}", line(&item))?;
            }
        }
    }
    Ok(())
}

fn open_file(paths: &Paths, file: &Path) -> Result<bool> {
    let config = Config::load(&paths.config)?;
    let pager = std::env::var("PAGER").ok();
    viewer::view(&config.viewer, pager.as_deref(), file)
}

fn line(item: &Item) -> String {
    match &item.link {
        Some(link) => format!("{}  {}  [{link}]", item.item_ref, item.title),
        None => format!("{}  {}", item.item_ref, item.title),
    }
}

fn write_details(out: &mut impl Write, item: &Item) -> io::Result<()> {
    writeln!(out, "{}  {}", item.item_ref, item.title)?;
    if let Some(link) = &item.link {
        writeln!(out, "  Link     {link}")?;
    }
    writeln!(out, "  Added    {}", local(item.created_at))?;
    writeln!(out, "  Touched  {}", local(item.last_touched))?;
    if let Some(done_at) = item.done_at {
        writeln!(out, "  Done     {}", local(done_at))?;
    }
    Ok(())
}

fn local(time: Timestamp) -> String {
    time.to_zoned_datetime(TimeZone::system()).strftime("%Y-%m-%d %H:%M").to_string()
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
