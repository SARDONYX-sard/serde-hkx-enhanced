// SPDX-FileCopyrightText: 2021 Bad Dog
// SPDX-FileCopyrightText: SARDONYX
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Reference:
// - https://github.com/BadDogSkyrim/PyNifly/blob/7fd4644f5a6416c1502983b7d49a853eb0d24509/io_scene_nifly/hkx/anim_skyrim.py#L1016
use super::{FORMAT_16_BIT, FORMAT_40_BIT, STEP_40, ZERO_40};
use crate::WriteError;
use rig::{Quat, Transform, dot, normalize};
use stdx::num;

/// Frames of one block. The last one is also the first of the next block.
///
/// Knots have one byte, so there cannot be more.
pub const MAX_FRAMES: usize = 256;

/// Smaller movements are none.
const EPSILON: f32 = 1.0e-5;

/// `hkaSplineCompressedAnimation.data`, and where the parts of its blocks are.
#[derive(Debug, Default)]
pub struct Encoded {
    pub data: Vec<u8>,
    /// `blockOffsets`: the start of each block in `data`.
    pub block_offsets: Vec<u32>,
    /// `floatBlockOffsets`: the end of the transforms of each block, from the start of the block.
    ///
    /// The float tracks would follow there. The game reads it for each block even if there are no such
    /// tracks, and crashes without it.
    pub float_block_offsets: Vec<u32>,
    /// `transformOffsets`: the start of each track in each block, from the start of the block.
    ///
    /// Whoever reads one track alone needs it.
    pub transform_offsets: Vec<u32>,
}

/// Compresses the tracks.
///
/// There is one control point for each frame, with straight lines between them.
pub fn encode<'a>(
    tracks: impl Iterator<Item = &'a [Transform]> + Clone,
    blocks: usize,
) -> Result<Encoded, WriteError> {
    let offset = |n: usize| u32::try_from(n).map_err(|_| WriteError::TooLarge);
    let mut encoded = Encoded {
        data: Vec::new(),
        block_offsets: Vec::with_capacity(blocks),
        float_block_offsets: Vec::with_capacity(blocks),
        transform_offsets: Vec::new(),
    };
    let mut kinds = Vec::new();
    let kinds_size = tracks.clone().count().saturating_mul(4);
    let mut body = Vec::new();
    let mut rotations = Vec::with_capacity(MAX_FRAMES);
    for block in 0..blocks {
        kinds.clear();
        body.clear();
        for track in tracks.clone() {
            let start = block.saturating_mul(MAX_FRAMES.saturating_sub(1));
            let end = start.saturating_add(MAX_FRAMES).min(track.len());
            let frames = track.get(start..end).unwrap_or_default();
            encoded
                .transform_offsets
                .push(offset(kinds_size.saturating_add(body.len()))?);

            const FORMATS: u8 = FORMAT_16_BIT | (FORMAT_40_BIT << 2) | (FORMAT_16_BIT << 6);
            let position = vector(&mut body, frames, |frame| frame.position, 0.0);
            rotations.clear();
            let rotation = rotation(&mut body, frames, &mut rotations);
            let scale = vector(&mut body, frames, |frame| frame.scale, 1.0);
            kinds.extend_from_slice(&[FORMATS, position, rotation, scale]);
        }
        encoded.block_offsets.push(offset(encoded.data.len())?);
        encoded
            .float_block_offsets
            .push(offset(kinds.len().saturating_add(body.len()))?);
        encoded.data.extend_from_slice(&kinds);
        encoded.data.extend_from_slice(&body);
        align(&mut encoded.data, 16);
    }
    Ok(encoded)
}

