//! Reads single keys from the terminal.

use std::io::Write;

use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode};

use crate::clipboard;
use crate::walk::Input;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Key {
    Char(char),
    Enter,
    Backspace,
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    Escape,
    /// Ctrl-C or Ctrl-D, which send no signal in raw mode.
    Interrupt,
    Other,
}

impl From<KeyEvent> for Key {
    fn from(event: KeyEvent) -> Self {
        let shortcut = event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        match event.code {
            KeyCode::Char('c' | 'd') if event.modifiers.contains(KeyModifiers::CONTROL) => {
                Self::Interrupt
            }
            KeyCode::Char(_) if shortcut => Self::Other,
            KeyCode::Char(c) => Self::Char(c),
            KeyCode::Enter => Self::Enter,
            KeyCode::Backspace => Self::Backspace,
            KeyCode::Up => Self::Up,
            KeyCode::Down => Self::Down,
            KeyCode::PageUp => Self::PageUp,
            KeyCode::PageDown => Self::PageDown,
            KeyCode::Home => Self::Home,
            KeyCode::End => Self::End,
            KeyCode::Esc => Self::Escape,
            _ => Self::Other,
        }
    }
}

/// Raw mode, until this is dropped. An error or a panic drops it too.
struct RawMode;

impl RawMode {
    fn start() -> Result<Self> {
        enable_raw_mode()?;
        Ok(Self)
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        // There is nobody left to tell when this fails.
        let _ = disable_raw_mode();
    }
}

/// The terminal is in raw mode only while this waits for a key, so all printing is normal.
pub struct Terminal;

impl Input for Terminal {
    fn key(&mut self) -> Result<Key> {
        let _raw = RawMode::start()?;
        read_key()
    }

    /// Reads keys, not a line from stdin: keys typed early can already be in the event queue,
    /// where a line would miss them and the next question would take them as answers.
    fn line(&mut self, out: &mut dyn Write, prompt: &str) -> Result<Option<String>> {
        let mut text = String::new();
        let entered = {
            let _raw = RawMode::start()?;
            loop {
                // Draw the whole line again, so a wide character needs no special case.
                write!(out, "\r\x1b[K{prompt}{text}")?;
                out.flush()?;
                match read_key()? {
                    Key::Char(c) => text.push(c),
                    Key::Backspace => _ = text.pop(),
                    Key::Enter => break true,
                    Key::Escape | Key::Interrupt => break false,
                    _ => {}
                }
            }
        };
        writeln!(out)?;
        Ok(entered.then_some(text))
    }

    fn copy(&mut self, text: &str) -> Result<()> {
        clipboard::copy(text)
    }
}

fn read_key() -> Result<Key> {
    loop {
        if let Event::Key(event) = event::read()?
            && event.kind != KeyEventKind::Release
        {
            return Ok(event.into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_are_not_plain_letters() {
        let key = |code, modifiers| Key::from(KeyEvent::new(code, modifiers));
        assert_eq!(key(KeyCode::Char('d'), KeyModifiers::NONE), Key::Char('d'));
        assert_eq!(key(KeyCode::Char('d'), KeyModifiers::CONTROL), Key::Interrupt);
        assert_eq!(key(KeyCode::Char('n'), KeyModifiers::ALT), Key::Other);
        assert_eq!(key(KeyCode::Left, KeyModifiers::NONE), Key::Other);
    }
}
