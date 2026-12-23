use crate::{
    BA2_MAGIC, BSA_MAGIC, COMPRESSED, HAS_FILE_NAMES, HAS_FOLDER_NAMES, OTHER_COMPRESSION,
    error::{Error, ErrorKind},
    hash,
};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, BufWriter, Seek as _, Write as _},
    num::NonZero,
    path::{Path, PathBuf},
    thread,
};
use stdx::num::{saturate_u32, to_u64};

/// The game to write an archive for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    SkyrimLe,
    /// Also the Anniversary Edition
    SkyrimSe,
    /// Fallout 4 and 76. Not for textures: the game only finds them in another kind of archive.
    Fallout4,
}

/// A file to put into an archive.
#[derive(Debug, Clone)]
pub struct PackFile {
    /// e.g. `meshes/actors/cow/animations/idle.hkx`
    pub name: String,
    pub path: PathBuf,
}

/// All files in a folder and its sub folders.
///
/// # Errors
/// A folder cannot be read.
pub fn files_in(folder: &Path) -> Result<Vec<PackFile>, Error> {
    let mut files = Vec::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(current) = folders.pop() {
        for entry in fs::read_dir(&current).map_err(Error::io(&current))? {
            let path = entry.map_err(Error::io(&current))?.path();
            // Follows links
            if path.is_dir() {
                folders.push(path);
            } else if let Ok(name) = path.strip_prefix(folder) {
                files.push(PackFile {
                    name: crate::normalize(&name.to_string_lossy()),
                    path,
                });
            }
        }
    }
    files.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    Ok(files)
}

/// Writes an archive with `files`.
///
/// Files are not compressed if they do not get smaller. Neither are sounds, because the game cannot read them.
///
/// `on_file` is called after each file with its index.
///
/// # Errors
/// - A file cannot be read or written
/// - The archive is too large for the game
pub fn pack(
    files: &[PackFile],
    path: &Path,
    format: Format,
    is_compressed: bool,
    on_file: impl FnMut(usize),
) -> Result<(), Error> {
    // An archive that is not complete must not replace the old one.
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);

    let file = File::create(&temporary).map_err(Error::io(&temporary))?;
    let mut output = Output {
        path,
        file: BufWriter::with_capacity(1 << 20, file),
        packing: match (is_compressed, format) {
            (false, _) => Packing::None,
            (true, Format::SkyrimSe) => Packing::Lz4,
            (true, _) => Packing::Zlib,
        },
        on_file,
    };
    let result = match format {
        Format::SkyrimLe => output.bsa(files, 104),
        Format::SkyrimSe => output.bsa(files, 105),
        Format::Fallout4 => output.ba2(files),
    };
    drop(output); // Closes the file
    let result = result.and_then(|()| fs::rename(&temporary, path).map_err(Error::io(path)));
    if result.is_err() {
        let _ = fs::remove_file(&temporary); // The first error is the one that matters.
    }
    result
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Packing {
    None,
    Zlib,
    Lz4,
}

/// Where a file is in the archive
#[derive(Default, Clone, Copy)]
struct Place {
    offset: u64,
    size: u32,
    /// `None`: not compressed
    packed_size: Option<u32>,
}

struct Output<'a, F> {
    path: &'a Path,
    file: BufWriter<File>,
    packing: Packing,
    on_file: F,
}

/// The game cannot read more.
const BSA_LIMIT: u64 = 1 << 31;

