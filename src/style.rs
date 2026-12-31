//! How text output looks: emphasis, and how wide a line can be.

use std::io::IsTerminal;

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Wider lines would put the notes too far from their titles.
const MAX_WIDTH: usize = 100;
const DEFAULT_WIDTH: usize = 80;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    emphasis: bool,
    /// The columns in a line, or `None` when nothing should be cut.
    pub width: Option<usize>,
}

impl Style {
    pub fn new(emphasis: bool, width: Option<usize>) -> Self {
        Self { emphasis, width }
    }

    /// The style for stdout. A pipe or a file gets plain text, and all of it.
    pub fn from_env() -> Self {
        if !std::io::stdout().is_terminal() {
            return Self::new(false, None);
        }
        let no_color = std::env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty());
        // Some terminals report a width of 0 when they do not know it.
        let width = match crossterm::terminal::size() {
            Ok((columns, _)) if columns > 0 => usize::from(columns),
            _ => DEFAULT_WIDTH,
        };
        Self::new(!no_color, Some(width.min(MAX_WIDTH)))
    }

    /// The style for text that starts after `columns` spaces.
    pub fn indented(self, columns: usize) -> Self {
        Self { width: self.width.map(|width| width.saturating_sub(columns)), ..self }
    }

    /// The same emphasis, for lines of `columns`.
    pub fn with_width(self, columns: usize) -> Self {
        Self { width: Some(columns), ..self }
    }

    pub fn bold(self, text: &str) -> String {
        self.wrap("1", text)
    }

    pub fn dim(self, text: &str) -> String {
        self.wrap("2", text)
    }

    pub fn red(self, text: &str) -> String {
        self.wrap("31", text)
    }

    fn wrap(self, code: &str, text: &str) -> String {
        if self.emphasis && !text.is_empty() {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }
}

/// The columns that `text` takes in a terminal. Measure before adding emphasis.
pub fn width(text: &str) -> usize {
    text.width()
}

/// Cuts `text` to at most `columns`, with `…` in place of what is lost.
pub fn fit(text: &str, columns: usize) -> String {
    if width(text) <= columns {
        return text.to_owned();
    }
    if columns == 0 {
        return String::new();
    }
    let mut used = 0;
    let kept: String = text
        .chars()
        .take_while(|c| {
            used += c.width().unwrap_or(0);
            used < columns
        })
        .collect();
    format!("{}…", kept.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_only_text_that_is_too_wide() {
        assert_eq!(fit("kite", 4), "kite");
        assert_eq!(fit("kites", 4), "kit…");
        assert_eq!(fit("a kite", 3), "a…");
        assert_eq!(fit("kite", 1), "…");
        assert_eq!(fit("kite", 0), "");
    }

    #[test]
    fn a_wide_character_is_never_split() {
        assert_eq!(width("凧凧凧"), 6);
        assert_eq!(fit("凧凧凧", 6), "凧凧凧");
        assert_eq!(fit("凧凧凧", 5), "凧凧…");
        assert_eq!(fit("凧凧凧", 4), "凧…");
    }

    #[test]
    fn plain_text_has_no_escape_codes() {
        assert_eq!(Style::new(false, None).red("late"), "late");
        assert_eq!(Style::new(true, None).red("late"), "\x1b[31mlate\x1b[0m");
        assert_eq!(Style::new(true, None).red(""), "");
    }
}
