use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::str::FromStr;

use anyhow::{Context, Result, anyhow, bail};
use clap::error::ErrorKind;
use clap::{Arg, ArgAction, ArgGroup, Args, CommandFactory, FromArgMatches, Parser, Subcommand};
use donna::app::{App, Changes, Choice, Due, Entry, Filing, Link};
use donna::clipboard;
use donna::dates::{DEFAULT_SNOOZE, When};
use donna::input::{read_refs, read_titles, unique};
use donna::item::{ItemRef, Place, Project};
use donna::paths::Paths;
use donna::plan::plan;
use donna::print;
use donna::sources::Sources;
use donna::style::Style;
use donna::terminal::Terminal;
use donna::triage::Group;
use donna::ui;
use donna::walk::walk;
use serde_json::{Value, json};

/// How far back `history` goes, with today as the first day.
const HISTORY_DAYS: i32 = 7;

/// A task that was typed, or `-` for the ones in a pipe.
#[derive(Clone, PartialEq)]
enum Target {
    Task(ItemRef),
    Pipe,
}

impl FromStr for Target {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if text == "-" { Ok(Self::Pipe) } else { text.parse().map(Self::Task) }
    }
}

/// The tasks of a command that can take several.
struct Targets {
    refs: Vec<ItemRef>,
    /// Whether several were typed, or `-`. This decides the shape of the JSON, so that a script
    /// gets the same one however many tasks a pipe names.
    is_list: bool,
}

impl Targets {
    fn typed(refs: Vec<ItemRef>) -> Self {
        Self { is_list: refs.len() > 1, refs: unique(refs) }
    }

    /// Reads the pipe when there is a `-`. Call this before a batch: a slow program on the other
    /// side must not hold the write lock.
    fn read(targets: Vec<Target>) -> Result<Self> {
        if targets == [Target::Pipe] {
            let refs = read_refs(&read_pipe()?);
            if refs.is_empty() {
                bail!("no task in the input");
            }
            return Ok(Self { refs, is_list: true });
        }
        let typed = targets.into_iter().map(|target| match target {
            Target::Task(item_ref) => item_ref,
            Target::Pipe => {
                let message = "- reads the tasks from a pipe, so it can't be used with others";
                Cli::command().error(ErrorKind::ArgumentConflict, message).exit()
            }
        });
        Ok(Self::typed(typed.collect()))
    }

    /// Runs one change on all the tasks. It must save everything or nothing.
    fn change<T>(&self, change: impl FnOnce(&[ItemRef]) -> Result<T>) -> Result<T> {
        change(&self.refs).map_err(|e| {
            if self.refs.len() > 1 { anyhow!("{e:#}\nNothing was changed.") } else { e }
        })
    }

    /// The JSON for a result that has `items`. For one typed task, that is the task itself, with
    /// the other fields beside its own.
    fn json(&self, mut result: Value) -> Value {
        if self.is_list {
            return result;
        }
        let mut item = result["items"][0].take();
        if let (Value::Object(item), Value::Object(result)) = (&mut item, result) {
            item.extend(result.into_iter().filter(|(key, _)| key != "items"));
        }
        item
    }
}

/// `delete` is permanent and does not ask, and a pipe can name nearly every task.
fn typed_ref(text: &str) -> Result<ItemRef, String> {
    if text == "-" {
        return Err("delete is permanent, so it takes only numbers that you type".into());
    }
    text.parse()
}

fn read_pipe() -> Result<String> {
    if io::stdin().is_terminal() {
        bail!("nothing is piped in");
    }
    io::read_to_string(io::stdin()).context("could not read stdin")
}

/// What needs attention now, and why.
#[derive(Parser)]
#[command(name = "donna", version)]
struct Cli {
    /// Print JSON
    #[arg(long, global = true)]
    json: bool,

    #[command(flatten)]
    scope: Scope,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Args)]
struct Scope {
    /// Only this project
    #[arg(short, long, value_name = "NAME")]
    project: Option<Project>,
}

/// When to do an item. Only one can be used at a time.
#[derive(Args)]
#[group(multiple = false)]
struct ChoiceFlags {
    /// Plan it for today
    #[arg(long)]
    today: bool,
    /// It should happen in the next week or so
    #[arg(long)]
    soon: bool,
    /// It can wait
    #[arg(long)]
    later: bool,
}

