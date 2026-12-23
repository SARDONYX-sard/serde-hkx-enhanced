use crate::{
    BA2_MAGIC, BSA_MAGIC, COMPRESSED, HAS_FILE_NAMES, HAS_FOLDER_NAMES, HAS_NAME_IN_CONTENT,
    OTHER_COMPRESSION,
    error::{Error, ErrorKind},
    normalize,
};
use memmap2::Mmap;
use std::{
    borrow::Cow,
    fs::File,
    io::Read as _,
    path::{Path, PathBuf},
};
use stdx::{Reader, num::to_usize};

/// An archive, and the list of its files.
#[derive(Debug)]
pub struct Archive {
    path: PathBuf,
    /// The system only reads the parts that are used.
    bytes: Mmap,
    /// Sorted by name.
    entries: Entries,
    has_name_in_content: bool,
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    offset: u64,
    /// Bytes in the archive
    size: u32,
    packing: Packing,
}

#[derive(Debug, Clone, Copy)]
enum Packing {
    None,
    /// `.bsa`: the content starts with the original size.
    BsaZlib,
    BsaLz4,
    /// `.ba2`, with the original size
    Zlib(u32),
    Lz4(u32),
}

type Entries = Vec<(Box<str>, Entry)>;

impl Archive {
    /// Reads the list of files.
    ///
    /// # Errors
    /// The file cannot be read, or is not a supported archive.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, Error> {
        let path = path.into();
        let file = File::open(&path).map_err(Error::io(&path))?;
        // SAFETY: The game and its tools do not change archives in place. If another program does, this
        // reads wrong bytes, and everything that is read here is checked.
        let bytes = unsafe { Mmap::map(&file) }.map_err(Error::io(&path))?;

        let mut has_name_in_content = false;
        let mut input = Reader::new(&bytes);
        let entries = match input.array() {
            Ok(BSA_MAGIC) => read_bsa(&mut input, &mut has_name_in_content),
            Ok(BA2_MAGIC) => read_ba2(&mut input, &bytes),
            _ => Err(ErrorKind::NotArchive),
        };
        let mut entries = match entries {
            Ok(entries) => entries,
            Err(kind) => return Err(kind.at(&path)),
        };
        entries.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
        Ok(Self {
            path,
            bytes,
            entries,
            has_name_in_content,
        })
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Name of each file, and its size in the archive. Sorted by name.
    pub fn files(&self) -> impl ExactSizeIterator<Item = (&str, u32)> {
        self.entries
            .iter()
            .map(|(name, entry)| (&**name, entry.size))
    }

    /// The content of a file. `None` if it is not in the archive.
    ///
    /// It is borrowed if it is not compressed. Upper and lower case are the same.
    ///
    /// # Errors
    /// The file is outside of the archive, or cannot be decompressed.
    pub fn read(&self, name: &str) -> Result<Option<Cow<'_, [u8]>>, Error> {
        let name = normalize(name);
        let found = self
            .entries
            .binary_search_by(|(other, _)| (**other).cmp(&name));
        let Some((_, entry)) = found.ok().and_then(|index| self.entries.get(index)) else {
            return Ok(None);
        };
        match self.content(*entry) {
            Some(content) => Ok(Some(content)),
            None => Err(ErrorKind::Content { name }.at(&self.path)),
        }
    }

    fn content(&self, entry: Entry) -> Option<Cow<'_, [u8]>> {
        let start = usize::try_from(entry.offset).ok()?;
        let (mut content, _) = self
            .bytes
            .get(start..)?
            .split_at_checked(to_usize(entry.size))?;
        if self.has_name_in_content {
            let (length, rest) = content.split_first()?;
            content = rest.get(usize::from(*length)..)?;
        }
        unpack(content, entry.packing)
    }
}

fn unpack(content: &[u8], packing: Packing) -> Option<Cow<'_, [u8]>> {
    let zlib = |content: &[u8], size| {
        miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(content, to_usize(size)).ok()
    };
    Some(Cow::Owned(match packing {
        Packing::None => return Some(Cow::Borrowed(content)),
        Packing::Zlib(size) => zlib(content, size)?,
        Packing::Lz4(size) => lz4_flex::block::decompress(content, to_usize(size)).ok()?,
        Packing::BsaZlib | Packing::BsaLz4 => {
            let (size, content) = content.split_first_chunk()?;
            let size = u32::from_le_bytes(*size);
            if matches!(packing, Packing::BsaZlib) {
                zlib(content, size)?
            } else {
                // A wrong size must not take all memory. LZ4 makes nothing smaller than 1/255.
                let limit = content.len().saturating_mul(255);
                let mut out = Vec::with_capacity(to_usize(size).min(limit));
                lz4_flex::frame::FrameDecoder::new(content)
                    .take(size.into())
                    .read_to_end(&mut out)
                    .ok()?;
                out
            }
        }
    }))
}

