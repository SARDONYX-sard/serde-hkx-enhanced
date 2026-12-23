use core::fmt;

/// The document has no skeleton or animation that can be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadError {
    NoSkeleton,
    NoAnimation {
        /// Class of an animation that is stored in another way.
        found: Option<&'static str>,
    },
    /// The field is missing, or its value does not fit to the others.
    Field {
        class: &'static str,
        field: &'static str,
    },
    /// Parents must come first.
    BoneBeforeParent {
        bone: String,
    },
    /// Two actors are in the animation, but none of them has the bones of this skeleton.
    OtherSkeleton {
        bone: String,
    },
    Spline {
        block: usize,
        track: usize,
        reason: &'static str,
    },
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSkeleton => f.write_str("the file has no `hkaSkeleton`"),
            Self::NoAnimation { found: None } => f.write_str("the file has no animation"),
            Self::NoAnimation { found: Some(class) } => {
                write!(f, "`{class}` is not a supported kind of animation")
            }
            Self::Field { class, field } => write!(f, "`{class}.{field}` is missing or broken"),
            Self::BoneBeforeParent { bone } => {
                write!(f, "the bone `{bone}` comes before its parent")
            }
            Self::OtherSkeleton { bone } => write!(
                f,
                "the animation is for other skeletons. This one has no bone `{bone}`"
            ),
            Self::Spline {
                block,
                track,
                reason,
            } => write!(
                f,
                "track {track} in block {block} of the animation: {reason}"
            ),
        }
    }
}

impl std::error::Error for ReadError {}

/// The animation cannot be stored.
#[derive(Debug, Clone, PartialEq)]
pub enum WriteError {
    /// There must be one track for each bone.
    Tracks {
        bones: usize,
        tracks: usize,
    },
    FrameRate(f32),
    /// A number is infinite or NaN.
    NotFinite {
        bone: String,
    },
    TooLarge,
    /// The version of Havok has no such class.
    Class(&'static str),
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tracks { bones, tracks } => write!(
                f,
                "the skeleton has {bones} bones, but the animation moves {tracks}"
            ),
            Self::FrameRate(rate) => write!(f, "{rate} is not a valid frame rate"),
            Self::NotFinite { bone } => {
                write!(f, "a transform of the bone `{bone}` is not a finite number")
            }
            Self::TooLarge => f.write_str("the animation is too large"),
            Self::Class(class) => write!(f, "`{class}` is not known"),
        }
    }
}

impl std::error::Error for WriteError {}
