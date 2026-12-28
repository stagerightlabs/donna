//! Puts text on the clipboard.

use std::io::{ErrorKind, Write};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, anyhow, bail};

/// A program that copies its stdin, and its arguments.
type Program = (&'static str, &'static [&'static str]);

const WAYLAND: &[Program] = &[("wl-copy", &["--type", "text/plain"])];
const X11: &[Program] =
    &[("xclip", &["-selection", "clipboard"]), ("xsel", &["--clipboard", "--input"])];
const MACOS: &[Program] = &[("pbcopy", &[])];

/// Uses the first program that works. The escape code for the clipboard needs no program, but
/// tmux can be set to ignore it.
pub fn copy(text: &str) -> Result<()> {
    let is_set = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    let programs = if cfg!(target_os = "macos") {
        MACOS.to_vec()
    } else {
        // Wayland desktops usually run X11 programs too.
        let wayland = WAYLAND.iter().filter(|_| is_set("WAYLAND_DISPLAY"));
        wayland.chain(X11.iter().filter(|_| is_set("DISPLAY"))).copied().collect()
    };
    if programs.is_empty() {
        bail!("there is no desktop session here, so there is no clipboard");
    }
    let mut failure = None;
    for program in programs {
        match run(program, text) {
            Ok(true) => return Ok(()),
            Ok(false) => {}
            // The first one fits the desktop best, so its error says the most.
            Err(e) => failure = failure.or(Some(e)),
        }
    }
    Err(failure.unwrap_or_else(|| {
        anyhow!("no clipboard program found. Install wl-clipboard (Wayland) or xclip (X11).")
    }))
}

/// Returns false when the program is not installed.
fn run((name, args): Program, text: &str) -> Result<bool> {
    let child = Command::new(name)
        .args(args)
        .stdin(Stdio::piped())
        // Most of them leave a process behind that serves the clipboard. With our output, that
        // process would keep a pipe open, and the program on the other side would never finish.
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let mut child = match child {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        child => child.with_context(|| format!("could not run {name}"))?,
    };
    let written = child.stdin.take().map(|mut stdin| stdin.write_all(text.as_bytes()));
    // Its exit code says more than a pipe that it closed early.
    let status = child.wait()?;
    if !status.success() {
        bail!("{name} could not copy to the clipboard ({status})");
    }
    match written {
        // Without the original error, or `main` would take it for a closed pipe on our own
        // output, and end without a word.
        Some(Err(e)) if e.kind() == ErrorKind::BrokenPipe => {
            bail!("{name} stopped before it had the whole text")
        }
        written => written.transpose()?,
    };
    Ok(true)
}
