//! hkx binary format. See `docs/specification/hkx_binary_format.md`
//!
//! ```text
//! header (64 bytes, + predicate array in hk2014)
//! section headers: __classnames__, __types__, __data__
//! __classnames__   signature and name of each used class
//! __data__         objects, then local, global and virtual fixups
//! ```
//!
//! A pointer is written as zeros. Its target is in the fixups:
//! - local: field -> data of an array or string
//! - global: field -> object
//! - virtual: object -> class name
mod dump;
pub mod header;
pub mod ids;
mod input;
pub mod read;
pub mod write;
