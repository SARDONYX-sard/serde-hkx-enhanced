// SPDX-FileCopyrightText: SARDONYX
// SPDX-License-Identifier: GPL-3.0-or-later

//! Skeletons and animations of Havok files.
//!
//! ```text
//! hkx, XML -- havok_document::Document -- read_skeleton, read_animations -> rig
//!                           <- write_animation ------------------
//! ```

mod error;
mod fields;
mod read;
mod skeleton;
mod spline;
mod write;

pub use error::{ReadError, WriteError};
pub use read::read_animations;
pub use skeleton::read_skeleton;
pub use write::write_animation;