impl ChoiceFlags {
    fn choice(&self) -> Option<Choice> {
        match self {
            Self { today: true, .. } => Some(Choice::Today),
            Self { soon: true, .. } => Some(Choice::Soon),
            Self { later: true, .. } => Some(Choice::Later),
            _ => None,
        }
    }
}

#[derive(Subcommand)]
enum Command {
    /// Add a task
    Add {
        /// What to do, in quotes, or - to read one title from each line of a pipe
        title: String,
        /// A row ID, file, folder or URL that the task is about
        #[arg(long)]
        link: Option<String>,
        /// The deadline: today, tomorrow, a weekday, 3d or YYYY-MM-DD
        #[arg(long, value_name = "WHEN")]
        due: Option<When>,
        #[command(flatten)]
        flags: ChoiceFlags,
        /// The project it belongs to, which is one word
        #[arg(short, long, value_name = "NAME")]
        project: Option<Project>,
    },
    /// Show what needs attention today, or plan a task for today
    Today {
        /// Tasks to plan for today, such as 3 5 8, or - to read them from a pipe. This ends a
        /// snooze or a wait
        #[arg(value_name = "TASK", conflicts_with = "project")]
        tasks: Vec<Target>,
        #[command(flatten)]
        scope: Scope,
    },
    /// Show the first task in TODAY, or make a task the first
    Next {
        /// A task to put first, such as 3. If it is not in TODAY, this plans it for today, which
        /// ends its snooze or wait
        #[arg(value_name = "TASK", conflicts_with = "project")]
        item_ref: Option<ItemRef>,
        #[command(flatten)]
        scope: Scope,
    },
    /// Do a task in the next week or so, and end its snooze or wait
    Soon {
        /// Task numbers, such as 3 5 8, or - to read them from a pipe
        #[arg(value_name = "TASK", required = true)]
        tasks: Vec<Target>,
    },
    /// Put a task in LATER, and end its snooze or wait
    Later {
        /// Task numbers, such as 3 5 8, or - to read them from a pipe
        #[arg(value_name = "TASK", required = true)]
        tasks: Vec<Target>,
    },
    /// List open tasks in groups, and count the later and snoozed ones
    List {
        /// Print the later and snoozed tasks too
        #[arg(long)]
        all: bool,
        #[command(flatten)]
        scope: Scope,
    },
    /// Find tasks by words in their title, project, link or wait
    Find {
        /// What to look for: part of a word is enough, and every word must match
        #[arg(value_name = "WORD", required = true)]
        words: Vec<String>,
        /// Print the finished tasks too
        #[arg(long)]
        all: bool,
        #[command(flatten)]
        scope: Scope,
    },
    /// List what was finished in the last 7 days, grouped by day
    History {
        /// Go back to the first finished task
        #[arg(long)]
        all: bool,
        #[command(flatten)]
        scope: Scope,
    },
    /// Plan the day: clear what is left over, add tasks, and put them in order
    Plan {
        #[command(flatten)]
        scope: Scope,
    },
    /// Change a task's place in the order of TODAY, or of a project
    Rank {
        /// The number at the start of a row, such as 3
        #[arg(value_name = "TASK")]
        item_ref: ItemRef,
        /// The new place: p1 is the first
        place: Place,
        /// Change its place in this project, not in TODAY
        #[arg(short, long, value_name = "NAME")]
        project: Option<Project>,
    },
    /// List the projects that have open tasks
    Projects {
        /// List the finished projects too
        #[arg(long)]
        all: bool,
    },
    /// Decide when to do each new or stale task, with one key each
    Triage {
        #[command(flatten)]
        scope: Scope,
    },
    /// Open a full-screen view of the open tasks, with the keys of triage
    Ui {
        #[command(flatten)]
        scope: Scope,
    },
    /// Show everything about a task: its link, deadline, project, state and plan
    Show {
        /// The number at the start of a row, such as 3
        #[arg(value_name = "TASK")]
        item_ref: ItemRef,
    },
    /// Copy a task's link to the clipboard, such as the full path of its file
    Copy {
        /// The number at the start of a row, such as 3
        #[arg(value_name = "TASK")]
        item_ref: ItemRef,
    },
    /// Change a task's title, link, deadline or project
    #[command(group = ArgGroup::new("change")
        .args(["due", "no_due", "project", "no_project", "title", "link", "no_link"])
        .required(true)
        .multiple(true))]
    Edit {
        /// Task numbers, such as 3 5 8, or - to read them from a pipe
        #[arg(value_name = "TASK", required = true)]
        tasks: Vec<Target>,
        /// The deadline: today, tomorrow, a weekday, 3d or YYYY-MM-DD
        #[arg(long, value_name = "WHEN")]
        due: Option<When>,
        /// Remove the deadline
        #[arg(long, conflicts_with = "due")]
        no_due: bool,
        /// Move it to a project, which is one word
        #[arg(short, long, value_name = "NAME")]
        project: Option<Project>,
        /// Take it out of its project
        #[arg(long, conflicts_with = "project")]
        no_project: bool,
        /// Give it a new title
        #[arg(long)]
        title: Option<String>,
        /// Link it to a row ID, a file, a folder or a URL
        #[arg(long)]
        link: Option<String>,
        /// Remove the link
        #[arg(long, conflicts_with = "link")]
        no_link: bool,
    },
    /// Hide a task until a day, unless its deadline comes first
    Snooze {
        /// The number at the start of a row, such as 3, or - to read several from a pipe
        #[arg(value_name = "TASK")]
        task: Target,
        /// Tomorrow, a weekday, 3d or YYYY-MM-DD
        #[arg(default_value = DEFAULT_SNOOZE)]
        when: When,
    },
    /// Hold a task until a person, an event or another task is ready
    Wait {
        /// The number at the start of a row, such as 3, or - to read several from a pipe
        #[arg(value_name = "TASK")]
        task: Target,
        /// Such as "Sam", or a task that ends the wait when it is done: its number, or the row
        /// ID that it links to
        who: String,
    },
    /// Mark a task as in progress, and end its snooze or wait
    Start {
        /// Task numbers, such as 3 5 8, or - to read them from a pipe
        #[arg(value_name = "TASK", required = true)]
        tasks: Vec<Target>,
    },
    /// Complete a task
    Done {
        /// Task numbers, such as 3 5 8, or - to read them from a pipe
        #[arg(value_name = "TASK", required = true)]
        tasks: Vec<Target>,
        /// Move its plan to the trash too: the file, or the folder with everything in it
        #[arg(long)]
        trash: bool,
    },
    /// Bring back a finished task, such as one marked done by mistake
    Reopen {
        /// Task numbers, such as 3 5 8, or - to read them from a pipe
        #[arg(value_name = "TASK", required = true)]
        tasks: Vec<Target>,
    },
    /// Remove a task for good, without asking (for finished work, use `done`)
    Delete {
        /// Task numbers, such as 3 5 8
        #[arg(value_name = "TASK", required = true, value_parser = typed_ref)]
        tasks: Vec<ItemRef>,
    },
    /// Choose the folders that hold your markdown plans
    Source {
        #[command(subcommand)]
        command: SourceCommand,
    },
    /// Print every task and doc as JSON, for a backup
    Export,
    /// Restore an export, when there are no tasks yet
    Import {
        /// A file from `donna export`, or - for stdin
        file: PathBuf,
    },
}

