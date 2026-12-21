//! Own VT100/ANSI renderer with a cell-width-aware line builder and
//! differential row output. One `write(2)` is issued per presented frame.

use std::fs::File;
use std::io::{self, Write};
use std::os::fd::AsRawFd;

use super::ansi::{
    self, CLEAR_SCREEN, CLEAR_TO_EOL, ColorMode, DISABLE_MOUSE, ENABLE_MOUSE, ENTER_ALT_SCREEN,
    HIDE_CURSOR, LEAVE_ALT_SCREEN, RESET, SHOW_CURSOR, Style, char_width, text_width, write_sgr,
};
use super::raw;
pub use super::theme::{Theme, ThemeKind};

/// A single output row under construction. It borrows a buffer owned by
/// [`Frame`], so steady-state rendering does not allocate row storage.
pub struct Line<'a> {
    buf: &'a mut Vec<u8>,
    width: usize,
    cols: usize,
    mode: ColorMode,
}

impl Line<'_> {
    /// Columns already occupied.
    pub fn cols(&self) -> usize {
        self.cols
    }

    /// Columns still available.
    pub fn remaining(&self) -> usize {
        self.width.saturating_sub(self.cols)
    }

    /// Append `text` with `style`, truncating at the right edge by visual
    /// width. Control characters are rendered as spaces and zero-width marks
    /// are kept attached to their base character.
    pub fn push(&mut self, text: &str, style: Style) {
        if self.cols >= self.width || text.is_empty() {
            return;
        }
        let mut sgr_written = false;
        for ch in text.chars() {
            let (visual, w) = if ch.is_control() {
                (' ', 1)
            } else {
                (ch, char_width(ch))
            };
            if w == 0 {
                if sgr_written || self.cols > 0 {
                    let mut encoded = [0u8; 4];
                    self.buf
                        .extend_from_slice(visual.encode_utf8(&mut encoded).as_bytes());
                }
                continue;
            }
            if self.cols + w > self.width {
                break;
            }
            if !sgr_written {
                write_sgr(style, self.mode, self.buf);
                sgr_written = true;
            }
            let mut encoded = [0u8; 4];
            self.buf
                .extend_from_slice(visual.encode_utf8(&mut encoded).as_bytes());
            self.cols += w;
        }
    }

    /// Append `count` spaces in `style`, clipped to the row.
    pub fn fill(&mut self, count: usize, style: Style) {
        let count = count.min(self.width.saturating_sub(self.cols));
        if count == 0 {
            return;
        }
        write_sgr(style, self.mode, self.buf);
        self.buf.resize(self.buf.len() + count, b' ');
        self.cols += count;
    }

    /// Fill the remainder of the row with spaces in `style`.
    pub fn fill_to_end(&mut self, style: Style) {
        self.fill(self.width.saturating_sub(self.cols), style);
    }

    /// Fill the row with repeated single-column `glyph`s in `style`.
    pub fn fill_glyph(&mut self, glyph: char, style: Style) {
        let remaining = self.width.saturating_sub(self.cols);
        if remaining == 0 || char_width(glyph) == 0 {
            return;
        }
        let w = char_width(glyph);
        let count = remaining / w;
        if count == 0 {
            return;
        }
        write_sgr(style, self.mode, self.buf);
        let mut encoded = [0u8; 4];
        let bytes = glyph.encode_utf8(&mut encoded).as_bytes();
        for _ in 0..count {
            self.buf.extend_from_slice(bytes);
        }
        self.cols += count * w;
        self.fill_to_end(style);
    }

    /// Right-align `text` at the end of the row. The gap between existing
    /// content and the right text is filled with `fill_style`; `min_gap`
    /// columns are reserved between the two. If nothing fits, the whole
    /// remainder is filled with `fill_style`.
    pub fn finish_right(&mut self, text: &str, style: Style, fill_style: Style, min_gap: usize) {
        self.finish_right_padded(text, style, fill_style, min_gap, 0);
    }

    /// Like [`Line::finish_right`], reserving `right_gap` columns between the
    /// right-aligned text and the right edge (filled with `fill_style`).
    pub fn finish_right_padded(
        &mut self,
        text: &str,
        style: Style,
        fill_style: Style,
        min_gap: usize,
        right_gap: usize,
    ) {
        let right_edge = self.width.saturating_sub(right_gap);
        let available = right_edge.saturating_sub(self.cols).saturating_sub(min_gap);
        if available == 0 || text.is_empty() {
            self.fill_to_end(fill_style);
            return;
        }
        let target = text_width(text).min(available);
        if target == 0 {
            self.fill_to_end(fill_style);
            return;
        }
        let pad = right_edge.saturating_sub(self.cols + target);
        self.fill(pad, fill_style);
        self.push(text, style);
        self.fill_to_end(fill_style);
    }
}

