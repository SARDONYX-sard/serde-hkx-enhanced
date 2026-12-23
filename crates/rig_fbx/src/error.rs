use core::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The text is not valid.
    Text { line: usize, message: &'static str },
    /// The binary file is not valid.
    Binary {
        offset: usize,
        message: &'static str,
    },
    /// The file has no such node, or not all of its contents.
    Missing(&'static str),
    /// There is no animation with this name.
    OtherAnimations { name: String, names: Vec<String> },
    /// Bones of the skeleton that are not in the file.
    MissingBones(Vec<String>),
    /// More than one bone has this name.
    SameBone(String),
    /// The time range is not a useful number of frames.
    Range,
    /// The file to write would have more than 4 GiB.
    TooLarge,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text { line, message } => write!(f, "line {line}: {message}"),
            Self::Binary { offset, message } => write!(f, "offset {offset:#x}: {message}"),
            Self::Missing(name) => write!(f, "the FBX file has no {name}"),
            Self::OtherAnimations { name, names } => {
                write!(
                    f,
                    "the FBX file has no animation `{name}`, but {}",
                    List(names)
                )
            }
            Self::MissingBones(names) => write!(
                f,
                "the FBX file is for another skeleton, or bones were renamed or removed: {}",
                List(names)
            ),
            Self::SameBone(name) => write!(f, "the FBX file has more than one bone `{name}`"),
            Self::Range => f.write_str("the time range of the animation is not valid"),
            Self::TooLarge => f.write_str("an FBX file cannot be larger than 4 GiB"),
        }
    }
}

impl std::error::Error for Error {}

/// The first ones, and how many more there are.
struct List<'a>(&'a [String]);

impl fmt::Display for List<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const MAX: usize = 5;
        for (index, name) in self.0.iter().take(MAX).enumerate() {
            let separator = if index > 0 { ", " } else { "" };
            write!(f, "{separator}`{name}`")?;
        }
        match self.0.len().saturating_sub(MAX) {
            0 => Ok(()),
            more => write!(f, " and {more} more"),
        }
    }
}
