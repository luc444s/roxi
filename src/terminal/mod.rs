//! Terminal layer.
//!
//! All `unsafe` FFI lives in the private details of [`raw`] and [`signals`].
//! The rest of Roxi talks to this module through safe Rust APIs.

pub mod ansi;
pub mod input;
pub mod raw;
pub mod renderer;
pub mod signals;
pub mod theme;

pub use ansi::{ColorMode, Style};
pub use input::{ESC_TIMEOUT_MS, InputDecoder, Key, MouseButton, MouseEvent};
pub use raw::{POLLERR, POLLHUP, POLLIN, POLLNVAL, PollFd, RawMode, poll_fds};
pub use renderer::{Frame, Line, Renderer, Theme};
pub use signals::{SignalEvents, SignalFd};
pub use theme::ThemeKind;
