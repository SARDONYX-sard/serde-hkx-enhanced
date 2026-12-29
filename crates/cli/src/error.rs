//! Errors of the CLI. They do not have the path of the file, so callers add it with [`Error::with_path`].
use crate::files::FileKind;
use std::{
    fmt,
    path::{Path, PathBuf},
};

#[derive(Debug)]
pub enum Error {
    WithPath {
        path: PathBuf,
        source: Box<Self>,
    },
    UnsupportedExtension(Option<String>),
    /// Only hkx, hkt and Havok XML can be used here.
    NoHavokFile(FileKind),
    /// The program was built without a Cargo feature.
    NoFeature(&'static str),
    /// The message has everything.
    Other(Box<dyn std::error::Error + Send + Sync>),
    BytesToStdout,
    InvalidHexDump {
        line: usize,
        text: String,
    },

    ReadHkx(hkx::bytes::read::ReadError),
    WriteHkx(hkx::WriteError),
    ReadHkt(Box<hkt::bytes::read::ReadError>),
    /// Bytes or XML
    WriteTagFile(hkt::WriteError),
    ReadXml(hkx::ReadError),
    WriteXml(hkx::WriteError),

    BytesDiffer {
        diff: String,
    },
    /// `check`: see `hkxc verify`
    XmlDiffers {
        check: &'static str,
        detail: String,
    },
    Files {
        total: usize,
        errors: Vec<(PathBuf, Self)>,
    },
    Io(std::io::Error),
}

pub type Result<T, E = Error> = core::result::Result<T, E>;

impl Error {
    /// e.g. a message, or an error of another crate
    pub fn other(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> Self {
        Self::Other(error.into())
    }

    pub fn with_path(self, path: &Path) -> Self {
        Self::WithPath {
            path: path.to_path_buf(),
            source: Box::new(self),
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WithPath { path, source } => write!(f, "{}:\n{source}", path.display()),
            Self::UnsupportedExtension(extension) => {
                f.write_str("the kind of the file is unknown, because the path has ")?;
                match extension {
                    Some(extension) => write!(f, "the extension `{extension}`"),
                    None => f.write_str("no extension"),
                }
            }
            Self::NoHavokFile(kind) => write!(
                f,
                "expected a `.hkx`, `.hkt` or `.xml` file of Havok, and not `.{}`",
                kind.extension()
            ),
            Self::NoFeature(feature) => {
                write!(f, "this program was built without the feature `{feature}`")
            }
            Self::Other(error) => error.fmt(f),
            Self::BytesToStdout => {
                f.write_str("bytes cannot be shown. Use `-o` for the output path")
            }
            Self::InvalidHexDump { line, text } => {
                write!(f, "line {line} is not a hex dump: `{text}`")
            }
            Self::ReadHkx(error) => write!(f, "cannot read the hkx file: {error}"),
            Self::WriteHkx(error) => write!(f, "cannot write the hkx file: {error}"),
            Self::ReadHkt(error) => write!(f, "cannot read the hkt file: {error}"),
            Self::WriteTagFile(error) => write!(f, "cannot write the tag file: {error}"),
            Self::ReadXml(error) => write!(f, "cannot read the XML:\n{error}"),
            Self::WriteXml(error) => write!(f, "cannot write the XML: {error}"),
            Self::BytesDiffer { diff } => {
                write!(f, "the file is not the same (-: input, +: output)\n{diff}")
            }
            Self::XmlDiffers { check, detail } => {
                write!(f, "the XML round trip is not the same [{check}]\n{detail}")
            }
            Self::Files { total, errors } => {
                writeln!(f, "{} of {total} files failed:", errors.len())?;
                for (path, error) in errors {
                    writeln!(f, "- {}:\n  {error}", path.display())?;
                }
                Ok(())
            }
            Self::Io(error) => error.fmt(f),
        }
    }
}

/// There is no `source`, because the messages already have everything.
impl std::error::Error for Error {}
