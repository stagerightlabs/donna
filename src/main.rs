use anyhow::Result;
use clap::{CommandFactory, Parser};

/// What needs attention now, and why.
#[derive(Parser)]
#[command(name = "donna", version)]
struct Cli {}

fn main() -> Result<()> {
    Cli::parse();
    Cli::command().print_help()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }
}
