//! Freedesktop desktop-entry support: parser and `Exec` expansion.

pub mod exec;
pub mod host;
pub mod instance;
pub mod parser;

pub use exec::{ExecContext, ExecError, expand_exec, lex_command_line, lex_command_line_lossy};
pub use host::{host_command, launch_desktop};
pub use instance::{InstanceLock, mark_lock_close_on_exec};
pub use parser::{DesktopEntry, ParseError, parse_desktop};