/// Returns the kinds of the axes.
fn vector(
    out: &mut Vec<u8>,
    frames: &[Transform],
    get: impl Fn(&Transform) -> [f32; 3],
    default: f32,
) -> u8 {
    let mut ranges = [(f32::INFINITY, f32::NEG_INFINITY); 3];
    for frame in frames {
        for ((low, high), value) in ranges.iter_mut().zip(get(frame)) {
            *low = low.min(value);
            *high = high.max(value);
        }
    }

    let mut kinds = 0;
    for ((low, high), bit) in ranges.iter().zip([1, 2, 4]) {
        if high - low > EPSILON {
            kinds |= bit << 4;
        } else if (low - default).abs() > EPSILON {
            kinds |= bit;
        }
    }

    let has_curve = kinds & 0xf0 != 0;
    if has_curve {
        knots(out, frames.len());
        align(out, 4);
    }
    for ((low, high), bit) in ranges.iter().zip([1, 2, 4]) {
        if kinds & (bit << 4) != 0 {
            out.extend_from_slice(&low.to_le_bytes());
            out.extend_from_slice(&high.to_le_bytes());
        } else if kinds & bit != 0 {
            out.extend_from_slice(&low.to_le_bytes());
        }
    }
    if has_curve {
        for frame in frames {
            for (((low, high), bit), value) in ranges.iter().zip([0x10, 0x20, 0x40]).zip(get(frame))
            {
                if kinds & bit != 0 {
                    let share = (value - low) / (high - low);
                    out.extend_from_slice(&num::round_to_u16(share * 65535.0).to_le_bytes());
                }
            }
        }
        align(out, 4);
    }
    kinds
}

/// Returns the kind.
fn rotation(out: &mut Vec<u8>, frames: &[Transform], rotations: &mut Vec<Quat>) -> u8 {
    let mut previous = Transform::IDENTITY.rotation;
    for frame in frames {
        let mut rotation = normalize(frame.rotation);
        // Both signs are the same rotation. The line between two control points must not go through zero.
        if dot(rotation, previous) < 0.0 {
            rotation = rotation.map(|v| -v);
        }
        rotations.push(rotation);
        previous = rotation;
    }

    let is_near = |a: Quat, b: Quat| a.iter().zip(b).all(|(a, b)| (a - b).abs() <= EPSILON);
    let first = rotations.first().copied().unwrap_or(previous);
    let kind = if !rotations.iter().all(|rotation| is_near(*rotation, first)) {
        knots(out, rotations.len());
        for rotation in rotations {
            out.extend_from_slice(&pack(*rotation));
        }
        0xf0
    } else if is_near(first, Transform::IDENTITY.rotation) {
        0
    } else {
        out.extend_from_slice(&pack(first));
        0x0f
    };
    align(out, 4);
    kind
}

/// Without the largest part, which follows from the others.
fn pack(rotation: Quat) -> [u8; 5] {
    let mut missing = 0u8;
    let mut largest = 0.0f32;
    for (index, part) in (0..).zip(rotation) {
        if part.abs() > largest.abs() {
            (missing, largest) = (index, part);
        }
    }

    let code = |part: f32| num::round_to_u16(part / STEP_40 + ZERO_40).min(0xfff);
    let [x, y, z, w] = rotation.map(code);
    let [a, b, c] = match missing {
        0 => [y, z, w],
        1 => [x, z, w],
        2 => [x, y, w],
        _ => [x, y, z],
    }
    .map(u64::from);
    let sign = u64::from(largest < 0.0);
    let bits = a | (b << 12) | (c << 24) | (u64::from(missing) << 36) | (sign << 38);
    let [a, b, c, d, e, ..] = bits.to_le_bytes();
    [a, b, c, d, e]
}

/// One control point on each frame.
fn knots(out: &mut Vec<u8>, frames: usize) {
    let last = u8::try_from(frames.saturating_sub(1)).unwrap_or(u8::MAX);
    out.extend_from_slice(&u16::from(last).to_le_bytes());
    out.push(1); // degree
    out.push(0);
    out.extend(0..=last);
    out.push(last);
}

fn align(out: &mut Vec<u8>, to: usize) {
    out.resize(out.len().next_multiple_of(to), 0);
}
