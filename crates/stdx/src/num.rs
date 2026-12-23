//! The only place where numbers are converted with `as`.
//!
//! All other crates forbid it, because it changes numbers without a warning.
#![allow(clippy::as_conversions, reason = "This is what the module is for")]
#![allow(
    clippy::inline_always,
    clippy::missing_const_for_fn,
    reason = "One instruction. Conversions of floats are not `const`, so that this is not promised."
)]

/// Lossless. All targets have at least 32 bit pointers.
#[inline(always)]
#[must_use]
pub const fn to_usize(n: u32) -> usize {
    const { assert!(usize::BITS >= u32::BITS) }
    n as usize
}

/// Lossless. All targets have at most 64 bit pointers.
#[inline(always)]
#[must_use]
pub const fn to_u64(n: usize) -> u64 {
    const { assert!(usize::BITS <= u64::BITS) }
    n as u64
}

/// The largest `u32` if it does not fit.
///
/// For numbers that fit, or where the size of everything is checked at the end.
#[inline(always)]
#[must_use]
pub fn saturate_u32(n: impl TryInto<u32>) -> u32 {
    n.try_into().unwrap_or(u32::MAX)
}

/// Exact up to 2^24.
#[inline(always)]
#[must_use]
pub fn to_f32(n: usize) -> f32 {
    n as f32
}

/// Exact up to 2^53.
#[inline(always)]
#[must_use]
pub fn to_f64(n: usize) -> f64 {
    n as f64
}

/// Exact up to 2^53.
#[inline(always)]
#[must_use]
pub fn int_to_f64(n: i64) -> f64 {
    n as f64
}

/// The nearest `f32`.
#[inline(always)]
#[must_use]
pub fn narrow(n: f64) -> f32 {
    n as f32
}

/// The nearest integer. Values out of range become the smallest or the largest one, and NaN 0.
#[inline(always)]
#[must_use]
pub fn round_to_i64(n: f64) -> i64 {
    n.round() as i64
}

/// The nearest integer. Values out of range become 0 or the largest one, and NaN 0.
#[inline(always)]
#[must_use]
pub fn round_to_usize(n: f64) -> usize {
    n.round() as usize
}

/// The nearest integer. Values out of range become 0 or the largest one, and NaN 0.
#[inline(always)]
#[must_use]
pub fn round_to_u16(n: f32) -> u16 {
    // `round` is a function call for CPUs without SSE4.1. There are no negative results, so this is the same.
    (n + 0.5) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn out_of_range() {
        assert_eq!(saturate_u32(7usize), 7);
        assert_eq!(saturate_u32(1u64 << 32), u32::MAX);
        for (n, expected) in [
            (65535.6, u16::MAX),
            (-9.0, 0),
            (f32::NAN, 0),
            (2.5, 3),
            (2.4, 2),
        ] {
            assert_eq!(round_to_u16(n), expected);
        }
        assert_eq!(round_to_usize(-1.0), 0);
        assert_eq!(round_to_i64(f64::NAN), 0);
        assert_eq!(round_to_i64(-1.5), -2);
    }
}
