//! The objects of Havok files, without a file format. The crates `hkx` and `hkt` read and write them.
//!
//! ```text
//! hkx (bytes, XML) ─┐                         ┌─ hkx (bytes, XML)
//!                   ├─ Document ─ edit ───────┤
//! hkt (bytes, XML) ─┘    sort, check, convert └─ hkt (bytes, XML)
//! ```
//!
//! # Example
//! ```no_run
//! use havok_document::Value;
//!
//! let bytes = std::fs::read("0_master.hkx")?;
//! let mut document = hkx::from_bytes(&bytes)?;
//! let clips: Vec<_> = document
//!     .objects()
//!     .filter(|(_, object)| object.class.name == "hkbClipGenerator")
//!     .map(|(id, _)| id)
//!     .collect();
//! for id in clips {
//!     if let Some(speed) = document.get_mut(id).and_then(|clip| clip.get_mut("playbackSpeed")) {
//!         *speed = Value::F32(1.5);
//!     }
//! }
//! // Pointers to objects of the wrong class would crash the game.
//! for problem in document.check() {
//!     println!("{problem}");
//! }
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
mod check;
mod convert;
mod document;
mod error;
mod half;
mod ids;
mod sort;
mod value;

pub use check::{Problem, ProblemKind};
pub use convert::{ConvertError, Lost};
pub use document::{Document, Name, ObjId, Object};
pub use error::{ValueError, XmlError};
pub use half::{f32_to_half, half_to_f32};
pub use hkx_schema as schema;
pub use ids::{IdMaps, NameIndex};
pub use stdx::place::Place;
pub use value::{Pod, Value, pod};
