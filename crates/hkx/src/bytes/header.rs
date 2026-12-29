//! Root header.
use super::{input::Input, read::ErrorKind};
use havok_document::Document;
use hkx_schema::{PointerSize, Schema};
use stdx::num::to_usize;

/// Byte order of the numbers in a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Endian {
    /// PC
    Little,
    /// PS3, Xbox 360
    Big,
}

/// The first 64 bytes of an hkx file, and the predicate array of hk2014.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Header {
    pub user_tag: u32,
    /// 8: hk2010, 11: hk2014
    pub file_version: u32,
    pub pointer_size: PointerSize,
    pub endian: Endian,
    pub reuse_padding: u8,
    pub empty_base_class: u8,
    pub section_count: u32,
    /// Section with the objects. Usually 2.
    pub data_section: u32,
    pub data_offset: u32,
    /// Section with the class names. Usually 0.
    pub class_name_section: u32,
    pub class_name_offset: u32,
    /// e.g. `hk_2010.2.0-r1`, a null byte and `0xff`
    pub contents_version: [u8; 16],
    pub flags: u32,
    pub max_predicate: u16,
    /// Bytes between this header and the section headers.
    ///
    /// Only animations and skeletons of hk2014 have them. `None` is stored as `0xffff`.
    pub predicates: Option<Vec<u8>>,
}

const MAGIC: [u8; 8] = [0x57, 0xE0, 0xE0, 0x57, 0x10, 0xC0, 0xC0, 0x10];
const TAG_FILE_MAGIC: [u8; 8] = [0x1E, 0x0D, 0xB0, 0xCA, 0xCE, 0xFA, 0x11, 0xD0];
/// Without predicates.
const SIZE: usize = 64;

impl Header {
    /// x64, little endian
    #[must_use]
    pub const fn skyrim_se() -> Self {
        Self {
            user_tag: 0,
            file_version: 8,
            pointer_size: PointerSize::Eight,
            endian: Endian::Little,
            reuse_padding: 0,
            empty_base_class: 1,
            section_count: 3,
            data_section: 2,
            data_offset: 0,
            class_name_section: 0,
            class_name_offset: 0x4B,
            contents_version: *b"hk_2010.2.0-r1\0\xff",
            flags: 0,
            max_predicate: 0xffff,
            predicates: None,
        }
    }

    /// x86, little endian
    #[must_use]
    pub const fn skyrim_le() -> Self {
        let mut header = Self::skyrim_se();
        header.pointer_size = PointerSize::Four;
        header
    }

    /// x64, little endian. Without the predicates, see [`Header::for_document`].
    #[must_use]
    pub fn fallout4() -> Self {
        Self {
            file_version: 11,
            contents_version: *b"hk_2014.1.0-r1\0\xff",
            max_predicate: 21,
            predicates: Some(Vec::new()),
            ..Self::skyrim_se()
        }
    }

    /// x64, little endian. Without the predicates, see [`Header::for_document`].
    #[must_use]
    pub fn of_schema(schema: &Schema) -> Self {
        match schema.file_version {
            11 => Self::fallout4(),
            _ => Self::skyrim_se(),
        }
    }

