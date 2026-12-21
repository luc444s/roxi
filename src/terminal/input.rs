//! Keyboard input decoding: UTF-8, control keys and VT100 escape sequences.
//!
//! Bytes may arrive split at any boundary. The decoder keeps incomplete
//! sequences pending until more bytes arrive. A lone ESC is inherently
//! ambiguous with the start of a function-key sequence; the caller resolves it
//! by waiting a short timeout (`ESC_TIMEOUT_MS`) before calling
//! [`InputDecoder::expire_pending`].

/// Time to wait for the rest of an escape sequence before treating ESC as a
/// standalone key press. Kept short so Escape feels immediate.
pub const ESC_TIMEOUT_MS: i32 = 30;

/// Mouse buttons and wheels understood by the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
    /// No button (hover/motion without any button held).
    None,
    WheelUp,
    WheelDown,
    WheelLeft,
    WheelRight,
    Other,
}

/// One mouse event decoded from an SGR (1006) or legacy X10 report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MouseEvent {
    pub button: MouseButton,
    /// `true` for press/wheel events, `false` for button releases.
    pub pressed: bool,
    /// `true` when the pointer moved (button held or pure hover motion).
    pub motion: bool,
    /// 1-based terminal column.
    pub column: u16,
    /// 1-based terminal row.
    pub row: u16,
}

/// Logical key events understood by the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Enter,
    Escape,
    Backspace,
    Delete,
    CtrlC,
    CtrlJ,
    CtrlK,
    CtrlN,
    CtrlP,
    CtrlU,
    CtrlW,
    Char(char),
    Mouse(MouseEvent),
    Unknown,
}

/// Incremental byte-to-key decoder.
#[derive(Debug, Default)]
pub struct InputDecoder {
    pending: Vec<u8>,
}

impl InputDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Append raw bytes read from the terminal.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.pending.extend_from_slice(bytes);
    }

    /// Whether any bytes are waiting for continuation.
    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Whether the pending bytes start with ESC (so the caller should arm the
    /// Escape timeout in `poll`).
    pub fn has_pending_escape(&self) -> bool {
        self.pending.first() == Some(&0x1b)
    }

    /// Decode the next complete key, or `None` when more bytes are required.
    pub fn next_key(&mut self) -> Option<Key> {
        if self.pending.is_empty() {
            return None;
        }

        let first = self.pending[0];
        match first {
            0x1b => self.parse_escape(),
            0x7f | 0x08 => {
                self.pending.remove(0);
                Some(Key::Backspace)
            }
            0x00..=0x1f => {
                self.pending.remove(0);
                Some(control_key(first))
            }
            0x20..=0x7e => {
                self.pending.remove(0);
                Some(Key::Char(first as char))
            }
            _ => self.parse_utf8(),
        }
    }

    /// Called after the Escape timeout elapsed. A still-incomplete sequence
    /// yields a standalone Escape, leaving any following bytes to be decoded
    /// as ordinary input on the next call.
    pub fn expire_pending(&mut self) -> Option<Key> {
        if self.pending.first() == Some(&0x1b) {
            self.pending.remove(0);
            return Some(Key::Escape);
        }
        self.next_key()
    }

    fn parse_escape(&mut self) -> Option<Key> {
        if self.pending.len() == 1 {
            return None; // Could still become CSI/SS3.
        }
        let second = self.pending[1];
        match second {
            b'[' if self.pending.get(2) == Some(&b'M') => self.parse_x10_mouse(),
            b'[' => self.parse_csi(),
            b'O' => self.parse_ss3(),
            _ => {
                // ESC followed by a non-sequence byte: report Escape and let
                // the next call decode the following byte normally.
                self.pending.remove(0);
                Some(Key::Escape)
            }
        }
    }

    fn parse_csi(&mut self) -> Option<Key> {
        let mut index = 2usize;
        while index < self.pending.len() {
            let byte = self.pending[index];
            if (0x40..=0x7e).contains(&byte) {
                let key = map_csi(&self.pending[2..=index]);
                self.pending.drain(..=index);
                return Some(key);
            }
            if !(0x20..=0x3f).contains(&byte) {
                // Malformed sequence: emit Escape, keep the rest.
                self.pending.remove(0);
                return Some(Key::Escape);
            }
            index += 1;
        }
        if self.pending.len() > 64 {
            // Refuse absurdly long unterminated parameter strings.
            self.pending.remove(0);
            return Some(Key::Escape);
        }
        None
    }

    /// Legacy X10 mouse report: ESC [ M Cb Cx Cy (three bytes after `M`).
    fn parse_x10_mouse(&mut self) -> Option<Key> {
        if self.pending.len() < 6 {
            return None;
        }
        let code = self.pending[3];
        let x = self.pending[4];
        let y = self.pending[5];
        self.pending.drain(..6);
        if code < 32 || x < 32 || y < 32 {
            return Some(Key::Unknown);
        }
        let button = mouse_button(u32::from(code - 32));
        Some(Key::Mouse(MouseEvent {
            button,
            pressed: true,
            motion: false,
            column: u16::from(x - 32),
            row: u16::from(y - 32),
        }))
    }

    fn parse_ss3(&mut self) -> Option<Key> {
        if self.pending.len() < 3 {
            return None;
        }
        let last = self.pending[2];
        if !(0x40..=0x7e).contains(&last) {
            self.pending.remove(0);
            return Some(Key::Escape);
        }
        let key = match last {
            b'A' => Key::Up,
            b'B' => Key::Down,
            b'C' => Key::Right,
            b'D' => Key::Left,
            b'H' => Key::Home,
            b'F' => Key::End,
            _ => Key::Unknown,
        };
        self.pending.drain(..=2);
        Some(key)
    }

    fn parse_utf8(&mut self) -> Option<Key> {
        let width = utf8_width(self.pending[0]);
        let Some(width) = width else {
            // Invalid leading byte: skip it rather than stalling forever.
            self.pending.remove(0);
            return Some(Key::Unknown);
        };
        if self.pending.len() < width {
            return None;
        }
        match std::str::from_utf8(&self.pending[..width]) {
            Ok(text) => {
                let ch = text.chars().next().unwrap_or('\u{fffd}');
                self.pending.drain(..width);
                Some(Key::Char(ch))
            }
            Err(_) => {
                self.pending.remove(0);
                Some(Key::Unknown)
            }
        }
    }
}

