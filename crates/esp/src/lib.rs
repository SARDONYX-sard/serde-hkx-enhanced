// SPDX-FileCopyrightText: SARDONYX
// SPDX-License-Identifier: GPL-3.0-or-later

//! Converts plugins (`.esp`, `.esm`, `.esl`) of Oblivion, Skyrim and Fallout to XML and back.
//!
//! The XML has everything, so the plugin can be made again from it. Only the bytes of compressed records can
//! differ, because there are many ways to compress the same content.
//!
//! ```xml
//! <plugin>
//!   <record type="TES4" id="00000000" version="44">
//!     <data type="HEDR">9a99d93f 01000000 00080000</data>
//!     <text type="MAST">Skyrim.esm</text>
//!   </record>
//!   <group type="0" label="BOOK">
//!     <record type="BOOK" id="01000800" version="44">
//!       <text type="EDID">MyBook</text>
//!     </record>
//!   </group>
//! </plugin>
//! ```
//!
//! # Layout of a plugin
//!
//! ```text
//! record: [u8; 4] type, u32 size, u32 flags, u32 form id, u32 stamp, u16 version, u16 unknown, fields
//!         flag 0x40000: the fields are u32 size, zlib
//! group:  "GRUP", u32 size with this header, label, u32 type, u32 stamp, u32 unknown, records and groups
//!         type 0: the label is the type of the records. Others: a form id, or the number of a block
//! field:  [u8; 4] type, u16 size, bytes
//!         larger ones: "XXXX", u16 4, u32 size, then the field with the size 0
//! ```
//!
//! Oblivion does not have the last 4 bytes of the headers.
//!
//! See <https://en.uesp.net/wiki/Skyrim_Mod:Mod_File_Format>.

mod error;
mod read;
mod text;
mod write;
mod xml;

pub use error::Error;
pub use read::to_xml;
pub use write::from_xml;

/// The fields are compressed.
const COMPRESSED: u32 = 0x4_0000;

/// Type of a record or field
type Kind = [u8; 4];

const GROUP: Kind = *b"GRUP";
/// The next field has a `u32` size.
const LARGE: Kind = *b"XXXX";
