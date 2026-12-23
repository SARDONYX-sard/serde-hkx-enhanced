//! XML format of the original SDK (`hkxcmd`, `hkxconv` and FNIS use it).
//!
//! ```xml
//! <hkobject name="#0010" class="hkbProjectData" signature="0x13a39ba7">
//!     <!-- memSizeAndFlags SERIALIZE_IGNORED -->
//!     <hkparam name="stringData">#0009</hkparam>
//! </hkobject>
//! ```
use hkx_schema::Kind;

pub mod entity;
pub mod read;
pub mod scan;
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

/// `hkHalf` is the upper half of an [`f32`].
#[must_use]
pub const fn half_to_f32(half: u16) -> f32 {
    let [low, high] = half.to_le_bytes();
    f32::from_le_bytes([0, 0, low, high])
}

/// Rounds to the nearest.
///
/// XML has only 6 decimal places, so `0.298828125` is read as `0.298828`. Without rounding this would
/// become the number before it.
#[must_use]
pub const fn f32_to_half(real: f32) -> u16 {
    let [a, b, low, high] = real.to_le_bytes();
    let half = u16::from_le_bytes([low, high]);
    if real.is_nan() {
        return half | 0x0040; // The upper bits of the NaN could be those of infinity.
    }
    let rest = u16::from_le_bytes([a, b]);
    let round_up = rest > 0x8000 || (rest == 0x8000 && !half.is_multiple_of(2));
    match round_up {
        true => half.wrapping_add(1),
        false => half,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_survives_six_decimal_places() {
        for half in 0..=u16::MAX {
            let real = half_to_f32(half);
            if real.is_nan() || (real != 0.0 && real.abs() < 0.001) {
                continue;
            }
            let read: f32 = format!("{real:.6}").parse().unwrap();
            assert_eq!(f32_to_half(read), half, "{real}");
        }
    }
}
