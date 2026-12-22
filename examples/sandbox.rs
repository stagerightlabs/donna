//! Fills a folder with invented data, to try Donna by hand.

use std::path::PathBuf;

use anyhow::Result;
use clap::Parser;
use donna::fixtures;
use jiff::ZonedDateTime;

#[derive(Parser)]
struct Args {
    /// An empty or new folder, or an earlier sandbox, which is replaced
    dir: PathBuf,
    /// The same seed on the same day gives the same tasks
    #[arg(long, default_value_t = 1)]
    seed: u64,
    /// The number of tasks. The named cases are always there.
    #[arg(long, default_value_t = 22)]
    tasks: usize,
}

fn main() -> Result<()> {
    let args = Args::parse();
    let count = fixtures::write(&args.dir, args.seed, args.tasks, &ZonedDateTime::now())?;
    eprintln!("Wrote {count} tasks. To use them:");
    // Single quotes keep any path safe to paste into a shell.
    let dir = args.dir.canonicalize()?.display().to_string().replace('\'', r"'\''");
    println!("export DONNA_HOME='{dir}'");
    Ok(())
}
