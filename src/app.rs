//! Application controller: state, event loop, layout and drawing.
//!
//! The loop is strictly event-driven. It sleeps in `poll(2)` with no timeout
//! until the terminal, a signal or (briefly) a pending ESC byte requires
//! attention, and it repaints only when state changed.

use std::io::Read;
use std::os::fd::AsRawFd;

use crate::config;
use crate::error::Result;
use crate::modes::Mode;
use crate::search::SearchEngine;
use crate::search::fuzzy::FuzzyMatcher;
use crate::terminal::ansi::char_width;
use crate::terminal::renderer::push_highlighted;
use crate::terminal::{
    ESC_TIMEOUT_MS, Frame, InputDecoder, Key, MouseButton, POLLERR, POLLHUP, POLLIN, POLLNVAL,
    PollFd, RawMode, Renderer, SignalFd, Theme, ThemeKind, poll_fds,
};

/// Result of running a mode's interactive loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The user accepted a selection and the mode's action ran successfully.
    Accepted,
    /// The user cancelled (Esc, Ctrl+C, SIGINT/SIGTERM/SIGHUP or tty hangup).
    Cancelled,
}

/// Editable search text plus list selection/scroll state.
#[derive(Debug, Default, Clone)]
pub struct AppState {
    pub input: String,
    /// Cursor byte offset; always on a UTF-8 character boundary.
    pub cursor: usize,
    /// Selected index inside the ranked result list.
    pub selected: usize,
    /// First visible index inside the ranked result list.
    pub offset: usize,
    /// Whether the `/themes` command picker currently replaces the mode list.
    pub theme_picker: bool,
    /// Transient message shown in the footer (for example theme saved).
    pub status: Option<String>,
}

impl AppState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert one Unicode scalar at the cursor.
    pub fn insert_char(&mut self, ch: char) -> bool {
        if ch.is_control() {
            return false;
        }
        self.input.insert(self.cursor, ch);
        self.cursor += ch.len_utf8();
        true
    }

    /// Delete the character before the cursor.
    pub fn backspace(&mut self) -> bool {
        let Some(previous) = self.input[..self.cursor].char_indices().next_back() else {
            return false;
        };
        let (index, _) = previous;
        self.input.remove(index);
        self.cursor = index;
        true
    }

    /// Delete the character under the cursor.
    pub fn delete(&mut self) -> bool {
        if self.input[self.cursor..].chars().next().is_none() {
            return false;
        }
        self.input.remove(self.cursor);
        true
    }

    /// Clear the whole query (Ctrl+U).
    pub fn clear_input(&mut self) -> bool {
        if self.input.is_empty() {
            return false;
        }
        self.input.clear();
        self.cursor = 0;
        true
    }

    /// Delete the word before the cursor (Ctrl+W), including trailing spaces.
    pub fn delete_word(&mut self) -> bool {
        if self.cursor == 0 {
            return false;
        }
        let prefix = &self.input[..self.cursor];
        let trimmed = prefix.trim_end_matches(char::is_whitespace);
        let cut = trimmed.rfind(char::is_whitespace).map_or(0, |index| {
            index + trimmed[index..].chars().next().map_or(1, char::len_utf8)
        });
        self.input.replace_range(cut..self.cursor, "");
        self.cursor = cut;
        true
    }

    pub fn move_left(&mut self) -> bool {
        let Some((index, _)) = self.input[..self.cursor].char_indices().next_back() else {
            return false;
        };
        self.cursor = index;
        true
    }

    pub fn move_right(&mut self) -> bool {
        let Some(ch) = self.input[self.cursor..].chars().next() else {
            return false;
        };
        self.cursor += ch.len_utf8();
        true
    }

    pub fn move_home(&mut self) -> bool {
        if self.cursor == 0 {
            return false;
        }
        self.cursor = 0;
        true
    }

    pub fn move_end(&mut self) -> bool {
        if self.cursor == self.input.len() {
            return false;
        }
        self.cursor = self.input.len();
        true
    }
}

/// Row positions for a given terminal height.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub header: Option<usize>,
    pub top_divider: Option<usize>,
    pub input: Option<usize>,
    pub results_start: usize,
    pub results_rows: usize,
    pub bottom_divider: Option<usize>,
    pub footer: Option<usize>,
}

