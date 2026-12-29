//! Errors that all formats have
use core::fmt;
use hkx_schema::Kind;
use stdx::{failure::Failure, place::Place};
use winnow_ext::ReadableError;

/// Why a value of a document cannot be written.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ValueError {
    MissingObject {
        name: String,
    },
    UnknownEvent {
        name: String,
    },
    UnknownVariable {
        name: String,
    },
    OutOfRange {
        index: usize,
        kind: Kind,
    },
    WrongType {
        expected: Kind,
        actual: &'static str,
    },
    WrongLength {
        expected: usize,
        actual: usize,
    },
}

impl fmt::Display for ValueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingObject { name } => write!(f, "the object `{name}` does not exist"),
            Self::UnknownEvent { name } => write!(f, "there is no event `{name}`"),
            Self::UnknownVariable { name } => write!(f, "there is no variable `{name}`"),
            Self::OutOfRange { index, kind } => {
                write!(
                    f,
                    "the event or variable has index {index}, which does not fit in {kind}"
                )
            }
            Self::WrongType { expected, actual } => {
                write!(f, "expected {expected}, but got {actual}")
            }
            Self::WrongLength { expected, actual } => {
                write!(
                    f,
                    "expected {expected} bytes, elements or fields, but got {actual}"
                )
            }
        }
    }
}

impl std::error::Error for ValueError {}

/// Why XML could not be read, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XmlError {
    /// `None`: not in an object.
    pub place: Option<Place>,
    /// Message, line and column.
    pub source: Box<ReadableError>,
}

impl XmlError {
    /// `text` is where the failure is, to show its line.
    #[cold]
    #[must_use]
    pub fn new(failure: Failure, text: &str) -> Self {
        Self {
            place: failure.place,
            source: Box::new(ReadableError::from_display(
                failure.message,
                text,
                failure.position,
            )),
        }
    }
}

impl fmt::Display for XmlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.source)?;
        match &self.place {
            Some(place) => write!(f, "\n  in {place}"),
            None => Ok(()),
        }
    }
}

impl std::error::Error for XmlError {}
