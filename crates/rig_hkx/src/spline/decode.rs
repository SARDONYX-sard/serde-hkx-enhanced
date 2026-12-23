// SPDX-FileCopyrightText: 2016-2023 Lukas Cone
// SPDX-FileCopyrightText: SARDONYX
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Ported from HavokLib:
// - https://github.com/PredatorCZ/HavokLib/blob/ef5d5c6f5ab8d7f32cb4e8983300b8db61e4dc6b/source/hka_spline_decompressor.cpp#L22 Read32Quat, Read40Quat, Read48Quat
// - https://github.com/PredatorCZ/HavokLib/blob/ef5d5c6f5ab8d7f32cb4e8983300b8db61e4dc6b/source/hka_spline_decompressor.cpp#L141 FindKnotSpan, GetSinglePoint
// - https://github.com/PredatorCZ/HavokLib/blob/ef5d5c6f5ab8d7f32cb4e8983300b8db61e4dc6b/source/hka_spline_decompressor.cpp#L245 TransformSplineBlock::Assign
// - https://github.com/PredatorCZ/HavokLib/blob/ef5d5c6f5ab8d7f32cb4e8983300b8db61e4dc6b/source/hka_spline_decompressor.cpp#L410 hkaSplineDecompressor::Assign
// - https://github.com/PredatorCZ/HavokLib/blob/ef5d5c6f5ab8d7f32cb4e8983300b8db61e4dc6b/source/hka_spline_decompressor.hpp
use super::{FORMAT_16_BIT, FORMAT_40_BIT, STEP_40, ZERO_40};
use rig::{Quat, Transform, Vec3, normalize};
use stdx::{Reader, num};

type Result<T> = std::result::Result<T, &'static str>;

/// The highest degree that is used is 3.
const MAX_DEGREE: usize = 4;

/// Reads the tracks of one block, one after the other.
pub struct Block<'a> {
    kinds: std::slice::Iter<'a, [u8; 4]>,
    input: Reader<'a>,
}

impl<'a> Block<'a> {
    pub fn new(data: &'a [u8], tracks: usize, float_tracks: usize) -> Result<Self> {
        let mut input = Reader::new(data);
        let kinds = input.arrays(tracks)?;
        input.skip(float_tracks)?;
        input.align(4);
        Ok(Self {
            kinds: kinds.iter(),
            input,
        })
    }

    /// Writes the next track to `frames`, which are those of this block.
    pub fn next_track(&mut self, frames: &mut [Transform]) -> Result<()> {
        let [formats, position, rotation, scale] =
            *self.kinds.next().ok_or("the track is missing")?;
        let input = &mut self.input;
        read_vector(input, position, formats & 3, 0.0)?
            .sample(frames, |frame, value| frame.position = value);
        read_rotation(input, rotation, (formats >> 2) & 0xf)?
            .sample(frames, |frame, value| frame.rotation = normalize(value));
        read_vector(input, scale, formats >> 6, 1.0)?
            .sample(frames, |frame, value| frame.scale = value);
        Ok(())
    }
}

/// A position or a scale. Axes without a value are `default`.
fn read_vector<'a>(
    input: &mut Reader<'a>,
    kinds: u8,
    format: u8,
    default: f32,
) -> Result<Curve<'a, 3>> {
    let has_curve = [0x10, 0x20, 0x40].map(|bit| kinds & bit != 0);
    let is_constant = [1, 2, 4].map(|bit| kinds & bit != 0);
    if has_curve == [false; 3] {
        let mut value = [default; 3];
        for (value, is_constant) in value.iter_mut().zip(is_constant) {
            if is_constant {
                *value = input.f32()?;
            }
        }
        return Ok(Curve::Constant(value));
    }

    let (knots, count) = read_knots(input)?;
    input.align(4);
    // The lowest value and the size of the range. The size is 0 without a curve.
    let mut axes = [(default, 0.0, false); 3];
    for ((axis, has_curve), is_constant) in axes.iter_mut().zip(has_curve).zip(is_constant) {
        if has_curve {
            let low = input.f32()?;
            *axis = (low, input.f32()? - low, true);
        } else if is_constant {
            axis.0 = input.f32()?;
        }
    }
    let mut points = Vec::with_capacity(count);
    for _ in 0..count {
        let mut point = [0.0; 3];
        for (value, (low, range, has_curve)) in point.iter_mut().zip(axes) {
            *value = low;
            if has_curve {
                let share = match format {
                    0 => f32::from(input.u8()?) / 255.0,
                    FORMAT_16_BIT => f32::from(input.u16()?) / 65535.0,
                    _ => return Err("unknown format of a position or scale"),
                };
                *value += range * share;
            }
        }
        points.push(point);
    }
    input.align(4);
    Ok(Curve::Spline(knots, points))
}