impl<F: FnMut(usize)> Output<'_, F> {
    /// See the reader for the layout.
    fn bsa(&mut self, files: &[PackFile], version: u32) -> Result<(), Error> {
        /// Files of a folder by their hash: index in `files`, and the name
        type Folder<'a> = (&'a str, BTreeMap<u64, (usize, &'a str)>);

        let names: Vec<String> = files.iter().map(|file| archive_name(&file.name)).collect();
        // The game expects everything sorted by hash.
        let mut folders: BTreeMap<u64, Folder<'_>> = BTreeMap::new();
        for (index, name) in names.iter().enumerate() {
            let (folder, file) = name.rsplit_once('\\').unwrap_or(("", name));
            if folder.len() > 254 {
                let name = folder.to_owned();
                return Err(ErrorKind::LongName { name }.at(self.path));
            }
            let (other, in_folder) = folders
                .entry(hash::folder(folder))
                .or_insert_with(|| (folder, BTreeMap::new()));
            if *other != folder {
                return Err(self.same_hash(folder, other));
            }
            if let Some((_, other)) = in_folder.insert(hash::file(file), (index, file)) {
                return Err(self.same_hash(name, other));
            }
        }

        let sum = |numbers: &mut dyn Iterator<Item = usize>| {
            to_u64(numbers.fold(0, usize::saturating_add))
        };
        let folder_names = sum(&mut folders
            .values()
            .map(|(name, _)| name.len().saturating_add(1)));
        let file_names = sum(&mut folders
            .values()
            .flat_map(|(_, files)| files.values())
            .map(|(_, name)| name.len().saturating_add(1)));
        let folder_size = if version == 105 { 24 } else { 16 };
        let folders_end = to_u64(folders.len())
            .saturating_mul(folder_size)
            .saturating_add(36);
        let list_size = to_u64(folders.len())
            .saturating_add(folder_names)
            .saturating_add(to_u64(files.len()).saturating_mul(16));
        let start = folders_end
            .saturating_add(list_size)
            .saturating_add(file_names);

        let order: Vec<usize> = folders
            .values()
            .flat_map(|(_, files)| files.values().map(|(index, _)| *index))
            .collect();
        let places = self.contents(files, &order, start, true)?;
        if self.end()? > BSA_LIMIT {
            return Err(ErrorKind::TooLarge { limit: "2 GiB" }.at(self.path));
        }

        let mut head = Vec::new();
        head.extend_from_slice(&BSA_MAGIC);
        let flags = match self.packing {
            Packing::None => HAS_FOLDER_NAMES | HAS_FILE_NAMES,
            _ => HAS_FOLDER_NAMES | HAS_FILE_NAMES | COMPRESSED,
        };
        let kinds = folders.values().fold(0, |all, (name, _)| all | kind(name));
        // All of these are less than `BSA_LIMIT`.
        for number in [
            version,
            36,
            flags,
            saturate_u32(to_u64(folders.len())),
            saturate_u32(to_u64(files.len())),
            saturate_u32(folder_names),
            saturate_u32(file_names),
            kinds,
        ] {
            head.extend_from_slice(&number.to_le_bytes());
        }

        // The offset has the length of the file names on top.
        let mut offset = folders_end.saturating_add(file_names);
        for (hash, (name, files)) in &folders {
            head.extend_from_slice(&hash.to_le_bytes());
            head.extend_from_slice(&saturate_u32(to_u64(files.len())).to_le_bytes());
            if version == 105 {
                head.extend_from_slice(&[0; 4]);
                head.extend_from_slice(&offset.to_le_bytes());
            } else {
                head.extend_from_slice(&saturate_u32(offset).to_le_bytes());
            }
            let size = to_u64(files.len())
                .saturating_mul(16)
                .saturating_add(to_u64(name.len()))
                .saturating_add(2);
            offset = offset.saturating_add(size);
        }
        for (name, files) in folders.values() {
            // At most 254, see above
            head.push(u8::try_from(name.len().saturating_add(1)).unwrap_or(u8::MAX));
            head.extend_from_slice(name.as_bytes());
            head.push(0);
            for (hash, (index, _)) in files {
                let place = places.get(*index).copied().unwrap_or_default();
                let size = place.packed_size.unwrap_or(place.size);
                if size >= OTHER_COMPRESSION {
                    return Err(ErrorKind::TooLarge {
                        limit: "1 GiB for a file",
                    }
                    .at(self.path));
                }
                let is_other = place.packed_size.is_some() != (self.packing != Packing::None);
                let flag = if is_other { OTHER_COMPRESSION } else { 0 };
                head.extend_from_slice(&hash.to_le_bytes());
                head.extend_from_slice(&(size | flag).to_le_bytes());
                head.extend_from_slice(&saturate_u32(place.offset).to_le_bytes());
            }
        }
        for (_, files) in folders.values() {
            for (_, name) in files.values() {
                head.extend_from_slice(name.as_bytes());
                head.push(0);
            }
        }
        self.head(&head)
    }

    fn same_hash(&self, name: &str, other: &str) -> Error {
        ErrorKind::SameHash {
            name: name.to_owned(),
            other: other.to_owned(),
        }
        .at(self.path)
    }

    /// See the reader for the layout.
    fn ba2(&mut self, files: &[PackFile]) -> Result<(), Error> {
        let start = to_u64(files.len()).saturating_mul(36).saturating_add(24);
        let order: Vec<usize> = (0..files.len()).collect();
        let places = self.contents(files, &order, start, false)?;
        let names_offset = self.end()?;

        let mut head = Vec::new();
        head.extend_from_slice(&BA2_MAGIC);
        head.extend_from_slice(&1u32.to_le_bytes());
        head.extend_from_slice(b"GNRL");
        let Ok(count) = u32::try_from(files.len()) else {
            return Err(ErrorKind::TooLarge {
                limit: "2^32 files",
            }
            .at(self.path));
        };
        head.extend_from_slice(&count.to_le_bytes());
        head.extend_from_slice(&names_offset.to_le_bytes());
        let mut names = Vec::new();
        for (file, place) in files.iter().zip(places) {
            let name = archive_name(&file.name);
            let (folder, file) = name.rsplit_once('\\').unwrap_or(("", &name));
            let (stem, extension) = file.rsplit_once('.').unwrap_or((file, ""));
            let mut extension = extension.bytes();
            let extension = [(); 4].map(|()| extension.next().unwrap_or_default());
            head.extend_from_slice(&hash::crc32(stem).to_le_bytes());
            head.extend_from_slice(&extension);
            head.extend_from_slice(&hash::crc32(folder).to_le_bytes());
            head.extend_from_slice(&0x0010_0100u32.to_le_bytes());
            head.extend_from_slice(&place.offset.to_le_bytes());
            head.extend_from_slice(&place.packed_size.unwrap_or(0).to_le_bytes());
            head.extend_from_slice(&place.size.to_le_bytes());
            head.extend_from_slice(&0xbaad_f00d_u32.to_le_bytes());

            let Ok(length) = u16::try_from(name.len()) else {
                return Err(ErrorKind::LongName { name }.at(self.path));
            };
            names.extend_from_slice(&length.to_le_bytes());
            names.extend_from_slice(name.as_bytes());
        }
        self.file.write_all(&names).map_err(Error::io(self.path))?;
        self.head(&head)
    }

    fn end(&mut self) -> Result<u64, Error> {
        self.file.stream_position().map_err(Error::io(self.path))
    }

    /// Writes the start of the file, which needs the offsets of the contents.
    fn head(&mut self, head: &[u8]) -> Result<(), Error> {
        let mut write = || {
            self.file.rewind()?;
            self.file.write_all(head)?;
            self.file.flush()
        };
        write().map_err(Error::io(self.path))
    }

    /// Writes the contents of the files in `order` from `start` on. Returns the places in the order of `files`.
    fn contents(
        &mut self,
        files: &[PackFile],
        order: &[usize],
        start: u64,
        has_size: bool,
    ) -> Result<Vec<Place>, Error> {
        self.file
            .seek(io::SeekFrom::Start(start))
            .map_err(Error::io(self.path))?;
        let threads = thread::available_parallelism().map_or(1, NonZero::get);
        let packing = self.packing;
        let mut places = vec![Place::default(); files.len()];
        let mut offset = start;
        // Files are compressed at the same time, but written in order. Only a few are in memory at once.
        for part in order.chunks(threads.saturating_mul(4)) {
            let parts = part.chunks(part.len().div_ceil(threads).max(1));
            let contents: Vec<_> = thread::scope(|scope| {
                #[expect(clippy::needless_collect, reason = "Starts all threads")]
                let tasks: Vec<_> = parts
                    .map(|part| {
                        scope.spawn(move || {
                            let files = part.iter().filter_map(|index| files.get(*index));
                            files
                                .map(|file| Content::read(file, packing, has_size))
                                .collect::<Vec<_>>()
                        })
                    })
                    .collect();
                tasks
                    .into_iter()
                    .flat_map(|task| match task.join() {
                        Ok(contents) => contents,
                        Err(panic) => std::panic::resume_unwind(panic),
                    })
                    .collect()
            });
            for (index, content) in part.iter().zip(contents) {
                let content = content?;
                self.file
                    .write_all(&content.bytes)
                    .map_err(Error::io(self.path))?;
                if let Some(place) = places.get_mut(*index) {
                    *place = Place {
                        offset,
                        ..content.place
                    };
                }
                offset = offset.saturating_add(to_u64(content.bytes.len()));
                (self.on_file)(*index);
            }
        }
        Ok(places)
    }
}

