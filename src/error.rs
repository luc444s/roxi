//! Error type shared by the library and the binary.

use std::fmt;
use std::io;

/// Convenient result alias used throughout Roxi.
pub type Result<T> = std::result::Result<T, Error>;

/// All recoverable errors produced by Roxi.
#[derive(Debug)]
pub enum Error {
    /// An operating-system error.
    Io(io::Error),
    /// An invalid command line invocation.
    Cli(String),
    /// No usable controlling terminal is available.
    NoTerminal(String),
    /// Any other user-facing error.
    Message(String),
}

impl Error {
    /// Build a user-facing error from anything displayable.
    pub fn msg(message: impl Into<String>) -> Self {
        Self::Message(message.into())
    }

    /// Build a CLI error.
    pub fn cli(message: impl Into<String>) -> Self {
        Self::Cli(message.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "{err}"),
            Self::Cli(message) => write!(f, "{message}"),
            Self::NoTerminal(message) => write!(f, "{message}"),
            Self::Message(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}