#[derive(Subcommand)]
enum SourceCommand {
    /// List the sources
    List,
    /// Add a source
    Add {
        #[command(subcommand)]
        kind: NewSource,
    },
    /// Take a source off the list. Its files do not change
    Remove {
        /// The name that `donna source list` prints, or the path
        name: String,
    },
}

#[derive(Subcommand)]
enum NewSource {
    /// Add a folder of markdown plans
    Folder {
        /// The path of the folder. The folders inside it count too
        path: String,
    },
}

/// How `donna -h` groups the commands. Clap can only print them as one list.
const COMMAND_GROUPS: [(&str, &[&str]); 5] = [
    ("See", &["next", "list", "find", "show", "copy", "history", "projects", "ui"]),
    ("Decide", &["plan", "triage", "today", "soon", "later", "snooze", "wait"]),
    ("Work", &["start", "done", "reopen", "rank"]),
    ("Change", &["add", "edit", "delete"]),
    ("Data", &["source", "export", "import"]),
];

/// The command line, with the help that the derive can't describe.
fn command() -> clap::Command {
    let mut command = Cli::command();
    for name in ["plan", "triage", "ui"] {
        // They refuse --json, so their help must not offer it.
        let json = Arg::new("json").long("json").action(ArgAction::SetTrue).hide(true);
        command = command.mut_subcommand(name, |sub| sub.arg(json));
    }
    let styles = command.get_styles();
    let (header, literal) = (styles.get_header(), styles.get_literal());
    let mut help = "{about}\n\n{usage-heading} {usage}\n\n\
                    With no command, donna shows what needs attention today.\n"
        .to_owned();
    for (group, names) in COMMAND_GROUPS {
        help += &format!("\n{header}{group}:{header:#}\n");
        for name in names {
            let about = command.find_subcommand(name).and_then(|sub| sub.get_about());
            let about = about.map(ToString::to_string).unwrap_or_default();
            help += &format!("  {literal}{name:<10}{literal:#}{about}\n");
        }
    }
    help += &format!("\n{header}Options:{header:#}\n{{options}}");
    command.help_template(help)
}