fn control_key(byte: u8) -> Key {
    match byte {
        0x03 => Key::CtrlC,
        0x0a => Key::CtrlJ,
        0x0b => Key::CtrlK,
        0x0d => Key::Enter,
        0x0e => Key::CtrlN,
        0x10 => Key::CtrlP,
        0x15 => Key::CtrlU,
        0x17 => Key::CtrlW,
        _ => Key::Unknown,
    }
}

fn utf8_width(first: u8) -> Option<usize> {
    match first {
        0xc2..=0xdf => Some(2),
        0xe0..=0xef => Some(3),
        0xf0..=0xf4 => Some(4),
        _ => None,
    }
}

fn map_csi(sequence: &[u8]) -> Key {
    let Some((&last, parameters)) = sequence.split_last() else {
        return Key::Unknown;
    };
    if matches!(last, b'M' | b'm') {
        if let Some(params) = parameters.strip_prefix(b"<") {
            return parse_sgr_mouse(params, last == b'M');
        }
        return Key::Unknown;
    }
    match last {
        b'A' => Key::Up,
        b'B' => Key::Down,
        b'C' => Key::Right,
        b'D' => Key::Left,
        b'H' => Key::Home,
        b'F' => Key::End,
        b'~' => match first_parameter(parameters) {
            Some(1 | 7) => Key::Home,
            Some(4 | 8) => Key::End,
            Some(5) => Key::PageUp,
            Some(6) => Key::PageDown,
            Some(3) => Key::Delete,
            _ => Key::Unknown,
        },
        _ => Key::Unknown,
    }
}

fn mouse_button(code: u32) -> MouseButton {
    if code & 64 != 0 {
        match code & 3 {
            0 => MouseButton::WheelUp,
            1 => MouseButton::WheelDown,
            2 => MouseButton::WheelLeft,
            _ => MouseButton::WheelRight,
        }
    } else {
        match code & 3 {
            0 => MouseButton::Left,
            1 => MouseButton::Middle,
            2 => MouseButton::Right,
            3 => MouseButton::None,
            _ => MouseButton::Other,
        }
    }
}

/// Parse the parameters of an SGR mouse report (`<b;x;yM` or `<b;x;ym`).
fn parse_sgr_mouse(parameters: &[u8], pressed: bool) -> Key {
    let mut values = [0u32; 3];
    let mut count = 0usize;
    for part in parameters.split(|&byte| byte == b';') {
        if count == values.len() {
            return Key::Unknown;
        }
        let Some(value) = parse_u32(part) else {
            return Key::Unknown;
        };
        values[count] = value;
        count += 1;
    }
    if count != values.len() {
        return Key::Unknown;
    }
    let column = u16::try_from(values[1]).unwrap_or(u16::MAX);
    let row = u16::try_from(values[2]).unwrap_or(u16::MAX);
    let motion = values[0] & 32 != 0;
    let button = mouse_button(values[0]);
    Key::Mouse(MouseEvent {
        button,
        pressed: pressed && !motion,
        motion,
        column,
        row,
    })
}

