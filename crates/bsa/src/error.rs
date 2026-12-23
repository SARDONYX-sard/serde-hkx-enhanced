use core::fmt;
use std::{
    io,
    path::{Path, PathBuf},
};
use stdx::TooShort;

#[derive(Debug)]
pub struct Error {
    /// The archive, or the file that is packed.
    pub path: PathBuf,
    pub kind: ErrorKind,
}

#[derive(Debug)]
pub enum ErrorKind {
    Io(io::Error),
    NotArchive,
    /// The list of the files is not complete.
    TooShort,
    Version(u32),
    /// Textures of Fallout 4 are in parts, without their headers.
    TextureArchive,
    Invalid(&'static str),
    /// A file is outside of the archive, or cannot be decompressed.
    Content {
        name: String,
    },
    TooLarge {
        limit: &'static str,
    },
    /// Folders have at most 254 bytes in a `.bsa`, and files 65535 in a `.ba2`.
    LongName {
        name: String,
    },
    /// The game only knows the hash of a name.
    SameHash {
        name: String,
        other: String,
    },
}

impl Error {
    pub(crate) fn io(path: &Path) -> impl FnOnce(io::Error) -> Self + '_ {
        move |error| ErrorKind::Io(error).at(path)
    }
}

impl ErrorKind {
    pub(crate) fn at(self, path: &Path) -> Error {
        Error {
            path: path.to_owned(),
            kind: self,
        }
    }
}

impl From<TooShort> for ErrorKind {
    fn from(_: TooShort) -> Self {
        Self::TooShort
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: ", self.path.display())?;
        match &self.kind {
            ErrorKind::Io(error) => write!(f, "{error}"),
            ErrorKind::NotArchive => f.write_str("this is not a `.bsa` or `.ba2` archive"),
            ErrorKind::TooShort => f.write_str(TooShort::MESSAGE),
            ErrorKind::Version(version) => {
                write!(f, "version {version} of the archive is not supported")
            }
            ErrorKind::TextureArchive => {
                f.write_str("`.ba2` archives with textures (DX10) are not supported")
            }
            ErrorKind::Invalid(message) => f.write_str(message),
            ErrorKind::Content { name } => {
                write!(f, "`{name}` is incomplete or cannot be decompressed")
            }
            ErrorKind::TooLarge { limit } => write!(f, "larger than the limit of {limit}"),
            ErrorKind::LongName { name } => write!(f, "the name is too long: `{name}`"),
            ErrorKind::SameHash { name, other } => write!(
                f,
                "the game cannot tell `{name}` and `{other}` apart, because their names have the same hash"
            ),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.kind {
            ErrorKind::Io(error) => Some(error),
            _ => None,
        }
    }
}