/// Exit codes: 0 success, 1 failure, 2 bad usage (from clap).
fn main() -> ExitCode {
    let cli = Cli::from_arg_matches(&command().get_matches()).unwrap_or_else(|e| e.exit());
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        // The reader closed the pipe, as `head` does. That is not a failure.
        Err(e) if is_broken_pipe(&e) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("donna: {e:#}");
            ExitCode::FAILURE
        }
    }
}

/// The project to show or to rank in, from before or after the command name.
fn scope(cli: &mut Cli) -> Option<Project> {
    let before = cli.scope.project.take();
    let has_task = match &cli.command {
        Some(Command::Today { tasks, .. }) => !tasks.is_empty(),
        Some(Command::Next { item_ref, .. }) => item_ref.is_some(),
        _ => false,
    };
    let after = match &mut cli.command {
        None => None,
        Some(Command::Today { .. } | Command::Next { .. }) if before.is_some() && has_task => {
            let message = "--project only filters the list, so it can't be used with a task";
            Cli::command().error(ErrorKind::ArgumentConflict, message).exit()
        }
        Some(
            Command::Today { scope, .. }
            | Command::Next { scope, .. }
            | Command::List { scope, .. }
            | Command::Find { scope, .. }
            | Command::History { scope, .. }
            | Command::Plan { scope }
            | Command::Triage { scope }
            | Command::Ui { scope },
        ) => scope.project.take(),
        Some(Command::Rank { project, .. }) => project.take(),
        Some(_) if before.is_some() => {
            let message = "before a command, --project works only with today, next, list, find, history, \
                           plan, triage, ui and rank";
            Cli::command().error(ErrorKind::ArgumentConflict, message).exit()
        }
        Some(_) => None,
    };
    if before.is_some() && after.is_some() {
        let message = "--project can be used only once";
        Cli::command().error(ErrorKind::ArgumentConflict, message).exit()
    }
    before.or(after)
}

