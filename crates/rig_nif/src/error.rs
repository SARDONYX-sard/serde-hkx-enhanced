use core::fmt;
use stdx::TooShort;

/// The file cannot be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub kind: ErrorKind,
    /// Number and type of the block with the problem.
    pub block: Option<(usize, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorKind {
    /// The file or the block is shorter than its contents.
    TooShort,
    NotNif,
    /// Of another game.
    Version {
        version: u32,
        user_version: u32,
        bethesda_version: u32,
    },
    /// A reference to a block or a string that does not exist.
    Missing(&'static str),
    Invalid(&'static str),
    /// No bone of the animation is in the skeleton.
    OtherSkeleton {
        bone: String,
    },
}

impl From<ErrorKind> for Error {
    fn from(kind: ErrorKind) -> Self {
        Self { kind, block: None }
    }
}

impl From<TooShort> for ErrorKind {
    fn from(_: TooShort) -> Self {
        Self::TooShort
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some((index, name)) = &self.block {
            write!(f, "block {index} (`{name}`): ")?;
        }
        match &self.kind {
            ErrorKind::TooShort => f.write_str(TooShort::MESSAGE),
            ErrorKind::NotNif => f.write_str("this is not a NIF or KF file"),
            ErrorKind::Version {
                version,
                user_version,
                bethesda_version,
            } => {
                let [a, b, c, d] = version.to_be_bytes();
                write!(
                    f,
                    "version {a}.{b}.{c}.{d} with user version {user_version} and Bethesda version \
                     {bethesda_version} is not of Skyrim (20.2.0.7, 12, 83 or 100)"
                )
            }
            ErrorKind::Missing(name) => write!(f, "{name} is missing"),
            ErrorKind::Invalid(message) => f.write_str(message),
            ErrorKind::OtherSkeleton { bone } => write!(
                f,
                "the animation is for another skeleton. This one has no bone `{bone}`"
            ),
        }
    }
}

impl std::error::Error for Error {}
