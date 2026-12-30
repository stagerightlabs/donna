//! Moves files to the trash of the desktop, so they can be restored. It never deletes a file.

use std::io::ErrorKind;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, anyhow, bail};

use crate::app::one_line;

/// A program that takes a path after its arguments. The path is absolute, so it can't look like
/// a flag.
type Program = (&'static str, &'static [&'static str]);

const PROGRAMS: &[Program] = if cfg!(target_os = "macos") {
    &[("trash", &[])]
} else {
    &[("gio", &["trash"]), ("trash-put", &[])]
};

/// Moves a file or a whole folder to the trash with the first program that works.
pub fn trash(path: &Path) -> Result<()> {
    let mut failure = None;
    for program in PROGRAMS {
        match run(*program, path) {
            Ok(true) => return Ok(()),
            Ok(false) => {}
            Err(e) => failure = failure.or(Some(e)),
        }
    }
    let install = if cfg!(target_os = "macos") {
        "This needs the command trash, which is in macOS 15."
    } else {
        "Install gio, which is in GLib, or trash-cli."
    };
    Err(failure.unwrap_or_else(|| anyhow!("no program for the trash found. {install}")))
}

/// Returns false when the program is not installed.
fn run((name, args): Program, path: &Path) -> Result<bool> {
    let output = match Command::new(name).args(args).arg(path).stdin(Stdio::null()).output() {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        output => output.with_context(|| format!("could not run {name}"))?,
    };
    if !output.status.success() {
        let error = one_line(&String::from_utf8_lossy(&output.stderr));
        bail!("{name} could not move {} to the trash ({}) {error}", path.display(), output.status);
    }
    // The item is finished after this, so make sure.
    if path.symlink_metadata().is_ok() {
        bail!("{name} reported no error, but {} is still there", path.display());
    }
    Ok(true)
}