fn run(mut cli: Cli) -> Result<()> {
    let project = scope(&mut cli);
    let project = project.as_ref();
    let mut out = io::stdout().lock();
    let interactive = io::stdin().is_terminal() && out.is_terminal();
    let asks = match cli.command {
        Some(Command::Triage { .. }) => Some("triage"),
        Some(Command::Plan { .. }) => Some("plan"),
        Some(Command::Ui { .. }) => Some("ui"),
        _ => None,
    };
    if let Some(name) = asks {
        if cli.json {
            let message = format!("{name} waits for keys, so it cannot be used with --json");
            Cli::command().error(ErrorKind::ArgumentConflict, message).exit();
        }
        if !interactive {
            bail!("{name} needs a terminal");
        }
    }
    let style = Style::from_env();
    // The style of a one-line result, or `None` for JSON.
    let text = (!cli.json).then_some(style);
    let paths = Paths::from_env()?;
    if let Some(Command::Source { command }) = cli.command {
        return change_sources(&mut out, &paths, command, text);
    }
    let mut app = App::open(&paths)?;
    // An import needs an empty database, and an export must not change anything.
    if !matches!(cli.command, Some(Command::Export | Command::Import { .. })) {
        for warning in app.scan(&paths)? {
            eprintln!("donna: warning: {warning}");
        }
    }

    let default = Command::Today { tasks: Vec::new(), scope: Scope { project: None } };
    match cli.command.unwrap_or(default) {
        Command::Add { title, link, due, flags, project } if title == "-" => {
            // Before the batch, as in `Targets::read`.
            let titles = read_titles(&read_pipe()?);
            if titles.is_empty() {
                bail!("no title in the input");
            }
            let entries = app.add_all(&titles, link.as_deref(), due, flags.choice(), project)?;
            match text {
                Some(style) => {
                    for entry in &entries {
                        print::result(&mut out, "Added", entry, style)?;
                    }
                }
                None => writeln!(out, "{}", json!({ "items": entries }))?,
            }
        }
        Command::Add { title, link, due, flags, project } => {
            let entry = app.add(&title, link.as_deref(), due, flags.choice(), project)?;
            write_result(&mut out, text, "Added", &entry)?;
        }
        Command::Today { tasks, .. } if tasks.is_empty() => {
            write_today(&mut out, &app, project, cli.json, style)?
        }
        Command::Today { tasks, .. } => choose(&mut out, &mut app, text, tasks, Choice::Today)?,
        Command::Soon { tasks } => choose(&mut out, &mut app, text, tasks, Choice::Soon)?,
        Command::Later { tasks } => choose(&mut out, &mut app, text, tasks, Choice::Later)?,
        Command::Next { item_ref, .. } => {
            if let Some(item_ref) = item_ref {
                app.put_first(&item_ref)?;
            }
            write_next(&mut out, &app, project, cli.json, style)?;
        }
        Command::History { all, .. } => {
            write_history(&mut out, &app, project, all, cli.json, style)?
        }
        Command::List { all, .. } => match project {
            Some(project) => write_project(&mut out, &app, project, all, cli.json, style)?,
            None => write_list(&mut out, &app, all, cli.json, style)?,
        },
        Command::Find { words, all, .. } => {
            let found = app.find(&words.join(" "), project)?;
            if cli.json {
                let done = found.done.iter().filter(|_| all);
                let items: Vec<_> = found.open.iter().chain(done).collect();
                writeln!(out, "{}", json!({ "items": items }))?;
            } else {
                print::found(&mut out, &found, project, all, style)?;
            }
        }
        Command::Rank { item_ref, place, .. } => {
            app.move_to(&item_ref, place, project)?;
            // The numbers of other items change too, so show the whole list.
            match project {
                Some(project) => write_project(&mut out, &app, project, false, cli.json, style)?,
                None => write_today(&mut out, &app, None, cli.json, style)?,
            }
        }
        Command::Projects { all } => {
            let projects = app.projects(all)?;
            if cli.json {
                writeln!(out, "{}", json!(projects))?;
            } else {
                print::projects(&mut out, &projects, style)?;
            }
        }
        Command::Plan { .. } => plan(&mut app, &mut Terminal, &mut out, project, style)?,
        Command::Triage { .. } => walk(&mut app, &mut Terminal, &mut out, project, style)?,
        Command::Ui { .. } => ui::run(&mut app, &paths, project, style)?,
        Command::Show { item_ref } => {
            let entry = app.show(&item_ref)?;
            let plans = app.plans(&entry.item)?;
            if cli.json {
                let mut entry = json!(entry);
                if let (Value::Object(entry), Value::Object(plans)) = (&mut entry, json!(plans)) {
                    entry.extend(plans);
                }
                writeln!(out, "{entry}")?;
            } else {
                print::details(&mut out, &entry, style)?;
                if let Some(plans) = plans {
                    print::plans(&mut out, &entry.item, &plans, style)?;
                }
            }
        }
        Command::Copy { item_ref } => {
            let link = app.link(&item_ref)?;
            if let Err(e) = clipboard::copy(&link) {
                if !cli.json {
                    // It can still be selected by hand.
                    writeln!(out, "{link}")?;
                }
                return Err(e);
            }
            if cli.json {
                writeln!(out, "{}", json!({ "copied": link }))?;
            } else {
                writeln!(out, "Copied {link}")?;
            }
        }
        Command::Edit { tasks, due, no_due, project, no_project, title, link, no_link } => {
            let is_one = matches!(tasks[..], [Target::Task(_)]);
            if !is_one && (title.is_some() || link.is_some()) {
                let message = "--title and --link work on one task at a time";
                Cli::command().error(ErrorKind::ArgumentConflict, message).exit();
            }
            let due = if no_due { Some(Due::Clear) } else { due.map(Due::On) };
            let filing = if no_project { Some(Filing::Out) } else { project.map(Filing::In) };
            let link = if no_link { Some(Link::Clear) } else { link.map(Link::To) };
            let changes = Changes { due, filing, title, link };
            let targets = Targets::read(tasks)?;
            let set = |app: &mut App, item_ref: &ItemRef| app.set(item_ref, changes.clone());
            let entries = targets.change(|refs| app.each(refs, set))?;
            write_results(&mut out, text, "Edited", &targets, &entries)?;
        }
        Command::Snooze { task, when } => {
            let targets = Targets::read(vec![task])?;
            let snooze = |app: &mut App, item_ref: &ItemRef| app.snooze(item_ref, when);
            let entries = targets.change(|refs| app.each(refs, snooze))?;
            write_results(&mut out, text, "Snoozed", &targets, &entries)?;
        }
        Command::Wait { task, who } => {
            let targets = Targets::read(vec![task])?;
            let wait = |app: &mut App, item_ref: &ItemRef| app.wait(item_ref, &who);
            let entries = targets.change(|refs| app.each(refs, wait))?;
            write_results(&mut out, text, "Waiting", &targets, &entries)?;
            out.flush()?;
            for entry in &entries {
                if let Some(warning) = app.wait_warning(&entry.item)? {
                    eprintln!("donna: warning: {warning}");
                }
            }
        }
        Command::Start { tasks } => {
            let targets = Targets::read(tasks)?;
            let entries = targets.change(|refs| app.each(refs, App::start))?;
            write_results(&mut out, text, "Started", &targets, &entries)?;
        }
        Command::Done { tasks, trash } => {
            if trash && !matches!(tasks[..], [Target::Task(_)]) {
                let message = "--trash moves files, so it works on one task that you type";
                Cli::command().error(ErrorKind::ArgumentConflict, message).exit();
            }
            let targets = Targets::read(tasks)?;
            let finished = targets.change(|refs| match refs {
                [item_ref] if trash => app.trash(item_ref),
                refs => app.done(refs),
            })?;
            match text {
                Some(style) => print::finished(&mut out, &finished, 0, style)?,
                None => writeln!(out, "{}", targets.json(json!(finished)))?,
            }
        }
        Command::Reopen { tasks } => {
            let targets = Targets::read(tasks)?;
            let reopened = targets.change(|refs| app.reopen(refs))?;
            match text {
                Some(style) => print::reopened(&mut out, &reopened, style)?,
                None => writeln!(out, "{}", targets.json(json!(reopened)))?,
            }
        }
        Command::Delete { tasks } => {
            let targets = Targets::typed(tasks);
            let deleted = targets.change(|refs| app.delete(refs))?;
            match text {
                Some(style) => print::deleted(&mut out, &deleted, style)?,
                None => writeln!(out, "{}", targets.json(json!(deleted)))?,
            }
            out.flush()?;
            for warning in &deleted.warnings {
                eprintln!("donna: warning: {warning}");
            }
        }
        Command::Source { .. } => unreachable!("it ran before the database was opened"),
        Command::Export => {
            writeln!(out, "{}", serde_json::to_string_pretty(&app.export()?)?)?;
            // Else a full disk could go unnoticed.
            out.flush()?;
        }
        Command::Import { file } => {
            let count = app
                .import(&read_input(&file)?)
                .with_context(|| format!("could not import {}", file.display()))?;
            if cli.json {
                writeln!(out, "{}", json!({ "imported": count }))?;
            } else {
                writeln!(out, "Imported {count} {}", if count == 1 { "task" } else { "tasks" })?;
            }
        }
    }
    Ok(())
}

