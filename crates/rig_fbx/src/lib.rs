// SPDX-FileCopyrightText: SARDONYX
// SPDX-License-Identifier: GPL-3.0-or-later

//! Skeletons, animations and meshes in FBX files, for Blender and other 3D programs.
//!
//! A file is a tree of nodes `Name: value, value, ... { children }`, as text or in a binary form.
//! The parts that matter are:
//!
//! - `GlobalSettings`: axes, unit and frame rate
//! - `Objects`: all bones, meshes, curves, ... next to each other as
//!   `Type: <id>, "<class>::<name>", "<subclass>" { ... }`
//! - `Connections`: how they belong together
//!   - `C: "OO", child, parent`: e.g. a bone and its parent bone. The parent `0` is the scene.
//!   - `C: "OP", child, parent, "property"`: e.g. a curve and the value that it moves
//! - `Definitions`: how many objects there are, and default values of their properties
//!
//! Most settings of an object are in `Properties70`:
//!
//! ```text
//! P: "<name>", "<type>", "<label>", "<flags>", <value>...
//! P: "Lcl Translation", "Lcl Translation", "", "A", 1.0, 2.0, 3.0     ; "A": can be animated
//! ```
//!
//! # Binary form
//!
//! ```text
//! "Kaydara FBX Binary  \0" 0x1a 0x00
//! u32 version
//! nodes, null record
//! footer
//!
//! node:
//!   u32 end              offset of the next node in the file. These 3 are u64 since version 7500.
//!   u32 number of values
//!   u32 size of the values
//!   u8  length of the name, name
//!   values
//!   children, null record (all zero). Only if there are children, or no values
//!
//! value: one letter, then
//!   C bool, Y i16, I i32, L i64, F f32, D f64
//!   S text, R bytes:     u32 length, bytes
//!   b i l f d arrays:    u32 count, u32 is compressed with zlib, u32 size, bytes
//! ```
//!
//! See <https://code.blender.org/2013/08/fbx-binary-file-format-specification/>.

mod error;
mod read;

mod write;

pub use error::Error;

pub use read::read_fbx;
pub use write::{Format, write_fbx};

const MAGIC: &[u8] = b"Kaydara FBX Binary  \0";

/// Times are integers of this unit. It can be divided by all usual frame rates.
const TICKS_PER_SECOND: f64 = 46_186_158_000.0;
