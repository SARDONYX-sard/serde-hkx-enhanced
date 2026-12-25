// SPDX-FileCopyrightText: 2016-2023 Lukas Cone
// SPDX-FileCopyrightText: 2021 Bad Dog
// SPDX-FileCopyrightText: SARDONYX
// SPDX-License-Identifier: GPL-3.0-or-later
//
// The layout is described by HavokLib and PyNifly:
// - https://github.com/PredatorCZ/HavokLib/blob/ef5d5c6f5ab8d7f32cb4e8983300b8db61e4dc6b/source/hka_spline_decompressor.cpp
// - https://github.com/BadDogSkyrim/PyNifly/blob/7fd4644f5a6416c1502983b7d49a853eb0d24509/docs/hkx_animation_format.md#hkasplinecompressedanimation

//! `hkaSplineCompressedAnimation.data`
//!
//! ```text
//! block   for each track: formats, kinds of position, rotation and scale (1 byte each)
//!         for each float track: 1 byte
//!         align 4
//!         for each track: position, rotation, scale. All of them end at a multiple of 4.
//! ```
//!
//! | kinds                      | position, scale: for each axis | rotation   |
//! |----------------------------|--------------------------------|------------|
//! | one of the lower 4 bits    | one value for all frames       | `0b1111`   |
//! | one of the higher 4 bits   | curve                          | `0b1111 0000` |
//! | none                       | 0 (position), 1 (scale)        | no rotation|
//!
//! ```text
//! curve   number of control points - 1 (u16), degree (u8), knots (u8 each), align
//!         position, scale: lowest and highest value of each axis with a curve,
//!                          value of each other axis that has one
//!         control points: position and scale as share of the range, rotation packed
//! ```
mod decode;
mod encode;

pub use decode::Block;
pub use encode::{Encoded, MAX_FRAMES, encode};

/// Of the packed rotations with 40 bits: 3 parts from -√½ to √½ with 12 bits each.
const STEP_40: f32 = 0.000_345_436;
/// The value of a part that is 0.
const ZERO_40: f32 = 2047.0;

const FORMAT_16_BIT: u8 = 1;
const FORMAT_40_BIT: u8 = 1;