/// `style` is `None` for JSON.
fn change_sources(
    out: &mut impl Write,
    paths: &Paths,
    command: SourceCommand,
    style: Option<Style>,
) -> Result<()> {
    let mut sources = Sources::open(&paths.sources)?;
    let (result, folder) = match command {
        SourceCommand::List => {
            match style {
                Some(style) => print::sources(out, sources.folders(), style)?,
                None => writeln!(out, "{}", json!({ "folders": sources.folders() }))?,
            }
            return Ok(());
        }
        SourceCommand::Add { kind: NewSource::Folder { path } } => {
            ("Added", sources.add_folder(&path)?)
        }
        SourceCommand::Remove { name } => ("Removed", sources.remove(&name)?),
    };
    match style {
        Some(_) => writeln!(out, "{result} {}", folder.path.display())?,
        None => writeln!(out, "{}", json!(folder))?,
    }
    Ok(())
}

fn write_today(
    out: &mut impl Write,
    app: &App,
    project: Option<&Project>,
    json: bool,
    style: Style,
) -> Result<()> {
    let done = app.history(project, Some(1))?.entries.into_iter().map(|(_, entry)| entry);
    let done: Vec<_> = done.collect();
    if json {
        writeln!(out, "{}", json!({ "items": app.today(project)?, "done": done }))?;
        return Ok(());
    }
    // The other groups are counted below the ones that need attention.
    let mut entries = app.list(project)?;
    let is_today = |group| group == Group::Today;
    if !entries.iter().any(|entry| entry.group().is_some_and(is_today)) {
        let state = if done.is_empty() { "planned" } else { "left" };
        writeln!(out, "  Nothing is {state} for today{}.", print::scope(project))?;
        if !(entries.is_empty() && done.is_empty()) {
            writeln!(out)?;
        }
    }
    // TODAY is the first group.
    let today = entries.iter().filter(|entry| entry.group().is_some_and(is_today)).count();
    entries.splice(today..today, done);
    print::groups(out, &entries, is_today, project, style)?;
    Ok(())
}