struct Content {
    bytes: Vec<u8>,
    /// Without the offset
    place: Place,
}

impl Content {
    /// `has_size`: compressed bytes start with the original size.
    fn read(file: &PackFile, packing: Packing, has_size: bool) -> Result<Self, Error> {
        let bytes = fs::read(&file.path).map_err(Error::io(&file.path))?;
        let size_of = |bytes: &[u8]| {
            u32::try_from(bytes.len()).map_err(|_| {
                ErrorKind::TooLarge {
                    limit: "4 GiB for a file",
                }
                .at(&file.path)
            })
        };
        let size = size_of(&bytes)?;
        let mut packed = Vec::new();
        if has_size {
            packed.extend_from_slice(&size.to_le_bytes());
        }
        // The game reads sounds bit by bit from the archive.
        let is_sound = Path::new(&file.name).extension().is_some_and(|extension| {
            ["wav", "xwm", "fuz"]
                .iter()
                .any(|sound| extension.eq_ignore_ascii_case(sound))
        });
        match packing {
            _ if is_sound => packed.clear(),
            Packing::None => packed.clear(),
            Packing::Zlib => {
                packed.extend(miniz_oxide::deflate::compress_to_vec_zlib(&bytes, 6));
            }
            Packing::Lz4 => {
                let mut encoder = lz4_flex::frame::FrameEncoder::new(packed);
                let result = encoder.write_all(&bytes);
                result.map_err(Error::io(&file.path))?;
                packed = encoder
                    .finish()
                    .map_err(|error| ErrorKind::Io(error.into()).at(&file.path))?;
            }
        }
        if packed.is_empty() || packed.len() >= bytes.len() {
            let place = Place {
                size,
                ..Place::default()
            };
            return Ok(Self { bytes, place });
        }
        Ok(Self {
            place: Place {
                offset: 0,
                size,
                packed_size: Some(size_of(&packed)?),
            },
            bytes: packed,
        })
    }
}

/// Lower case, with `\` between folders.
fn archive_name(name: &str) -> String {
    crate::normalize(name).replace('/', "\\")
}

/// Bit of the kind of files that are in a folder.
fn kind(folder: &str) -> u32 {
    let (top, _) = folder.split_once('\\').unwrap_or((folder, ""));
    match top {
        "meshes" => 0x1,
        "textures" => 0x2,
        "interface" => 0x4,
        "sound" if folder.starts_with(r"sound\voice") => 0x10,
        "sound" => 0x8,
        "shadersfx" => 0x20,
        "trees" => 0x40,
        "fonts" => 0x80,
        _ => 0x100,
    }
}
