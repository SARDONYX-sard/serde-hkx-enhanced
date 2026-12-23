use core::fmt;
use std::io;

#[derive(Debug)]
pub enum Error {
    /// The plugin is broken.
    Plugin {
        offset: usize,
        message: &'static str,
    },
    /// The XML is not valid.
    Xml { line: usize, message: &'static str },
    /// The XML cannot be written.
    Io(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Plugin { offset, message } => write!(f, "offset {offset:#x}: {message}"),
            Self::Xml { line, message } => write!(f, "line {line}: {message}"),
            Self::Io(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {}