fn write_next(
    out: &mut impl Write,
    app: &App,
    project: Option<&Project>,
    json: bool,
    style: Style,
) -> Result<()> {
    let entries = app.today(project)?;
    if json {
        writeln!(out, "{}", json!(entries.first()))?;
    } else if let Some((first, rest)) = entries.split_first() {
        print::next(out, first, rest, style)?;
    } else {
        let is_done = !app.history(project, Some(1))?.entries.is_empty();
        let state = if is_done { "left" } else { "planned" };
        let flag = project.map(|project| format!(" -p {project}")).unwrap_or_default();
        let scope = print::scope(project);
        writeln!(out, "  Nothing is {state} for today{scope}. To choose: donna plan{flag}")?;
    }
    Ok(())
}

fn write_history(
    out: &mut impl Write,
    app: &App,
    project: Option<&Project>,
    all: bool,
    json: bool,
    style: Style,
) -> Result<()> {
    let history = app.history(project, (!all).then_some(HISTORY_DAYS))?;
    if json {
        let items: Vec<_> = history.entries.iter().map(|(_, entry)| entry).collect();
        writeln!(out, "{}", json!({ "items": items }))?;
        return Ok(());
    }
    if history.entries.is_empty() {
        let scope = print::scope(project);
        if all {
            writeln!(out, "  Nothing is finished{scope}.")?;
        } else {
            writeln!(out, "  Nothing was finished in the last {HISTORY_DAYS} days{scope}.")?;
        }
    }
    print::history(out, &history, project, style)?;
    Ok(())
}

fn write_list(out: &mut impl Write, app: &App, all: bool, json: bool, style: Style) -> Result<()> {
    let mut entries = app.list(None)?;
    if json {
        // JSON has no counts, so it leaves out only what is hidden on purpose.
        entries.retain(|entry| all || entry.group() != Some(Group::Snoozed));
        writeln!(out, "{}", json!({ "items": entries }))?;
    } else if entries.is_empty() {
        writeln!(out, "  Nothing is open.")?;
    } else {
        let shown = |group| all || !matches!(group, Group::Later | Group::Snoozed);
        print::groups(out, &entries, shown, None, style)?;
    }
    Ok(())
}

