//! Tag files: the format of the Havok SDK that does not depend on the memory layout of the classes.
//! See `docs/specification/tag_file_format.md`
//!
//! ```text
//! bytes (`.hkt`)     ─┐              ┌─ bytes
//!                     ├─ Document ───┤
//! XML (`<hktagfile>`) ┘              └─ XML
//! ```
//!
//! Both have the same content: the definitions of the classes, and then the objects. Values that are zero are left
//! out. This is not the XML of hkx files (`<hkpackfile>`), which `hkx::from_xml` reads.
//!
//! # Example
//! Read a tag file, and write it as hkx and tag XML:
//! ```no_run
//! use hkx::{Header, IdMaps};
//!
//! let bytes = std::fs::read("defaultmale.hkt")?;
//! let mut document = hkt::from_bytes(&bytes)?;
//! let ids = IdMaps::of(&document);
//!
//! let with_ignored = false;
//! let xml = hkt::to_xml(&document, &ids, with_ignored)?;
//! std::fs::write("defaultmale.xml", xml)?;
//!
//! document.sort_for_bytes();
//! let hkx = hkx::to_bytes(&document, &Header::skyrim_se(), &ids)?;
//! std::fs::write("defaultmale.hkx", hkx)?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
pub mod bytes;
mod convert;
mod objects;
mod types;
pub mod xml;

pub use bytes::{read::from_bytes, write::to_bytes};
pub use convert::{ErrorKind, WriteError};
pub use xml::{
    read::{from_xml, is_tag_xml},
    write::to_xml,
};