fn read_rotation<'a>(input: &mut Reader<'a>, kinds: u8, format: u8) -> Result<Curve<'a, 4>> {
    let align = match format {
        0 | 5 => 4,
        2 => 2,
        _ => 1,
    };
    let curve = if kinds & 0xf0 != 0 {
        let (knots, count) = read_knots(input)?;
        input.align(align);
        let points: Result<_> = (0..count).map(|_| read_quat(input, format)).collect();
        Curve::Spline(knots, points?)
    } else if kinds & 0x0f != 0 {
        input.align(align);
        Curve::Constant(read_quat(input, format)?)
    } else {
        Curve::Constant(Transform::IDENTITY.rotation)
    };
    input.align(4);
    Ok(curve)
}

/// Also returns the number of control points.
fn read_knots<'a>(input: &mut Reader<'a>) -> Result<(Knots<'a>, usize)> {
    let count = usize::from(input.u16()?).saturating_add(1);
    let degree = usize::from(input.u8()?);
    if degree > MAX_DEGREE || degree >= count {
        return Err("unknown degree of a curve");
    }
    let knots = input.take(count.saturating_add(degree).saturating_add(1))?;
    Ok((Knots { degree, knots }, count))
}

fn read_quat(input: &mut Reader<'_>, format: u8) -> Result<Quat> {
    Ok(match format {
        0 => polar(input.u32()?),
        FORMAT_40_BIT => {
            let [a, b, c, d, e] = input.array()?;
            let part = |low: u8, high: u8| f32::from(u16::from_le_bytes([low, high]) & 0xfff);
            let parts = [part(a, b), part((b >> 4) | (c << 4), c >> 4), part(d, e)];
            smallest_three(
                parts.map(|part| (part - ZERO_40) * STEP_40),
                (e >> 4) & 3,
                e & 0x40 != 0,
            )
        }
        2 => {
            let parts = [input.u16()?, input.u16()?, input.u16()?];
            let [a, b, c] = parts.map(|part| part & 0x8000 != 0);
            smallest_three(
                parts.map(|part| (f32::from(part & 0x7fff) - 16383.0) * 0.000_043_161),
                u8::from(a) | (u8::from(b) << 1),
                c,
            )
        }
        5 => input.floats()?,
        _ => return Err("unknown format of a rotation"),
    })
}

/// The largest part is missing. It follows from the length, which is always 1.
fn smallest_three([a, b, c]: Vec3, missing: u8, is_negative: bool) -> Quat {
    let largest = (1.0 - a * a - b * b - c * c).max(0.0).sqrt();
    let largest = if is_negative { -largest } else { largest };
    match missing {
        0 => [largest, a, b, c],
        1 => [a, largest, b, c],
        2 => [a, b, largest, c],
        _ => [a, b, c, largest],
    }
}

/// 32 bits: `w`, the direction of the others as two angles, and four signs.
fn polar(bits: u32) -> Quat {
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};
    let real = |bits: u32| num::to_f32(num::to_usize(bits));
    let w = real((bits >> 18) & 0x3ff) / 1023.0;
    let w = 1.0 - w * w;
    let angles = real(bits & 0x3_ffff);
    let mut phi = angles.sqrt().floor();
    let mut theta = 0.0;
    if phi > 0.0 {
        theta = FRAC_PI_4 * (angles - phi * phi) / phi;
        phi *= FRAC_PI_2 / 511.0;
    }

    let length = (1.0 - w * w).max(0.0).sqrt();
    let (sin_phi, cos_phi) = phi.sin_cos();
    let (sin_theta, cos_theta) = theta.sin_cos();
    let sign = |bit: u32| if bits & bit == 0 { 1.0 } else { -1.0 };
    [
        sin_phi * cos_theta * length * sign(1 << 28),
        sin_phi * sin_theta * length * sign(1 << 29),
        cos_phi * length * sign(1 << 30),
        w * sign(1 << 31),
    ]
}

enum Curve<'a, const N: usize> {
    Constant([f32; N]),
    Spline(Knots<'a>, Vec<[f32; N]>),
}

impl<const N: usize> Curve<'_, N> {
    fn sample(&self, frames: &mut [Transform], set: impl Fn(&mut Transform, [f32; N])) {
        match self {
            Self::Constant(value) => {
                for frame in frames {
                    set(frame, *value);
                }
            }
            // The degree is known at compile time, so the compiler can unroll the loops.
            Self::Spline(knots, points) => match knots.degree {
                0 => knots.sample::<0, N>(points, frames, set),
                1 => knots.sample::<1, N>(points, frames, set),
                2 => knots.sample::<2, N>(points, frames, set),
                3 => knots.sample::<3, N>(points, frames, set),
                _ => knots.sample::<MAX_DEGREE, N>(points, frames, set),
            },
        }
    }
}

/// Places in time, counted in frames. There are `degree + 1` more than control points.
struct Knots<'a> {
    degree: usize,
    knots: &'a [u8],
}

