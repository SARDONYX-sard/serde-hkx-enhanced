//! Reads and writes Havok behavior files (hkx) and their XML.
//!
//! ```text
//! hkx bytes ─┐                      ┌─ hkx bytes (x86 / x64, little / big endian)
//!            ├─ Document ─ patch ─ ─┤
//! XML ───────┘    sort, check       └─ XML
//! ```
//!
//! # Example
//! Read a file, print its objects, and write it as XML:
//! ```no_run
//! let bytes = std::fs::read("defaultmale.hkx")?;
//! let mut document = hkx::from_bytes(&bytes)?;
//! for (id, object) in document.objects() {
//!     println!("{} {}", document.name(id), object.class.name);
//! }
//!
//! document.sort_for_xml();
//! let xml = hkx::to_xml(&document)?;
//! std::fs::write("defaultmale.xml", xml)?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! Read XML, edit a field, and write it for Skyrim SE:
//! ```no_run
//! use hkx::{Header, IdMaps, Value};
//!
//! let xml = std::fs::read_to_string("0_master.xml")?;
//! let mut document = hkx::from_xml(&xml)?;
//! let id = document.ids_by_name()["#0106"];
//! if let Some(speed) = document.get_mut(id).and_then(|clip| clip.get_mut("playbackSpeed")) {
//!     *speed = Value::F32(1.5);
//! }
//!
//! document.sort_for_bytes();
//! let bytes = hkx::to_bytes(&document, &Header::skyrim_se(), &IdMaps::of(&document))?;
//! std::fs::write("0_master.hkx", bytes)?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! One engine walks the tables of [`hkx_schema`]; there is no code per Havok class.

pub mod bytes;
pub mod compare;
mod names;
pub mod xml;

pub use bytes::{
    header::{Endian, Header},
    read::{from_bytes, from_bytes_with_header},
    write::{WriteError, to_bytes},
};
pub use havok_document::{
    Document, IdMaps, Name, ObjId, Object, Value, XmlError as ReadError, schema,
};
pub use names::parse_names;
pub use xml::{
    read::from_xml,
    write::{to_xml, to_xml_with_ignored},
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
