//! Reads, edits, checks and writes Havok behavior files.
//!
//! ```text
//! hkx bytes ─┐                      ┌─ hkx bytes (x86 / x64, little / big endian)
//!            ├─ Document ─ patch ─ ─┤
//! XML ───────┘    sort, check       └─ XML
//! ```
//!
//! One engine walks the tables of [`hkx_schema`]; there is no code per Havok class.

pub mod bytes;
pub mod check;
pub mod compare;
mod convert;
mod document;
mod names;
mod place;
mod sort;
mod value;
pub mod xml;

pub use bytes::{
    header::{Endian, Header},
    ids::{IdMaps, NameIndex},
    read::read_bytes,
    write::{WriteError, write_bytes},
};
pub use convert::{ConvertError, Lost};
pub use document::{Document, Name, ObjId, Object};
pub use hkx_schema as schema;
pub use names::parse_names;
pub use place::Place;
pub use value::Value;
pub use xml::{
    f32_to_half, half_to_f32,
    read::{ReadError, read_xml},
    write::{write_xml, write_xml_with_ignored},
};

/// For errors.
struct SupportedVersions;

impl core::fmt::Display for SupportedVersions {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("only ")?;
        for (index, schema) in schema::SCHEMAS.iter().enumerate() {
            if index > 0 {
                f.write_str(" and ")?;
            }
            write!(f, "{} ({})", schema.file_version, schema.name)?;
        }
        if cfg!(not(feature = "hk2014")) {
            f.write_str(". Fallout 4 (11) needs a build with the feature `hk2014`")?;
        }
        Ok(())
    }
}

#[doc = include_str!("../../../README.md")]
#[cfg(doctest)]
pub struct ReadmeDoctests;