impl Knots<'_> {
    /// Sets the value of each frame. `points`: control points
    fn sample<const DEGREE: usize, const N: usize>(
        &self,
        points: &[[f32; N]],
        frames: &mut [Transform],
        set: impl Fn(&mut Transform, [f32; N]),
    ) {
        let last = f32::from(self.knots.last().copied().unwrap_or_default());
        // Behind the first knot, which has no influence.
        let knots = self.knots.get(1..).unwrap_or_default();
        // The knots between control points
        let inner = self
            .knots
            .get(DEGREE.saturating_add(1)..points.len())
            .unwrap_or_default();
        let mut inner = inner.iter().peekable();
        let mut first = 0_usize;
        for (index, out) in frames.iter_mut().enumerate() {
            let frame = num::to_f32(index).min(last);
            while inner.next_if(|knot| f32::from(**knot) <= frame).is_some() {
                first = first.saturating_add(1);
            }
            let near = knots.get(first..).unwrap_or_default();
            let points = points.get(first..).unwrap_or_default();
            let weights = weigh::<DEGREE>(near, frame);
            let mut sum = [0.0; N];
            for (point, weight) in points.iter().zip(weights).take(DEGREE.saturating_add(1)) {
                // One SIMD instruction for a rotation, because the numbers of a point are next to each other.
                for (sum, value) in sum.iter_mut().zip(point) {
                    *sum += value * weight;
                }
            }
            set(out, sum);
        }
    }
}

/// The weights of the `DEGREE + 1` control points that matter at `frame`.
///
/// See "The NURBS Book", algorithm A2.2.
///
/// Intrinsics and `mul_add` are not faster, see `docs/performance.md`.
#[expect(clippy::indexing_slicing, reason = "`DEGREE <= MAX_DEGREE`")]
#[inline]
fn weigh<const DEGREE: usize>(near: &[u8], frame: f32) -> [f32; MAX_DEGREE + 1] {
    let mut knots = [0.0; MAX_DEGREE * 2];
    for (knot, near) in knots.iter_mut().zip(near).take(DEGREE.saturating_mul(2)) {
        *knot = f32::from(*near);
    }
    let mut weights = [0.0; MAX_DEGREE + 1];
    weights[0] = 1.0;
    for i in 1..=DEGREE {
        let mut carry = 0.0;
        let left = &knots[DEGREE.saturating_sub(i)..];
        for ((weight, left), right) in weights[..i].iter_mut().zip(left).zip(&knots[DEGREE..]) {
            let width = right - left;
            let part = if width > 0.0 { *weight / width } else { 0.0 };
            *weight = carry + (right - frame) * part;
            carry = (frame - left) * part;
        }
        weights[i] = carry;
    }
    weights
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_curve_passes_its_ends() {
        let sample = |knots: Knots<'_>, points: &[[f32; 3]]| {
            let mut frames = vec![Transform::IDENTITY; 10];
            Curve::Spline(knots, points.to_vec())
                .sample(&mut frames, |frame, p| frame.position = p);
            frames
                .iter()
                .map(|frame| frame.position[0])
                .collect::<Vec<_>>()
        };
        let knots = Knots {
            degree: 3,
            knots: &[0, 0, 0, 0, 2, 5, 5, 5, 5],
        };
        let points = [0.0, 1.0, 4.0, 2.0, 7.0].map(|x| [x; 3]);
        let values = sample(knots, &points);
        assert_eq!((values[0], values[5], values[9]), (0.0, 7.0, 7.0));
        for step in 0..=20u8 {
            let weights = weigh::<3>(&[0, 0, 0, 2, 5, 5], f32::from(step) / 10.0);
            assert!((weights.iter().sum::<f32>() - 1.0).abs() < 1.0e-5);
        }
        // A straight line stays one.
        let line = Knots {
            degree: 1,
            knots: &[0, 0, 4, 4],
        };
        assert_eq!(
            sample(line, &[[1.0; 3], [3.0; 3]])[..5],
            [1.0, 1.5, 2.0, 2.5, 3.0]
        );
    }

    #[test]
    fn packed_rotations() {
        let quat = |format, bytes: &[u8]| {
            let mut reader = Reader::new(bytes);
            read_quat(&mut reader, format).unwrap()
        };
        let assert_near = |a: Quat, b: Quat| {
            let is_near = a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1.0e-3);
            assert!(is_near, "{a:?} != {b:?}");
        };
        const HALF: f32 = std::f32::consts::FRAC_1_SQRT_2;

        // Parts: highest value, 0, 0. The missing one is `y`, and negative.
        let parts = [0x7ffeu16, 0x3fff | 0x8000 | (1 << 15), 0x3fff | 0x8000];
        let bytes: Vec<u8> = parts.iter().flat_map(|part| part.to_le_bytes()).collect();
        assert_near(quat(2, &bytes), [HALF, 0.0, -HALF, 0.0]);

        // The same with 40 bits
        let bits = 4094u64 | (2047 << 12) | (2047 << 24) | (2 << 36) | (1 << 38);
        assert_near(
            quat(FORMAT_40_BIT, &bits.to_le_bytes()),
            [HALF, 0.0, -HALF, 0.0],
        );

        for bits in [0u32, 0x3_ffff, 0x1234_5678, u32::MAX] {
            let length = polar(bits).iter().map(|v| v * v).sum::<f32>();
            assert!((length - 1.0).abs() < 1.0e-3);
        }
    }
}