fn write_project(
    out: &mut impl Write,
    app: &App,
    project: &Project,
    all: bool,
    json: bool,
    style: Style,
) -> Result<()> {
    let mut entries = app.project_list(project)?;
    if json {
        entries.retain(|entry| all || entry.group() != Some(Group::Snoozed));
        writeln!(out, "{}", json!({ "items": entries }))?;
    } else if entries.is_empty() {
        writeln!(out, "  Nothing is open{}.", print::scope(Some(project)))?;
    } else {
        print::project(out, &entries, project, all, style)?;
    }
    Ok(())
}

/// Reads a file, or stdin for `-`.
fn read_input(file: &Path) -> Result<String> {
    if file == Path::new("-") {
        return io::read_to_string(io::stdin()).context("could not read stdin");
    }
    std::fs::read_to_string(file).with_context(|| format!("could not read {}", file.display()))
}

fn write_result(
    out: &mut impl Write,
    style: Option<Style>,
    result: &str,
    entry: &Entry,
) -> io::Result<()> {
    match style {
        Some(style) => print::result(out, result, entry, style),
        None => writeln!(out, "{}", json!(entry)),
    }
}

fn write_results(
    out: &mut impl Write,
    style: Option<Style>,
    result: &str,
    targets: &Targets,
    entries: &[Entry],
) -> io::Result<()> {
    let Some(style) = style else {
        return writeln!(out, "{}", targets.json(json!({ "items": entries })));
    };
    entries.iter().try_for_each(|entry| print::result(out, result, entry, style))
}

/// Chooses when to do some tasks.
fn choose(
    out: &mut impl Write,
    app: &mut App,
    style: Option<Style>,
    tasks: Vec<Target>,
    choice: Choice,
) -> Result<()> {
    let targets = Targets::read(tasks)?;
    let choose = |app: &mut App, item_ref: &ItemRef| app.choose(item_ref, choice);
    let entries = targets.change(|refs| app.each(refs, choose))?;
    write_results(out, style, "Set", &targets, &entries)?;
    Ok(())
}

fn is_broken_pipe(error: &anyhow::Error) -> bool {
    error.downcast_ref::<io::Error>().is_some_and(|e| e.kind() == io::ErrorKind::BrokenPipe)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_definition_is_valid() {
        command().debug_assert();
    }

    #[test]
    fn the_help_groups_every_command_once() {
        let command = Cli::command();
        let mut actual: Vec<_> = command.get_subcommands().map(|sub| sub.get_name()).collect();
        let mut grouped: Vec<_> =
            COMMAND_GROUPS.iter().flat_map(|(_, names)| names.iter().copied()).collect();
        actual.sort_unstable();
        grouped.sort_unstable();
        assert_eq!(grouped, actual);
    }

    #[test]
    fn the_help_describes_everything() {
        /// Checks the commands inside a command, such as `source add folder`.
        fn check_inner(command: &clap::Command) {
            for sub in command.get_subcommands().filter(|sub| sub.get_name() != "help") {
                assert!(sub.get_about().is_some(), "{}", sub.get_name());
                for arg in sub.get_arguments().filter(|arg| !arg.is_hide_set()) {
                    assert!(arg.get_help().is_some(), "{}: {}", sub.get_name(), arg.get_id());
                }
                check_inner(sub);
            }
        }
        let mut command = command();
        command.build();
        check_inner(&command);
        for sub in command.get_subcommands_mut().filter(|sub| sub.get_name() != "help") {
            let name = sub.get_name().to_owned();
            assert!(sub.get_about().is_some(), "{name}");
            for arg in sub.get_arguments().filter(|arg| !arg.is_hide_set()) {
                assert!(arg.get_help().is_some(), "{name}: {}", arg.get_id());
            }
            let help = sub.render_long_help().to_string();
            // Lists and docs say "task".
            assert!(!help.contains("item") && !help.contains("REF"), "{help}");
            let asks = ["plan", "triage", "ui"].contains(&&*name);
            assert_eq!(help.contains("--json"), !asks, "{help}");
        }
    }
}