impl Layout {
    /// Full layout (header, divider, query, spacer, results, spacer, divider,
    /// footer) from 8 rows up; progressively more compact below that.
    pub fn for_height(height: usize) -> Self {
        if height >= 8 {
            Self {
                header: Some(0),
                top_divider: Some(1),
                input: Some(2),
                results_start: 4,
                results_rows: height - 7,
                bottom_divider: Some(height - 2),
                footer: Some(height - 1),
            }
        } else if height >= 5 {
            Self {
                header: Some(0),
                top_divider: None,
                input: Some(1),
                results_start: 2,
                results_rows: height - 3,
                bottom_divider: None,
                footer: Some(height - 1),
            }
        } else {
            let input = (height >= 2).then_some(1);
            let results_start = (usize::from(input.is_some()) + 1).min(height);
            Self {
                header: (height >= 1).then_some(0),
                top_divider: None,
                input,
                results_start,
                results_rows: height.saturating_sub(results_start),
                bottom_divider: None,
                footer: None,
            }
        }
    }
}

/// Keep `selected` inside the result list and `offset` such that the selected
/// row is visible in a window of `rows` rows.
fn clamp_view(state: &mut AppState, len: usize, rows: usize) {
    if len == 0 {
        state.selected = 0;
        state.offset = 0;
        return;
    }
    if state.selected >= len {
        state.selected = len - 1;
    }
    if rows == 0 {
        state.offset = 0;
        return;
    }
    if state.selected < state.offset {
        state.offset = state.selected;
    }
    if state.selected >= state.offset + rows {
        state.offset = state.selected + 1 - rows;
    }
    let max_offset = len.saturating_sub(rows);
    if state.offset > max_offset {
        state.offset = max_offset;
    }
}

/// Return the theme filter when `input` is the `/themes` command or one of its
/// arguments (`/themes nord`, `/themes mono`, ...).
fn theme_filter(input: &str) -> Option<&str> {
    let rest = input.strip_prefix("/themes")?;
    if rest.is_empty() {
        Some("")
    } else if rest.starts_with(char::is_whitespace) {
        Some(rest.trim_start())
    } else {
        None
    }
}

fn score_theme(matcher: &mut FuzzyMatcher, index: usize) -> Option<i64> {
    let kind = *ThemeKind::ALL.get(index)?;
    let label = matcher.score(kind.label());
    let name = matcher.score(kind.name());
    match (label, name) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    }
}

fn refresh_search(mode: &dyn Mode, state: &mut AppState, engine: &mut SearchEngine) {
    let picker = theme_filter(&state.input);
    let picker_active = picker.is_some();
    let query = match picker {
        Some(filter) => filter.to_owned(),
        None => mode.query(&state.input).into_owned(),
    };
    let changed = !engine.query_eq(&query) || picker_active != state.theme_picker;
    state.theme_picker = picker_active;
    engine.set_query(&query);
    if picker_active {
        engine.search_indexed(ThemeKind::ALL.len(), |matcher, index| {
            score_theme(matcher, index)
        });
    } else {
        let len = mode.items().len();
        engine.search_indexed(len, |matcher, index| mode.score(matcher, index));
    }
    if changed {
        state.selected = 0;
        state.offset = 0;
    }
}

enum KeyAction {
    Continue,
    Cancel,
    Accept(usize),
    ApplyTheme(ThemeKind),
}

/// Map a 1-based terminal mouse row to a ranked result index, when it falls
/// inside the visible results area.
fn mouse_row_target(row: u16, offset: usize, layout: Layout) -> Option<usize> {
    let row = usize::from(row.saturating_sub(1));
    if row >= layout.results_start && row < layout.results_start + layout.results_rows {
        Some(offset + row - layout.results_start)
    } else {
        None
    }
}

fn scroll_down(state: &mut AppState, len: usize) {
    if len > 0 {
        state.selected = state.selected.saturating_add(3).min(len - 1);
    }
}