    /// The header that the game's own files with these objects have. (little endian)
    #[must_use]
    pub fn for_document(document: &Document<'_>, pointer_size: PointerSize) -> Self {
        let has_class = |name| {
            document
                .objects()
                .any(|(_, object)| object.class.name == name)
        };
        let mut header = Self::of_schema(document.schema);
        header.pointer_size = pointer_size;
        // All animations and skeletons of Fallout 4 have these bytes, and no other file.
        if document.schema.file_version == 11 && has_class("hkaAnimationContainer") {
            header.predicates = Some(vec![20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        }
        header
    }

    /// e.g. `hk_2010.2.0-r1`
    #[must_use]
    pub fn contents_version(&self) -> &str {
        let text = match self.contents_version.iter().position(|byte| *byte == 0) {
            Some(end) => self.contents_version.get(..end),
            None => None,
        };
        match text {
            Some(text) => core::str::from_utf8(text).unwrap_or_default(),
            None => "",
        }
    }

    /// Bytes of one section header.
    pub(super) const fn section_header_size(&self) -> usize {
        if self.is_hk2014() { 64 } else { 48 }
    }

    pub(super) const fn is_hk2014(&self) -> bool {
        self.file_version >= 11
    }

    /// Start of the section headers.
    pub(super) const fn size(&self) -> usize {
        match &self.predicates {
            Some(predicates) => SIZE.saturating_add(predicates.len()),
            None => SIZE,
        }
    }

    /// The error has the offset of the wrong bytes.
    pub(super) fn read(bytes: &[u8]) -> Result<Self, (usize, ErrorKind)> {
        // One byte fields do not depend on the endian, which is not known yet.
        let start = Input::new(bytes, Endian::Little);
        match at(0, start.array(0))? {
            MAGIC => {}
            TAG_FILE_MAGIC => return Err((0, ErrorKind::TagFile)),
            magic => return Err((0, ErrorKind::NotHkx { magic })),
        }
        let pointer_size = match at(16, start.u8(16))? {
            4 => PointerSize::Four,
            8 => PointerSize::Eight,
            size => return Err((16, ErrorKind::UnsupportedPointerSize { size })),
        };
        let endian = match at(17, start.u8(17))? {
            0 => Endian::Big,
            1 => Endian::Little,
            value => return Err((17, ErrorKind::InvalidEndian { value })),
        };

        let input = Input::new(bytes, endian);
        let u32 = |offset| at(offset, input.u32(offset));
        let predicates = match at(62, input.u16(62))? {
            0x8000.. => None,
            len => Some(at(SIZE, input.slice(SIZE, usize::from(len)))?.to_vec()),
        };
        Ok(Self {
            user_tag: u32(8)?,
            file_version: u32(12)?,
            pointer_size,
            endian,
            reuse_padding: at(18, input.u8(18))?,
            empty_base_class: at(19, input.u8(19))?,
            section_count: u32(20)?,
            data_section: u32(24)?,
            data_offset: u32(28)?,
            class_name_section: u32(32)?,
            class_name_offset: u32(36)?,
            contents_version: at(40, input.array(40))?,
            flags: u32(56)?,
            max_predicate: at(60, input.u16(60))?,
            predicates,
        })
    }

    /// `None`: the predicates are too long.
    pub(super) fn write(&self, out: &mut Vec<u8>) -> Option<()> {
        let u32 = |n: u32| match self.endian {
            Endian::Little => n.to_le_bytes(),
            Endian::Big => n.to_be_bytes(),
        };
        let u16 = |n: u16| match self.endian {
            Endian::Little => n.to_le_bytes(),
            Endian::Big => n.to_be_bytes(),
        };
        let predicates_len = match &self.predicates {
            Some(predicates) => i16::try_from(predicates.len()).ok()?.cast_unsigned(),
            None => 0xffff,
        };

        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&u32(self.user_tag));
        out.extend_from_slice(&u32(self.file_version));
        out.push(match self.pointer_size {
            PointerSize::Four => 4,
            PointerSize::Eight => 8,
        });
        out.push(match self.endian {
            Endian::Big => 0,
            Endian::Little => 1,
        });
        out.push(self.reuse_padding);
        out.push(self.empty_base_class);
        out.extend_from_slice(&u32(self.section_count));
        out.extend_from_slice(&u32(self.data_section));
        out.extend_from_slice(&u32(self.data_offset));
        out.extend_from_slice(&u32(self.class_name_section));
        out.extend_from_slice(&u32(self.class_name_offset));
        out.extend_from_slice(&self.contents_version);
        out.extend_from_slice(&u32(self.flags));
        out.extend_from_slice(&u16(self.max_predicate));
        out.extend_from_slice(&u16(predicates_len));
        if let Some(predicates) = &self.predicates {
            out.extend_from_slice(predicates);
        }
        Some(())
    }
}

fn at<T>(offset: usize, result: Result<T, ErrorKind>) -> Result<T, (usize, ErrorKind)> {
    match result {
        Ok(value) => Ok(value),
        Err(kind) => Err((offset, kind)),
    }
}

/// Positions in one section header. Fixup positions are absolute.
#[derive(Debug, Clone, Copy)]
pub(super) struct Section {
    pub start: usize,
    pub local: usize,
    pub global: usize,
    pub virtual_: usize,
    pub exports: usize,
}

impl Section {
    /// `offset`: start of the section header.
    pub fn read(input: Input<'_>, offset: usize) -> Result<Self, ErrorKind> {
        use super::input::add;

        let number = |at| Ok(to_usize(input.u32(add(offset, at)?)?));
        let start = number(20)?;
        Ok(Self {
            start,
            local: add(start, number(24)?)?,
            global: add(start, number(28)?)?,
            virtual_: add(start, number(32)?)?,
            exports: add(start, number(36)?)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let mut fallout_animation = Header::fallout4();
        fallout_animation.predicates = Some(vec![7; 16]);
        let mut console = Header::skyrim_le();
        console.endian = Endian::Big;

        for header in [
            Header::skyrim_se(),
            Header::skyrim_le(),
            Header::fallout4(),
            console,
            fallout_animation,
        ] {
            let mut bytes = Vec::new();
            header.write(&mut bytes).unwrap();
            assert_eq!(bytes.len(), header.size());
            assert_eq!(Header::read(&bytes), Ok(header));
        }
    }

    #[test]
    fn broken_headers() {
        let mut bytes = Vec::new();
        Header::skyrim_se().write(&mut bytes).unwrap();

        assert_eq!(
            Header::read(&bytes[..10]).unwrap_err().1,
            ErrorKind::UnexpectedEof { need: 1 }
        );
        assert_eq!(Header::read(&TAG_FILE_MAGIC), Err((0, ErrorKind::TagFile)));
        bytes[16] = 5;
        assert_eq!(
            Header::read(&bytes),
            Err((16, ErrorKind::UnsupportedPointerSize { size: 5 }))
        );
    }
}
