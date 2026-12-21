//! `dmenu`: filter newline-separated items from stdin and print the selection
//! to stdout. The TUI reads and renders through `/dev/tty`, so stdout contains
//! nothing except the chosen item and its newline.

use std::io::{self, Read, Write};

use crate::error::{Error, Result};
use crate::modes::{Item, Mode};
use crate::search::fuzzy::FuzzyMatcher;

/// The `dmenu` launcher mode.
#[derive(Debug)]
pub struct DmenuMode {
    items: Vec<Item>,
}

impl DmenuMode {
    /// Read items from stdin. Invalid UTF-8 is reported as an I/O error.
    pub fn from_stdin() -> io::Result<Self> {
        let stdin = io::stdin();
        let mut lock = stdin.lock();
        Self::from_reader(&mut lock)
    }

    /// Read items from any reader, one item per line.
    pub fn from_reader<R: Read>(reader: &mut R) -> io::Result<Self> {
        let mut content = String::new();
        reader.read_to_string(&mut content)?;
        Ok(Self::from_text(&content))
    }

    /// Build items from text. Lines are split on `\n` (a trailing `\r` is
    /// removed) and empty lines are ignored.
    pub fn from_text(content: &str) -> Self {
        let items = content
            .lines()
            .filter(|line| !line.is_empty())
            .map(|line| Item::new(line.to_owned()))
            .collect();
        Self { items }
    }

    pub fn items(&self) -> &[Item] {
        Mode::items(self)
    }
}

impl Mode for DmenuMode {
    fn name(&self) -> &'static str {
        "dmenu"
    }

    fn action_label(&self) -> &'static str {
        "Select"
    }

    fn items(&self) -> &[Item] {
        &self.items
    }

    fn score(&self, matcher: &mut FuzzyMatcher, index: usize) -> Option<i64> {
        let item = self.items.get(index)?;
        if matcher.is_empty() {
            return Some(0);
        }
        matcher.score(&item.label)
    }

    fn accept(&self, _input: &str, selected: usize) -> Result<()> {
        let item = self
            .items
            .get(selected)
            .ok_or_else(|| Error::msg("no item selected"))?;
        let stdout = io::stdout();
        let mut lock = stdout.lock();
        lock.write_all(item.label.as_bytes())?;
        lock.write_all(b"\n")?;
        lock.flush()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_lines_and_ignores_empty_ones() {
        let mode = DmenuMode::from_text("Firefox\nNeovim\n\nZellij\nFoot");
        let labels: Vec<&str> = mode.items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["Firefox", "Neovim", "Zellij", "Foot"]);
    }

    #[test]
    fn strips_crlf_line_endings() {
        let mode = DmenuMode::from_text("one\r\ntwo\r\n");
        let labels: Vec<&str> = mode.items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["one", "two"]);
    }

    #[test]
    fn reads_from_reader() {
        let mut input: &[u8] = b"alpha\nbeta\n";
        let mode = DmenuMode::from_reader(&mut input).unwrap();
        assert_eq!(mode.items.len(), 2);
    }

    #[test]
    fn invalid_utf8_is_an_error() {
        let mut input: &[u8] = &[0xff, 0xfe, b'\n'];
        assert!(DmenuMode::from_reader(&mut input).is_err());
    }

    #[test]
    fn fuzzy_filters_and_scores_items() {
        let mode = DmenuMode::from_text("Firefox\nNeovim\nZellij\nFoot\n");
        let mut matcher = FuzzyMatcher::new();
        matcher.set_query("zlj");
        assert!(mode.score(&mut matcher, 2).is_some());
        assert!(mode.score(&mut matcher, 0).is_none());
    }
}
