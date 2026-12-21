//! Launcher modes and the small interface the TUI uses to drive them.

pub mod dmenu;
pub mod drun;
pub mod run;

use std::borrow::Cow;

use crate::error::Result;
use crate::search::fuzzy::FuzzyMatcher;

/// One row displayed by the launcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub label: String,
    /// Optional secondary text shown right-aligned (for example `GenericName`).
    pub detail: Option<String>,
}

impl Item {
    pub fn new(label: String) -> Self {
        Self {
            label,
            detail: None,
        }
    }

    pub fn with_detail(label: String, detail: Option<String>) -> Self {
        Self { label, detail }
    }
}

/// Business logic of a launcher mode.
///
/// The app layer owns input editing, filtering, navigation and rendering. A
/// mode only knows how to score its items, how to turn the raw input into a
/// search query, and what to do with the accepted selection.
pub trait Mode {
    /// Short mode name shown in the header (`drun`, `run`, `dmenu`).
    fn name(&self) -> &'static str;

    /// Verb shown in the footer for Enter (`Launch`, `Run`, `Select`).
    fn action_label(&self) -> &'static str;

    /// All selectable items in source order.
    fn items(&self) -> &[Item];

    /// Query derived from the raw input. Defaults to the whole input; `run`
    /// overrides it to use only the program word.
    fn query<'a>(&self, input: &'a str) -> Cow<'a, str> {
        Cow::Borrowed(input)
    }

    /// Score item `index` against the matcher's current query. `None` means
    /// the item is filtered out.
    fn score(&self, matcher: &mut FuzzyMatcher, index: usize) -> Option<i64>;

    /// Text whose characters are highlighted using match indices. Defaults to
    /// the item label.
    fn highlight_text(&self, index: usize) -> &str {
        self.items()
            .get(index)
            .map_or("", |item| item.label.as_str())
    }

    /// Perform the accepted action. Called only after the terminal has been
    /// fully restored (alternate screen left, cursor visible, raw mode off).
    fn accept(&self, input: &str, selected: usize) -> Result<()>;
}
