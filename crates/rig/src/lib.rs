// SPDX-FileCopyrightText: SARDONYX
// SPDX-License-Identifier: GPL-3.0-or-later

//! Skeletons, animations and meshes, without a file format.
//!
//! The crates for the file formats only know this one, and not each other:
//!
//! ```text
//! rig_hkx: hkx, XML ─┐
//! rig_nif: NIF, KF ──┼── rig
//! rig_fbx: FBX ──────┘
//! ```

mod animation;
#[cfg(feature = "json")]
pub mod json;
mod math;
mod matrix;
mod mesh;

pub use animation::{Animation, Annotation, Bone, InvalidAnimation, Skeleton, frame_count};
pub use math::{Quat, Transform, Vec3, dot, lerp, nlerp, normalize, quat_from_euler_xyz};
pub use matrix::{Mat4, euler_near, euler_xyz};
pub use mesh::{Cluster, Mesh, Texture, TextureSlot};
