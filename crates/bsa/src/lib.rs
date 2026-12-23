// SPDX-FileCopyrightText: SARDONYX
// SPDX-License-Identifier: GPL-3.0-or-later

//! Archives of Skyrim LE and SE (`.bsa`), and of Fallout 4, 76 and Starfield (`.ba2`).
//!
//! - [`Archive`]: only the parts of the file that are used are read, so large archives open fast.
//! - [`DataDir`]: the `Data` folder of a game, with all of its archives.
//! - [`pack`]: writes an archive.
//!
//! Names of files are in lower case, with `/` between folders.
//!
//! Reference:
//! - <https://en.uesp.net/wiki/Skyrim_Mod:Archive_File_Format>
//! - <https://en.uesp.net/wiki/Fallout4_Mod:Archive_File_Format>

mod archive;
mod data_dir;
mod error;
mod hash;
mod pack;

pub use archive::Archive;
pub use data_dir::DataDir;
pub use error::{Error, ErrorKind};
pub use pack::{Format, PackFile, files_in, pack};

const BSA_MAGIC: [u8; 4] = *b"BSA\0";
const BA2_MAGIC: [u8; 4] = *b"BTDX";

/// Flags of `.bsa`
const HAS_FOLDER_NAMES: u32 = 0x1;
const HAS_FILE_NAMES: u32 = 0x2;
/// Files are compressed, except for those with [`OTHER_COMPRESSION`].
const COMPRESSED: u32 = 0x4;
/// The content of each file starts with its name.
const HAS_NAME_IN_CONTENT: u32 = 0x100;

/// Bit of the size of a file: it is compressed if the archive is not, and the other way around.
const OTHER_COMPRESSION: u32 = 0x4000_0000;

/// Lower case, with `/` between folders.
#[must_use]
pub fn normalize(path: &str) -> String {
    let mut path = path.replace('\\', "/").to_lowercase();
    let start = path
        .len()
        .saturating_sub(path.trim_start_matches('/').len());
    path.drain(..start);
    path
}