/// ```text
/// "BSA\0", u32 version (104: LE, 105: SE), u32 size of the header (36), u32 flags,
/// u32 number of folders, files, u32 length of all folder names, file names, u32 kinds of files
/// for each folder:   LE: u64 hash, u32 number of files, u32 offset
///                    SE: u64 hash, u32 number of files, u32 0, u64 offset
/// for each folder:   u8 length of the name, name, NUL
///                    for each file: u64 hash, u32 size, u32 offset
/// for each file:     name, NUL
/// for each file:     (u8 length, name), (u32 original size), content
/// ```
fn read_bsa(input: &mut Reader<'_>, has_name_in_content: &mut bool) -> Result<Entries, ErrorKind> {
    let version = input.u32()?;
    let packing = match version {
        104 => Packing::BsaZlib,
        105 => Packing::BsaLz4,
        _ => return Err(ErrorKind::Version(version)),
    };
    input.u32()?;
    let flags = input.u32()?;
    if flags & HAS_FOLDER_NAMES == 0 || flags & HAS_FILE_NAMES == 0 {
        return Err(ErrorKind::Invalid("the names of the files are not stored"));
    }
    *has_name_in_content = flags & HAS_NAME_IN_CONTENT != 0;
    let folder_count = input.count()?;
    let file_count = input.count()?;
    input.u32()?;
    let names_length = input.count()?;
    input.u32()?;

    let folder_size = if version == 105 { 24 } else { 16 };
    let folders = input.take(folder_count.saturating_mul(folder_size))?;
    let mut files = Vec::with_capacity(file_count.min(1 << 20));
    for folder in folders.chunks_exact(folder_size) {
        let count = match folder {
            [_, _, _, _, _, _, _, _, a, b, c, d, ..] => u32::from_le_bytes([*a, *b, *c, *d]),
            _ => 0,
        };
        let [length] = input.array()?;
        let name = input.take(length.into())?;
        let name = name.strip_suffix(&[0]).unwrap_or(name);
        let folder = normalize(&String::from_utf8_lossy(name));
        for _ in 0..count {
            input.u64()?; // hash
            let size = input.u32()?;
            let offset = input.u32()?;
            let is_compressed = (flags & COMPRESSED != 0) != (size & OTHER_COMPRESSION != 0);
            let entry = Entry {
                offset: offset.into(),
                size: size & OTHER_COMPRESSION.wrapping_sub(1),
                packing: match is_compressed {
                    true => packing,
                    false => Packing::None,
                },
            };
            files.push((folder.clone(), entry));
        }
    }

    let names = input.take(names_length)?;
    let mut names = names.split(|byte| *byte == 0);
    files
        .into_iter()
        .map(|(mut name, entry)| {
            let file = names
                .next()
                .ok_or(ErrorKind::Invalid("the names of some files are missing"))?;
            if !name.is_empty() {
                name.push('/');
            }
            name.push_str(&String::from_utf8_lossy(file).to_lowercase());
            Ok((name.into_boxed_str(), entry))
        })
        .collect()
}

/// ```text
/// "BTDX", u32 version, "GNRL" (or "DX10": textures), u32 number of files, u64 offset of the names
/// version 2, 3: u64 unknown. 3: u32 compression (3: LZ4)
/// for each file:  u32 hash of the name, [u8; 4] extension, u32 hash of the folder, u32 flags,
///                 u64 offset, u32 compressed size (0: not compressed), u32 size, u32 0xbaadf00d
/// content of the files
/// for each file:  u16 length, name
/// ```
///
/// `file`: all bytes
fn read_ba2(input: &mut Reader<'_>, file: &[u8]) -> Result<Entries, ErrorKind> {
    let version = input.u32()?;
    if !matches!(version, 1..=3 | 7 | 8) {
        return Err(ErrorKind::Version(version));
    }
    if input.array()? != *b"GNRL" {
        return Err(ErrorKind::TextureArchive);
    }
    let count = input.u32()?;
    let names_offset = input.u64()?;
    if matches!(version, 2 | 3) {
        input.u64()?;
    }
    let is_lz4 = version == 3 && input.u32()? == 3;

    let mut entries = Vec::with_capacity(to_usize(count.min(1 << 20)));
    for _ in 0..count {
        input.array::<16>()?;
        let offset = input.u64()?;
        let packed_size = input.u32()?;
        let size = input.u32()?;
        input.u32()?;
        entries.push(Entry {
            offset,
            size: if packed_size == 0 { size } else { packed_size },
            packing: match packed_size {
                0 => Packing::None,
                _ if is_lz4 => Packing::Lz4(size),
                _ => Packing::Zlib(size),
            },
        });
    }
    let names_offset = usize::try_from(names_offset).unwrap_or(usize::MAX);
    let mut names = Reader::new(file.get(names_offset..).unwrap_or_default());
    entries
        .into_iter()
        .map(|entry| {
            let length = u16::from_le_bytes(names.array()?);
            let name = names.take(length.into())?;
            let name = normalize(&String::from_utf8_lossy(name));
            Ok((name.into_boxed_str(), entry))
        })
        .collect()
}