fn activate_selected(state: &AppState, engine: &SearchEngine) -> KeyAction {
    if state.theme_picker {
        return match engine
            .ranked()
            .get(state.selected)
            .and_then(|ranked| ThemeKind::ALL.get(ranked.index))
        {
            Some(kind) => KeyAction::ApplyTheme(*kind),
            None => KeyAction::Continue,
        };
    }
    match engine.ranked().get(state.selected) {
        Some(ranked) => KeyAction::Accept(ranked.index),
        None => KeyAction::Continue,
    }
}

fn handle_key(
    key: Key,
    mode: &dyn Mode,
    state: &mut AppState,
    engine: &mut SearchEngine,
    layout: Layout,
) -> KeyAction {
    state.status = None;
    let len = engine.ranked().len();
    let page = layout.results_rows;
    let edited = match key {
        Key::Up | Key::CtrlK | Key::CtrlP => {
            if len > 0 {
                state.selected = if state.selected == 0 {
                    len - 1
                } else {
                    state.selected - 1
                };
            }
            false
        }
        Key::Down | Key::CtrlJ | Key::CtrlN => {
            if len > 0 {
                state.selected = if state.selected + 1 >= len {
                    0
                } else {
                    state.selected + 1
                };
            }
            false
        }
        Key::PageUp => {
            let step = page.max(1);
            state.selected = state.selected.saturating_sub(step);
            false
        }
        Key::PageDown => {
            if len > 0 {
                state.selected = state.selected.saturating_add(page).min(len - 1);
            }
            false
        }
        Key::Enter => return activate_selected(state, engine),
        Key::Mouse(event) => {
            let hovered = mouse_row_target(event.row, state.offset, layout).filter(|&i| i < len);
            match event.button {
                MouseButton::Left if event.pressed => {
                    if let Some(target) = hovered {
                        state.selected = target;
                        return activate_selected(state, engine);
                    }
                }
                MouseButton::None if event.motion => {
                    if let Some(target) = hovered {
                        state.selected = target;
                    }
                }
                MouseButton::WheelUp => {
                    state.selected = state.selected.saturating_sub(3);
                }
                MouseButton::WheelDown => scroll_down(state, len),
                _ => {}
            }
            false
        }
        Key::Escape | Key::CtrlC => return KeyAction::Cancel,
        Key::CtrlU => state.clear_input(),
        Key::CtrlW => state.delete_word(),
        Key::Backspace => state.backspace(),
        Key::Delete => state.delete(),
        Key::Left => state.move_left(),
        Key::Right => state.move_right(),
        Key::Home => state.move_home(),
        Key::End => state.move_end(),
        Key::Char(ch) => state.insert_char(ch),
        Key::Unknown => false,
    };
    if edited {
        refresh_search(mode, state, engine);
    }
    KeyAction::Continue
}

fn draw_input(line: &mut crate::terminal::Line<'_>, state: &AppState, theme: &Theme) {
    line.push(" > ", theme.prompt);
    let budget = line.remaining();
    if budget == 0 {
        return;
    }

    let text = &state.input;
    let cursor = state.cursor.min(text.len());

    // Scroll horizontally just enough that the cursor cell fits.
    let mut start = cursor;
    let mut remaining = budget.saturating_sub(1);
    for (index, ch) in text[..cursor].char_indices().rev() {
        let width = char_width(ch);
        if width <= remaining {
            remaining -= width;
            start = index;
        } else {
            break;
        }
    }

    let mut byte = start;
    while byte < text.len() {
        let Some(ch) = text[byte..].chars().next() else {
            break;
        };
        let next = byte + ch.len_utf8();
        if byte == cursor {
            if line.remaining() == 0 {
                break;
            }
            if char_width(ch) == 0 {
                line.push(" ", theme.cursor);
                let mut encoded = [0u8; 4];
                line.push(ch.encode_utf8(&mut encoded), theme.subtitle);
            } else {
                let mut encoded = [0u8; 4];
                line.push(ch.encode_utf8(&mut encoded), theme.cursor);
            }
        } else {
            let mut encoded = [0u8; 4];
            line.push(ch.encode_utf8(&mut encoded), theme.subtitle);
        }
        byte = next;
    }
    if cursor >= text.len() {
        line.push(" ", theme.cursor);
    }
}

