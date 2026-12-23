//! KF files have one animation. Tools for 3D programs use them, but not Skyrim itself.
//!
//! ```text
//! NiControllerSequence
//! ├─ for each bone: NiTransformInterpolator    pose for everything that has no keys
//! │                 └─ NiTransformData         keys
//! └─ NiTextKeyExtraData                        annotations
//! ```
pub mod read;
pub mod write;

/// Type of keys
const LINEAR: u32 = 1;
/// With two tangents for each key, except for quaternions.
const QUADRATIC: u32 = 2;
/// With 3 more numbers for each key.
const TENSION: u32 = 3;
/// Three groups of angles instead of quaternions.
const EULER: u32 = 4;
/// The value stays until the next key.
const CONSTANT: u32 = 5;
