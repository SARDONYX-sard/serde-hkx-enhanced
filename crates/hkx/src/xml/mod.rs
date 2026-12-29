//! XML format of the original SDK (`hkxcmd`, `hkxconv` and FNIS use it).
//!
//! ```xml
//! <hkobject name="#0010" class="hkbProjectData" signature="0x13a39ba7">
//!     <!-- memSizeAndFlags SERIALIZE_IGNORED -->
//!     <hkparam name="stringData">#0009</hkparam>
//! </hkobject>
//! ```
use hkx_schema::Kind;

pub mod read;
pub mod values;
pub mod write;

/// XML has no null string, so this character (`␀`) is used.
const NULL_STRING: char = '\u{2400}';

/// How many numbers each `(...)` of a math type has. In memory each has four.
///
/// `None`: this is not a math type.
#[must_use]
pub const fn math_rows(kind: Kind) -> Option<&'static [usize]> {
    Some(match kind {
        Kind::Vector4 | Kind::Quaternion => &[4],
        Kind::Matrix3 | Kind::Rotation => &[3, 3, 3],
        Kind::QsTransform => &[3, 4, 3],
        Kind::Matrix4 => &[4, 4, 4, 4],
        Kind::Transform => &[3, 3, 3, 3],
        _ => return None,
    })
}