fn draw(
    mode: &dyn Mode,
    state: &mut AppState,
    engine: &SearchEngine,
    theme: &Theme,
    renderer: &mut Renderer,
    frame: &mut Frame,
    indices: &mut Vec<usize>,
) -> Result<()> {
    renderer.refresh_size();
    let width = renderer.width();
    let height = renderer.height();
    frame.resize(width, height);
    if width == 0 || height == 0 {
        return Ok(());
    }
    let layout = Layout::for_height(height);
    let ranked = engine.ranked();
    let len = ranked.len();
    clamp_view(state, len, layout.results_rows);

    if let Some(y) = layout.header {
        let count = match len {
            1 => "1 result".to_owned(),
            n => format!("{n} results"),
        };
        let view_name = if state.theme_picker {
            "themes"
        } else {
            mode.name()
        };
        let mut line = frame.row(y);
        line.push(" ROXI", theme.title);
        line.push(" / ", theme.muted);
        line.push(view_name, theme.subtitle);
        line.finish_right_padded(&count, theme.muted, theme.background, 2, 1);
    }

    if let Some(y) = layout.top_divider {
        frame.row(y).fill_glyph('─', theme.divider);
    }

    if let Some(y) = layout.input {
        let mut line = frame.row(y);
        draw_input(&mut line, state, theme);
        line.fill_to_end(theme.background);
    }

    let items = mode.items();
    for slot in 0..layout.results_rows {
        let Some(ranked_item) = ranked.get(state.offset + slot) else {
            break;
        };
        let item_index = ranked_item.index;
        let (text, detail) = if state.theme_picker {
            let Some(kind) = ThemeKind::ALL.get(item_index).copied() else {
                continue;
            };
            (kind.label(), kind.summary())
        } else {
            let Some(item) = items.get(item_index) else {
                continue;
            };
            (
                mode.highlight_text(item_index),
                item.detail.as_deref().unwrap_or(""),
            )
        };
        let is_selected = state.offset + slot == state.selected;
        let base = if is_selected {
            theme.selected
        } else {
            theme.background
        };
        let highlight = if is_selected {
            theme.selected_highlight
        } else {
            theme.match_highlight
        };
        let detail_style = if is_selected {
            theme.selected_detail
        } else {
            theme.detail
        };

        let mut line = frame.row(layout.results_start + slot);
        line.push(if is_selected { "  ▸ " } else { "    " }, base);
        if !engine.matcher().match_indices(text, indices) {
            indices.clear();
        }
        push_highlighted(&mut line, text, indices, base, highlight);
        line.finish_right_padded(detail, detail_style, base, 1, 1);
    }

    if let Some(y) = layout.bottom_divider {
        frame.row(y).fill_glyph('─', theme.divider);
    }

    if let Some(y) = layout.footer {
        let mut line = frame.row(y);
        if let Some(status) = &state.status {
            line.push(" ", theme.key);
            line.push(status, theme.subtitle);
        } else {
            let action = if state.theme_picker {
                "Apply theme"
            } else {
                mode.action_label()
            };
            line.push(" ↑↓", theme.key);
            line.push(" Navigate   ", theme.muted);
            line.push("Enter", theme.key);
            line.push(" ", theme.muted);
            line.push(action, theme.muted);
            line.push("   ", theme.muted);
            line.push("Esc", theme.key);
            line.push(" Exit", theme.muted);
        }
        line.fill_to_end(theme.background);
    }

    frame.fill_blank_rows(theme.background);
    renderer.present(frame)?;
    Ok(())
}

fn apply_theme(
    kind: ThemeKind,
    colors: crate::terminal::ColorMode,
    mode: &dyn Mode,
    state: &mut AppState,
    engine: &mut SearchEngine,
    theme: &mut Theme,
) {
    match config::save_theme(kind) {
        Ok(()) => {
            *theme = Theme::with_kind(kind, colors);
            state.clear_input();
            refresh_search(mode, state, engine);
            state.status = Some(format!("Theme saved: {}", kind.label()));
        }
        Err(err) => {
            state.status = Some(format!("Could not save theme: {err}"));
        }
    }
}

