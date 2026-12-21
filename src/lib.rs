//! Roxi — a tiny, terminal-only application launcher.
//!
//! The crate is split into independent layers so that the binary entry point
//! stays tiny and every subsystem can be tested without a terminal:
//!
//! * [`cli`] parses command line arguments.
//! * [`search`] implements allocation-free fuzzy scoring.
//! * [`desktop`] parses and expands freedesktop `.desktop` entries.
//! * [`modes`] contains the `drun`, `run` and `dmenu` business logic.
//! * [`terminal`] owns every terminal escape sequence and all `unsafe` FFI.
//! * [`process`] launches or replaces processes without an intermediate shell.
//! * [`app`] wires the event loop, state and renderer together.

#![deny(unsafe_op_in_unsafe_fn)]

pub mod app;
pub mod cli;
pub mod config;
pub mod desktop;
pub mod error;
pub mod modes;
pub mod process;
pub mod search;
pub mod terminal;