fn parse_u32(bytes: &[u8]) -> Option<u32> {
    if bytes.is_empty() {
        return None;
    }
    let mut value = 0u32;
    for &byte in bytes {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value
            .saturating_mul(10)
            .saturating_add(u32::from(byte - b'0'));
    }
    Some(value)
}

fn first_parameter(parameters: &[u8]) -> Option<u32> {
    let mut value: u32 = 0;
    let mut any = false;
    for &byte in parameters {
        if byte.is_ascii_digit() {
            any = true;
            value = value
                .saturating_mul(10)
                .saturating_add(u32::from(byte - b'0'));
        } else {
            break;
        }
    }
    any.then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode_all(bytes: &[u8]) -> Vec<Key> {
        let mut decoder = InputDecoder::new();
        decoder.feed(bytes);
        let mut keys = Vec::new();
        while let Some(key) = decoder.next_key() {
            keys.push(key);
        }
        keys
    }

    #[test]
    fn decodes_control_keys_and_enter() {
        assert_eq!(
            decode_all(&[0x03, 0x0a, 0x0b, 0x0d, 0x0e, 0x10, 0x15, 0x17, 0x7f, 0x08]),
            [
                Key::CtrlC,
                Key::CtrlJ,
                Key::CtrlK,
                Key::Enter,
                Key::CtrlN,
                Key::CtrlP,
                Key::CtrlU,
                Key::CtrlW,
                Key::Backspace,
                Key::Backspace,
            ]
        );
    }

    #[test]
    fn decodes_arrow_and_navigation_sequences() {
        assert_eq!(
            decode_all(b"\x1b[A\x1b[B\x1b[C\x1b[D\x1b[H\x1b[F"),
            [
                Key::Up,
                Key::Down,
                Key::Right,
                Key::Left,
                Key::Home,
                Key::End,
            ]
        );
        assert_eq!(
            decode_all(b"\x1bOA\x1bOB\x1bOC\x1bOD\x1bOH\x1bOF"),
            [
                Key::Up,
                Key::Down,
                Key::Right,
                Key::Left,
                Key::Home,
                Key::End,
            ]
        );
        assert_eq!(
            decode_all(b"\x1b[1~\x1b[4~\x1b[7~\x1b[8~\x1b[5~\x1b[6~\x1b[3~"),
            [
                Key::Home,
                Key::End,
                Key::Home,
                Key::End,
                Key::PageUp,
                Key::PageDown,
                Key::Delete,
            ]
        );
    }

    #[test]
    fn ignores_modifiers_but_keeps_direction() {
        assert_eq!(
            decode_all(b"\x1b[1;5A\x1b[1;2B\x1b[5;5~"),
            [Key::Up, Key::Down, Key::PageUp]
        );
    }

    #[test]
    fn handles_sequences_split_across_reads() {
        let mut decoder = InputDecoder::new();
        decoder.feed(b"\x1b");
        assert_eq!(decoder.next_key(), None);
        assert!(decoder.has_pending_escape());
        decoder.feed(b"[");
        assert_eq!(decoder.next_key(), None);
        decoder.feed(b"5");
        assert_eq!(decoder.next_key(), None);
        decoder.feed(b"~");
        assert_eq!(decoder.next_key(), Some(Key::PageUp));
        assert!(!decoder.has_pending());
    }

    #[test]
    fn lone_escape_is_resolved_only_after_timeout() {
        let mut decoder = InputDecoder::new();
        decoder.feed(b"\x1b");
        assert_eq!(decoder.next_key(), None);
        assert!(decoder.has_pending_escape());
        assert_eq!(decoder.expire_pending(), Some(Key::Escape));
        assert!(!decoder.has_pending());

        // An escape followed by a normal byte is Escape and then that byte.
        let mut decoder = InputDecoder::new();
        decoder.feed(b"\x1bq");
        assert_eq!(decoder.next_key(), Some(Key::Escape));
        assert_eq!(decoder.next_key(), Some(Key::Char('q')));
        assert_eq!(decoder.next_key(), None);
    }

    #[test]
    fn timed_out_partial_csi_does_not_swallow_following_text() {
        let mut decoder = InputDecoder::new();
        decoder.feed(b"\x1b[");
        assert_eq!(decoder.next_key(), None);
        assert_eq!(decoder.expire_pending(), Some(Key::Escape));
        assert_eq!(decoder.next_key(), Some(Key::Char('[')));
    }

    #[test]
    fn decodes_utf8_split_at_every_byte_boundary() {
        let bytes = "ñ文🚀".as_bytes();
        let mut decoder = InputDecoder::new();
        let mut keys = Vec::new();
        for byte in bytes {
            decoder.feed(std::slice::from_ref(byte));
            while let Some(key) = decoder.next_key() {
                keys.push(key);
            }
        }
        assert_eq!(keys, [Key::Char('ñ'), Key::Char('文'), Key::Char('🚀')]);
        assert!(!decoder.has_pending_escape());
    }

    fn mouse(button: MouseButton, pressed: bool, column: u16, row: u16) -> Key {
        Key::Mouse(MouseEvent {
            button,
            pressed,
            motion: false,
            column,
            row,
        })
    }

    #[test]
    fn decodes_sgr_mouse_clicks_and_wheel() {
        assert_eq!(
            decode_all(b"\x1b[<0;12;5M\x1b[<0;12;5m\x1b[<2;3;4M"),
            [
                mouse(MouseButton::Left, true, 12, 5),
                mouse(MouseButton::Left, false, 12, 5),
                mouse(MouseButton::Right, true, 3, 4),
            ]
        );
        assert_eq!(
            decode_all(b"\x1b[<64;8;9M\x1b[<65;8;9M\x1b[<66;1;2M\x1b[<67;1;2M"),
            [
                mouse(MouseButton::WheelUp, true, 8, 9),
                mouse(MouseButton::WheelDown, true, 8, 9),
                mouse(MouseButton::WheelLeft, true, 1, 2),
                mouse(MouseButton::WheelRight, true, 1, 2),
            ]
        );
        // Shift/Ctrl/Meta modifier bits do not hide the button.
        assert_eq!(
            decode_all(b"\x1b[<16;2;3M\x1b[<80;2;3M"),
            [
                mouse(MouseButton::Left, true, 2, 3),
                mouse(MouseButton::WheelUp, true, 2, 3),
            ]
        );
    }

    #[test]
    fn decodes_hover_motion_and_drag_events() {
        assert_eq!(
            decode_all(b"\x1b[<35;20;8M\x1b[<32;21;9M"),
            [
                Key::Mouse(MouseEvent {
                    button: MouseButton::None,
                    pressed: false,
                    motion: true,
                    column: 20,
                    row: 8,
                }),
                Key::Mouse(MouseEvent {
                    button: MouseButton::Left,
                    pressed: false,
                    motion: true,
                    column: 21,
                    row: 9,
                }),
            ]
        );
    }

    #[test]
    fn decodes_split_sgr_and_legacy_mouse_reports() {
        let mut decoder = InputDecoder::new();
        decoder.feed(b"\x1b[<0;10;");
        assert_eq!(decoder.next_key(), None);
        assert!(decoder.has_pending_escape());
        decoder.feed(b"7M");
        assert_eq!(
            decoder.next_key(),
            Some(mouse(MouseButton::Left, true, 10, 7))
        );
        assert!(!decoder.has_pending());

        // Legacy X10: button 0, column 3, row 2.
        let mut decoder = InputDecoder::new();
        decoder.feed(&[0x1b, b'[', b'M', 32, 32 + 3, 32 + 2]);
        assert_eq!(
            decoder.next_key(),
            Some(mouse(MouseButton::Left, true, 3, 2))
        );
        assert_eq!(decoder.next_key(), None);

        // Malformed SGR coordinates are ignored without stalling.
        assert_eq!(decode_all(b"\x1b[<0;;2M"), [Key::Unknown]);
    }

    #[test]
    fn invalid_utf8_bytes_are_skipped_without_stalling() {
        let mut decoder = InputDecoder::new();
        decoder.feed(&[0x80, b'a', 0xff, b'b']);
        assert_eq!(decoder.next_key(), Some(Key::Unknown));
        assert_eq!(decoder.next_key(), Some(Key::Char('a')));
        assert_eq!(decoder.next_key(), Some(Key::Unknown));
        assert_eq!(decoder.next_key(), Some(Key::Char('b')));
        assert_eq!(decoder.next_key(), None);
    }
}
