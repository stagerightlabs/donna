//! Shows a file in another program.

use std::io::ErrorKind;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};

/// Runs the viewer, or the pager when the viewer is not installed, and waits for it.
/// Returns false when neither program is installed.
///
/// No shell runs, so a path needs no quotes. The pager is split at spaces,
/// because `$PAGER` often holds arguments, as in `less -R`.
pub fn view(viewer: &[String], pager: Option<&str>, path: &Path) -> Result<bool> {
    let viewer = viewer.iter().map(String::as_str).collect();
    let pager = pager.unwrap_or_default().split_whitespace().collect();
    for command in [viewer, pager] {
        if run(command, path)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn run(command: Vec<&str>, path: &Path) -> Result<bool> {
    let Some((program, args)) = command.split_first() else {
        return Ok(false);
    };
    match Command::new(program).args(args).arg(path).status() {
        Ok(status) if status.success() => Ok(true),
        Ok(status) => bail!("{program} failed ({status})"),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e).with_context(|| format!("could not start {program}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MISSING: &str = "donna-test-no-such-program";

    /// A viewer that writes its arguments to `log`, one on each line.
    fn stub(log: &Path) -> Vec<String> {
        let script = format!("printf '%s\\n' \"$@\" > '{}'", log.display());
        ["sh", "-c", &script, "stub", "--flag"].map(String::from).to_vec()
    }

    #[test]
    fn passes_the_path_as_one_argument() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let path = Path::new("/tmp/my plan; $(touch x).md");
        assert!(view(&stub(&log), None, path).unwrap());
        let args = std::fs::read_to_string(&log).unwrap();
        assert_eq!(args, format!("--flag\n{}\n", path.display()));
    }

    #[test]
    fn falls_back_to_the_pager() {
        let missing = [MISSING.to_string()];
        let file = Path::new("Cargo.toml");
        assert!(view(&missing, Some("test -f"), file).unwrap());
        for pager in [None, Some(" "), Some(MISSING)] {
            assert!(!view(&missing, pager, file).unwrap(), "{pager:?}");
        }
        assert!(view(&["false".into()], Some("true"), file).is_err());
    }
}
