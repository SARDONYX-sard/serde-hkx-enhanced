//! Header and blocks. See the crate docs for the layout.
use crate::error::{Error, ErrorKind};
use std::borrow::Cow;
use stdx::{Reader, num};

pub type Result<T> = std::result::Result<T, ErrorKind>;

const VERSION: u32 = 0x1402_0007;

/// What only these files have.
pub trait ReadNif<'a> {
    fn bool(&mut self) -> Result<bool>;
    /// A 16 bit float. Infinity becomes a large number.
    fn half(&mut self) -> Result<f32>;
    /// Number of a block or of a string.
    fn index(&mut self) -> Result<Option<usize>>;
    /// With a `u32` number of items in front.
    fn indices(&mut self) -> Result<Vec<Option<usize>>>;
    /// With a `u32` length in front. Some names are in the encoding of Windows.
    fn text(&mut self) -> Result<Cow<'a, str>>;
}

impl<'a> ReadNif<'a> for Reader<'a> {
    fn bool(&mut self) -> Result<bool> {
        Ok(self.u8()? != 0)
    }

    fn half(&mut self) -> Result<f32> {
        /// 2^112: the difference of the exponents of `f32` and `f16`
        const SCALE: f32 = f32::from_bits((112 + 127) << 23);
        let half = u32::from(self.u16()?);
        let sign = (half & 0x8000) << 16;
        let value = f32::from_bits((half & 0x7fff) << 13) * SCALE;
        Ok(f32::from_bits(value.to_bits() | sign))
    }

    fn index(&mut self) -> Result<Option<usize>> {
        Ok(u32::try_from(self.i32()?).ok().map(num::to_usize))
    }

    fn indices(&mut self) -> Result<Vec<Option<usize>>> {
        let count = self.count()?;
        let mut items = Self::new(self.take_items(count, 4)?);
        (0..count).map(|_| items.index()).collect()
    }

    fn text(&mut self) -> Result<Cow<'a, str>> {
        let len = self.count()?;
        let text = self.take(len)?;
        let end = text.iter().position(|byte| *byte == 0);
        let text = text.get(..end.unwrap_or(len)).unwrap_or_default();
        Ok(String::from_utf8_lossy(text))
    }
}

#[derive(Clone, Copy)]
pub struct Block<'f, 'a> {
    pub index: usize,
    pub name: &'f str,
    data: &'a [u8],
}

impl<'a> Block<'_, 'a> {
    pub const fn reader(self) -> Reader<'a> {
        Reader::new(self.data)
    }

    pub fn error(self, kind: ErrorKind) -> Error {
        Error {
            kind,
            block: Some((self.index, self.name.to_owned())),
        }
    }
}

/// A NIF or KF file, split into its blocks.
pub struct File<'a> {
    pub bethesda_version: u32,
    types: Vec<Cow<'a, str>>,
    strings: Vec<Cow<'a, str>>,
    /// Number of the type, and the bytes
    blocks: Vec<(usize, &'a [u8])>,
    pub roots: Vec<Option<usize>>,
}

impl<'a> File<'a> {
    pub fn read(bytes: &'a [u8]) -> Result<Self> {
        // 38 bytes in all supported files
        let line = bytes.iter().take(128).position(|byte| *byte == b'\n');
        let (line, rest) = line
            .and_then(|end| bytes.split_at_checked(end.saturating_add(1)))
            .ok_or(ErrorKind::NotNif)?;
        if !line.starts_with(b"Gamebryo File Format")
            && !line.starts_with(b"NetImmerse File Format")
        {
            return Err(ErrorKind::NotNif);
        }

        let input = &mut Reader::new(rest);
        let version = input.u32()?;
        input.skip(1)?; // endian
        let user_version = input.u32()?;
        let block_count = input.count()?;
        let bethesda_version = input.u32()?;
        // Later versions are those of other games.
        if version != VERSION || !matches!(user_version, 11 | 12) || bethesda_version > 100 {
            return Err(ErrorKind::Version {
                version,
                user_version,
                bethesda_version,
            });
        }
        for _ in 0..3 {
            let length = input.u8()?;
            input.skip(length.into())?;
        }

        let types: Result<Vec<_>> = (0..input.u16()?).map(|_| input.text()).collect();
        let block_types = input.arrays(block_count)?;
        let sizes = input.arrays(block_count)?;
        let string_count = input.count()?;
        input.skip(4)?; // longest length
        let strings: Result<Vec<_>> = (0..string_count).map(|_| input.text()).collect();
        let groups = input.count()?;
        input.take_items(groups, 4)?;

        let mut blocks = Vec::with_capacity(block_count);
        for (block_type, size) in block_types.iter().zip(sizes) {
            // The highest bit is for physics.
            let block_type = u16::from_le_bytes(*block_type) & 0x7fff;
            let size = num::to_usize(u32::from_le_bytes(*size));
            blocks.push((block_type.into(), input.take(size)?));
        }
        Ok(Self {
            bethesda_version,
            types: types?,
            strings: strings?,
            blocks,
            roots: match input.indices() {
                Ok(roots) if !roots.is_empty() => roots,
                _ => vec![Some(0)],
            },
        })
    }

    pub fn block(&self, index: Option<usize>) -> Option<Block<'_, 'a>> {
        let index = index?;
        let (block_type, data) = self.blocks.get(index)?;
        Some(Block {
            index,
            name: self.types.get(*block_type).map_or("", |name| name),
            data,
        })
    }

    pub fn blocks(&self) -> impl Iterator<Item = Block<'_, 'a>> {
        (0..self.blocks.len()).filter_map(|index| self.block(Some(index)))
    }

    /// Empty if there is none.
    pub fn string(&self, index: Option<usize>) -> &str {
        index
            .and_then(|index| self.strings.get(index))
            .map_or("", |text| text)
    }
}