/// Back-buffer frame: one byte buffer per terminal row.
pub struct Frame {
    colors: ColorMode,
    width: usize,
    height: usize,
    rows: Vec<Vec<u8>>,
    scratch: Vec<u8>,
}

impl Frame {
    pub fn new(colors: ColorMode) -> Self {
        Self {
            colors,
            width: 0,
            height: 0,
            rows: Vec::new(),
            scratch: Vec::new(),
        }
    }

    pub fn colors(&self) -> ColorMode {
        self.colors
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    /// Resize and clear all rows. Existing row allocations are reused.
    pub fn resize(&mut self, width: usize, height: usize) {
        self.width = width;
        self.height = height;
        self.rows.resize_with(height, Vec::new);
        for row in &mut self.rows {
            row.clear();
        }
    }

    /// Clear every row without changing dimensions.
    pub fn clear(&mut self) {
        for row in &mut self.rows {
            row.clear();
        }
    }

    /// Borrow row `y` for building. Out-of-range rows yield a scratch row.
    pub fn row(&mut self, y: usize) -> Line<'_> {
        if y < self.rows.len() {
            self.rows[y].clear();
            Line {
                buf: &mut self.rows[y],
                width: self.width,
                cols: 0,
                mode: self.colors,
            }
        } else {
            // Never reached by the layout engine; keeps the API panic-free.
            self.scratch.clear();
            Line {
                buf: &mut self.scratch,
                width: 0,
                cols: 0,
                mode: self.colors,
            }
        }
    }

    /// Fill every row that was not written during this frame with `style`.
    /// The app uses this to paint the theme background across the whole
    /// terminal instead of leaving untouched rows at the terminal default.
    pub fn fill_blank_rows(&mut self, style: Style) {
        let width = self.width;
        let mode = self.colors;
        for row in &mut self.rows {
            if row.is_empty() {
                let mut line = Line {
                    buf: row,
                    width,
                    cols: 0,
                    mode,
                };
                line.fill_to_end(style);
            }
        }
    }

    fn row_slice(&self, y: usize) -> &[u8] {
        self.rows.get(y).map_or(&[], Vec::as_slice)
    }
}

/// Terminal renderer. Owns a duplicate of the `/dev/tty` descriptor.
pub struct Renderer {
    tty: File,
    colors: ColorMode,
    width: usize,
    height: usize,
    previous: Vec<Vec<u8>>,
    output: Vec<u8>,
    force_clear: bool,
    active: bool,
}

impl Renderer {
    /// Enter the alternate screen, hide the cursor and prepare the first frame.
    pub fn new(mut tty: File, colors: ColorMode) -> io::Result<Self> {
        // Enter alternate screen + hide cursor + clear + enable mouse in one
        // write.
        let mut enter = Vec::with_capacity(64);
        enter.extend_from_slice(ENTER_ALT_SCREEN);
        enter.extend_from_slice(HIDE_CURSOR);
        enter.extend_from_slice(CLEAR_SCREEN);
        enter.extend_from_slice(ENABLE_MOUSE);
        tty.write_all(&enter)?;

        let mut renderer = Self {
            tty,
            colors,
            width: 0,
            height: 0,
            previous: Vec::new(),
            output: Vec::new(),
            force_clear: true,
            active: true,
        };
        renderer.refresh_size();
        Ok(renderer)
    }