/// Run a mode's interactive loop. The terminal is fully restored before
/// `mode.accept` is called, so launching behaves as if Roxi had never drawn
/// anything.
pub fn run(mode: &dyn Mode) -> Result<Outcome> {
    let raw = RawMode::enter()?;
    let signals = SignalFd::setup()?;
    let colors = crate::terminal::ColorMode::detect();
    let mut theme = Theme::with_kind(config::resolve_theme(), colors);
    let mut renderer = Renderer::new(raw.try_clone_tty()?, colors)?;
    let mut frame = Frame::new(colors);
    let mut decoder = InputDecoder::new();
    let mut engine = SearchEngine::new();
    let mut state = AppState::new();
    let mut indices: Vec<usize> = Vec::new();
    refresh_search(mode, &mut state, &mut engine);
    let mut dirty = true;
    let mut accepted: Option<(usize, String)> = None;

    loop {
        if dirty {
            draw(
                mode,
                &mut state,
                &engine,
                &theme,
                &mut renderer,
                &mut frame,
                &mut indices,
            )?;
            dirty = false;
        }

        let timeout = if decoder.has_pending_escape() {
            ESC_TIMEOUT_MS
        } else {
            -1
        };
        let tty_fd = raw.tty().as_raw_fd();
        let mut fds = [
            PollFd {
                fd: tty_fd,
                events: POLLIN,
                revents: 0,
            },
            PollFd {
                fd: signals.fd(),
                events: POLLIN,
                revents: 0,
            },
        ];

        let ready = match poll_fds(&mut fds, timeout) {
            Ok(ready) => ready,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err.into()),
        };

        let mut cancel = false;
        if ready == 0 {
            // Only the ESC disambiguation timeout can expire.
            if let Some(key) = decoder.expire_pending() {
                let layout = Layout::for_height(renderer.height());
                match handle_key(key, mode, &mut state, &mut engine, layout) {
                    KeyAction::Continue => dirty = true,
                    KeyAction::Cancel => cancel = true,
                    KeyAction::Accept(index) => accepted = Some((index, state.input.clone())),
                    KeyAction::ApplyTheme(kind) => {
                        apply_theme(kind, colors, mode, &mut state, &mut engine, &mut theme);
                        dirty = true;
                    }
                }
            }
        } else {
            let events = signals.read_events();
            if events.cancel {
                cancel = true;
            }
            if events.resize {
                renderer.refresh_size();
                dirty = true;
            }

            if fds[0].revents & POLLIN != 0 {
                let mut tty = raw.tty();
                let mut buffer = [0u8; 1024];
                match tty.read(&mut buffer) {
                    Ok(0) => cancel = true,
                    Ok(size) => decoder.feed(&buffer[..size]),
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => cancel = true,
                }
            } else if fds[0].revents & (POLLHUP | POLLERR | POLLNVAL) != 0 {
                cancel = true;
            }

            if !cancel {
                let layout = Layout::for_height(renderer.height());
                while let Some(key) = decoder.next_key() {
                    match handle_key(key, mode, &mut state, &mut engine, layout) {
                        KeyAction::Continue => dirty = true,
                        KeyAction::Cancel => {
                            cancel = true;
                            break;
                        }
                        KeyAction::Accept(index) => {
                            accepted = Some((index, state.input.clone()));
                            break;
                        }
                        KeyAction::ApplyTheme(kind) => {
                            apply_theme(kind, colors, mode, &mut state, &mut engine, &mut theme);
                            dirty = true;
                        }
                    }
                }
            }
        }

        if cancel || accepted.is_some() {
            break;
        }
    }

    // Restore the terminal completely before doing anything with stdout or
    // replacing the process. Renderer leaves the alternate screen first, then
    // signals are unblocked and finally termios is restored.
    drop(renderer);
    drop(frame);
    drop(signals);
    drop(raw);

    match accepted {
        Some((index, input)) => {
            mode.accept(&input, index)?;
            Ok(Outcome::Accepted)
        }
        None => Ok(Outcome::Cancelled),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_is_utf8_safe() {
        let mut state = AppState::new();
        for ch in "café文".chars() {
            assert!(state.insert_char(ch));
        }
        assert_eq!(state.input, "café文");
        assert_eq!(state.cursor, state.input.len());

        assert!(state.backspace());
        // "café" -> bytes 0..5, é starts at byte 3.
        assert_eq!(state.input, "café");
        assert!(state.move_left());
        assert_eq!(state.cursor, 3); // before 'é'
        assert!(state.insert_char('é'));
        assert_eq!(state.input, "caféé");
        assert!(state.move_left());
        assert_eq!(state.cursor, 3);
        assert!(state.delete());
        assert_eq!(state.input, "café");
        assert_eq!(state.cursor, 3);
        assert!(state.move_home());
        assert!(!state.move_left());
        assert!(state.move_end());
        assert!(!state.move_right());
        assert!(state.backspace());
        assert_eq!(state.input, "caf");
    }

    #[test]
    fn ctrl_u_and_ctrl_w_clear_the_right_ranges() {
        let mut state = AppState::new();
        state.input = "firefox --new \"My Profile\"".to_owned();
        state.cursor = state.input.len();
        assert!(state.delete_word());
        assert_eq!(state.input, "firefox --new \"My ");
        assert!(state.clear_input());
        assert_eq!(state.input, "");
        assert_eq!(state.cursor, 0);
        assert!(!state.clear_input());
        assert!(!state.delete_word());
    }

    #[test]
    fn delete_word_handles_unicode_and_spaces() {
        let mut state = AppState::new();
        state.input = "café  niño  ".to_owned();
        state.cursor = state.input.len();
        assert!(state.delete_word());
        assert_eq!(state.input, "café  ");
        state.cursor = state.input.len();
        assert!(state.delete_word());
        assert_eq!(state.input, "");
    }

    #[test]
    fn layout_adapts_visible_results_to_height() {
        let tall = Layout::for_height(24);
        assert_eq!(tall.results_rows, 17);
        assert_eq!(tall.results_start, 4);
        assert_eq!(tall.footer, Some(23));
        assert_eq!(Layout::for_height(25).results_rows, 18);
        assert_eq!(Layout::for_height(8).results_rows, 1);

        let compact = Layout::for_height(6);
        assert_eq!(compact.results_start, 2);
        assert_eq!(compact.results_rows, 3);
        assert_eq!(compact.footer, Some(5));

        assert_eq!(Layout::for_height(1).results_rows, 0);
        assert_eq!(Layout::for_height(0).header, None);
        // No layout may place the footer over the last result row.
        for height in 0..80usize {
            let layout = Layout::for_height(height);
            if let Some(footer) = layout.footer {
                assert!(layout.results_start + layout.results_rows <= footer);
            }
            assert!(layout.results_start + layout.results_rows <= height);
        }
    }

    #[test]
    fn scrolling_keeps_selection_visible() {
        let mut state = AppState {
            selected: 0,
            offset: 0,
            ..AppState::default()
        };
        clamp_view(&mut state, 100, 10);
        assert_eq!(state.offset, 0);
        state.selected = 15;
        clamp_view(&mut state, 100, 10);
        assert_eq!(state.offset, 6);
        state.selected = 3;
        clamp_view(&mut state, 100, 10);
        assert_eq!(state.offset, 3);
        state.selected = 99;
        clamp_view(&mut state, 100, 10);
        assert_eq!(state.offset, 90);
        state.selected = 0;
        clamp_view(&mut state, 0, 10);
        assert_eq!((state.selected, state.offset), (0, 0));
    }

    #[test]
    fn theme_command_accepts_only_exact_word_or_arguments() {
        assert_eq!(theme_filter("/themes"), Some(""));
        assert_eq!(theme_filter("/themes nord"), Some("nord"));
        assert_eq!(theme_filter("/themes   mono  "), Some("mono  "));
        assert_eq!(theme_filter("/themesx"), None);
        assert_eq!(theme_filter("/them"), None);
        assert_eq!(theme_filter("themes"), None);
    }

    #[test]
    fn prefix_helpers_respect_width() {
        use crate::terminal::ansi::prefix_by_width;
        use crate::terminal::renderer::visible_prefix;

        assert_eq!(prefix_by_width("abc", 10), 3);
        assert_eq!(prefix_by_width("abc", 1), 1);
        assert_eq!(visible_prefix("文件", 10), "文件");
    }
}
