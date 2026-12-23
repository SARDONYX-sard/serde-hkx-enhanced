// SPDX-FileCopyrightText: SARDONYX
// SPDX-License-Identifier: GPL-3.0-only

//! Meshes of NIF files, and animations of KF files, for Skyrim LE and SE.
//!
//! Both are a header, and a list of blocks that refer to each other by their number.
//!
//! ```text
//! "Gamebryo File Format, Version 20.2.0.7\n"
//! u32 version              0x14020007
//! u8  endian               1: little
//! u32 user version         12: Skyrim. 11: KF files of niflib and hkxcmd
//! u32 number of blocks
//! u32 Bethesda version     83: Skyrim LE, 100: Skyrim SE
//! 3 short strings          author, process script, export script (u8 length with the NUL)
//! u16 number of types,     then the name of each type, e.g. `BSTriShape`
//! for each block: u16 type
//! for each block: u32 size
//! u32 number of strings, u32 longest length, then the strings
//! u32 number of groups,    then u32 for each group
//! blocks
//! u32 number of roots,     then the number of each root block
//! ```
//!
//! - A reference is the `i32` number of a block. `-1` is none.
//! - A string is the `i32` number of a string in the header. `-1` is none.
//! - A transform is a translation (3 `f32`), a row-major rotation (9 `f32`), and a scale (`f32`).

mod error;
mod input;
mod kf;
mod mesh;

pub use error::{Error, ErrorKind};
pub use kf::{read::read_kf, write::write_kf};
pub use mesh::read_meshes;