    pub fn colors(&self) -> ColorMode {
        self.colors
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    /// Re-query `TIOCGWINSZ`. Returns `true` when the size changed; the next
    /// [`Self::present`] then clears and repaints the whole screen.
    pub fn refresh_size(&mut self) -> bool {
        let (mut width, mut height) = raw::terminal_size(self.tty.as_raw_fd()).unwrap_or((0, 0));
        if width == 0 {
            width = 80;
        }
        if height == 0 {
            height = 24;
        }
        if width == self.width && height == self.height {
            return false;
        }
        self.width = width;
        self.height = height;
        self.previous.clear();
        self.previous.resize_with(height, Vec::new);
        self.force_clear = true;
        true
    }

    /// Emit only rows whose bytes differ from the previous frame, batching the
    /// whole update into a single `write_all` call.
    pub fn present(&mut self, frame: &Frame) -> io::Result<()> {
        if !self.active {
            return Ok(());
        }
        let height = self.height.min(self.previous.len());
        if height == 0 {
            return Ok(());
        }

        self.output.clear();
        if self.force_clear {
            self.output.extend_from_slice(RESET);
            self.output.extend_from_slice(CLEAR_SCREEN);
        }

        let frame_height = frame.height.min(height);
        for y in 0..height {
            let row: &[u8] = if y < frame_height {
                frame.row_slice(y)
            } else {
                &[]
            };
            let unchanged = !self.force_clear && row == self.previous[y].as_slice();
            if unchanged {
                continue;
            }
            if row.is_empty() {
                if !self.previous[y].is_empty() {
                    self.move_to(y, 1);
                    self.output.extend_from_slice(RESET);
                    self.output.extend_from_slice(CLEAR_TO_EOL);
                    self.previous[y].clear();
                }
                continue;
            }
            self.move_to(y, 1);
            self.output.extend_from_slice(row);
            self.output.extend_from_slice(RESET);
            // Rows are full width and carry the theme background, so there is
            // nothing to clear after them (and CLEAR_TO_EOL would otherwise
            // paint the terminal default background over the last cell).
            self.previous[y].clear();
            self.previous[y].extend_from_slice(row);
        }
        self.force_clear = false;

        if !self.output.is_empty() {
            self.tty.write_all(&self.output)?;
        }
        Ok(())
    }

    fn move_to(&mut self, row: usize, column: usize) {
        // 1-based cursor position: ESC [ row ; column H
        self.output.extend_from_slice(b"\x1b[");
        push_decimal(&mut self.output, row + 1);
        self.output.push(b';');
        push_decimal(&mut self.output, column);
        self.output.push(b'H');
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        if !self.active {
            return;
        }
        self.active = false;
        let mut leave = Vec::with_capacity(64);
        leave.extend_from_slice(DISABLE_MOUSE);
        leave.extend_from_slice(RESET);
        leave.extend_from_slice(SHOW_CURSOR);
        leave.extend_from_slice(LEAVE_ALT_SCREEN);
        let _ = self.tty.write_all(&leave);
    }
}

fn push_decimal(out: &mut Vec<u8>, mut value: usize) {
    let mut digits = [0u8; 20];
    let mut len = 0;
    loop {
        digits[len] = b'0' + (value % 10) as u8;
        len += 1;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    for index in (0..len).rev() {
        out.push(digits[index]);
    }
}

/// Apply greedy highlight indices (character positions) while appending text.
pub fn push_highlighted(
    line: &mut Line<'_>,
    text: &str,
    indices: &[usize],
    base: Style,
    highlight: Style,
) {
    if indices.is_empty() {
        line.push(text, base);
        return;
    }
    let mut next_match = 0usize;
    let mut start_byte = 0usize;
    let mut highlighted = false;

    for (char_index, (byte_index, _)) in text.char_indices().enumerate() {
        let is_match = next_match < indices.len() && indices[next_match] == char_index;
        if is_match {
            next_match += 1;
        }
        if is_match != highlighted {
            if byte_index > start_byte {
                line.push(
                    &text[start_byte..byte_index],
                    if highlighted { highlight } else { base },
                );
            }
            start_byte = byte_index;
            highlighted = is_match;
        }
    }
    if start_byte < text.len() {
        line.push(
            &text[start_byte..],
            if highlighted { highlight } else { base },
        );
    }
}

/// Truncate/pad helper used by rendering tests and callers that need the
/// visible prefix as a string slice.
pub fn visible_prefix(text: &str, max_width: usize) -> &str {
    let end = ansi::prefix_by_width(text, max_width);
    &text[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line_text(line: &Line<'_>, colors: ColorMode) -> String {
        // Strip SGR sequences to inspect the visible payload only.
        let _ = colors;
        let mut text = String::new();
        let mut bytes = line.buf.as_slice();
        while !bytes.is_empty() {
            if bytes.starts_with(b"\x1b[") {
                let end = bytes
                    .iter()
                    .position(|&b| b == b'm')
                    .map_or(bytes.len(), |p| p + 1);
                bytes = &bytes[end..];
            } else {
                let end = bytes.iter().position(|&b| b == 0x1b).unwrap_or(bytes.len());
                text.push_str(&String::from_utf8_lossy(&bytes[..end]));
                bytes = &bytes[end..];
            }
        }
        text
    }

    #[test]
    fn line_clips_by_visual_width_not_bytes() {
        let mut buf = Vec::new();
        let mut line = Line {
            buf: &mut buf,
            width: 5,
            cols: 0,
            mode: ColorMode::Ansi,
        };
        line.push("文件管理器", Style::new());
        assert_eq!(line.cols(), 4);
        assert_eq!(line_text(&line, ColorMode::Ansi), "文件");
        line.fill_to_end(Style::new());
        assert_eq!(line.cols(), 5);
        assert_eq!(line_text(&line, ColorMode::Ansi), "文件 ");
    }

    #[test]
    fn line_keeps_combining_marks_and_replaces_controls() {
        let mut buf = Vec::new();
        let mut line = Line {
            buf: &mut buf,
            width: 6,
            cols: 0,
            mode: ColorMode::Ansi,
        };
        line.push("cafe\u{301}\t!", Style::new());
        assert_eq!(line.cols(), 6);
        assert_eq!(line_text(&line, ColorMode::Ansi), "cafe\u{301} !");
    }

    #[test]
    fn finish_right_aligns_and_truncates() {
        let mut buf = Vec::new();
        let mut line = Line {
            buf: &mut buf,
            width: 10,
            cols: 0,
            mode: ColorMode::Ansi,
        };
        line.push("left", Style::new());
        line.finish_right("right", Style::new(), Style::new(), 1);
        assert_eq!(line_text(&line, ColorMode::Ansi), "left right");
        assert_eq!(line.cols(), 10);

        let mut buf = Vec::new();
        let mut line = Line {
            buf: &mut buf,
            width: 7,
            cols: 0,
            mode: ColorMode::Ansi,
        };
        line.push("left", Style::new());
        line.finish_right("toolong", Style::new(), Style::new(), 2);
        // One column remains for the right-aligned text after the 2-column
        // minimum gap, so it is clipped to its first character.
        assert_eq!(line_text(&line, ColorMode::Ansi), "left  t");
        assert_eq!(line.cols(), 7);

        let mut buf = Vec::new();
        let mut line = Line {
            buf: &mut buf,
            width: 6,
            cols: 0,
            mode: ColorMode::Ansi,
        };
        line.push("left", Style::new());
        line.finish_right("toolong", Style::new(), Style::new(), 2);
        // No column remains: only the gap filler is drawn.
        assert_eq!(line_text(&line, ColorMode::Ansi), "left  ");
        assert_eq!(line.cols(), 6);
    }

    #[test]
    fn highlights_character_indices_across_unicode() {
        let mut buf = Vec::new();
        let mut line = Line {
            buf: &mut buf,
            width: 20,
            cols: 0,
            mode: ColorMode::Ansi,
        };
        push_highlighted(
            &mut line,
            "Café",
            &[0, 3],
            Style::new(),
            Style::new().bold(),
        );
        assert_eq!(line_text(&line, ColorMode::Ansi), "Café");
        assert!(buf.windows(2).any(|w| w == b";1"));
    }

    #[test]
    fn visible_prefix_respects_wide_characters() {
        assert_eq!(visible_prefix("Firefox", 4), "Fire");
        assert_eq!(visible_prefix("文件管理器", 5), "文件");
        assert_eq!(visible_prefix("🚀x", 1), "");
    }
}
