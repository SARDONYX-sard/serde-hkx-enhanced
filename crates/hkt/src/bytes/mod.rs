//! Bytes of tag files (`.hkt`). See `docs/specification/tag_file_format.md`
pub mod read;
pub mod write;

/// The start of the bytes
pub const MAGIC: [u8; 8] = [0x1E, 0x0D, 0xB0, 0xCA, 0xCE, 0xFA, 0x11, 0xD0];

/// What comes next in a file
pub(crate) mod tag {
    pub const FILE_INFO: i64 = 1;
    pub const CLASS: i64 = 2;
    pub const NUMBERED_OBJECT: i64 = 4;
    pub const END: i64 = 7;
}

/// The version of the format
pub(crate) const FORMAT: i64 = 3;

/// The type of a member has the number of its `TagKind` and these.
pub(crate) const ARRAY: usize = 0x10;
pub(crate) const TUPLE: usize = 0x20;
