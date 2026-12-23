//! Checked access to the bytes of a file.
use super::{header::Endian, read::ErrorKind};

/// Bytes of a file, or of a part of it.
#[derive(Debug, Clone, Copy)]
pub struct Input<'a> {
    bytes: &'a [u8],
    pub endian: Endian,
}

impl<'a> Input<'a> {
    pub const fn new(bytes: &'a [u8], endian: Endian) -> Self {
        Self { bytes, endian }
    }

    pub const fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn slice(&self, offset: usize, len: usize) -> Result<&'a [u8], ErrorKind> {
        let end = add(offset, len)?;
        match self.bytes.get(offset..end) {
            Some(slice) => Ok(slice),
            None => Err(ErrorKind::UnexpectedEof { need: len }),
        }
    }

    pub fn array<const N: usize>(&self, offset: usize) -> Result<[u8; N], ErrorKind> {
        let tail = self.bytes.get(offset..).unwrap_or_default();
        match tail.first_chunk() {
            Some(chunk) => Ok(*chunk),
            None => Err(ErrorKind::UnexpectedEof { need: N }),
        }
    }

    pub fn u8(&self, offset: usize) -> Result<u8, ErrorKind> {
        let [byte] = self.array(offset)?;
        Ok(byte)
    }

    pub fn u16(&self, offset: usize) -> Result<u16, ErrorKind> {
        let bytes = self.array(offset)?;
        Ok(match self.endian {
            Endian::Little => u16::from_le_bytes(bytes),
            Endian::Big => u16::from_be_bytes(bytes),
        })
    }

    pub fn u32(&self, offset: usize) -> Result<u32, ErrorKind> {
        let bytes = self.array(offset)?;
        Ok(match self.endian {
            Endian::Little => u32::from_le_bytes(bytes),
            Endian::Big => u32::from_be_bytes(bytes),
        })
    }

    pub fn u64(&self, offset: usize) -> Result<u64, ErrorKind> {
        let bytes = self.array(offset)?;
        Ok(match self.endian {
            Endian::Little => u64::from_le_bytes(bytes),
            Endian::Big => u64::from_be_bytes(bytes),
        })
    }

    /// Text up to the next null byte.
    pub fn c_str(&self, offset: usize) -> Result<&'a str, ErrorKind> {
        let tail = self.bytes.get(offset..).unwrap_or_default();
        let Ok(text) = core::ffi::CStr::from_bytes_until_nul(tail) else {
            return Err(ErrorKind::StringWithoutEnd);
        };
        match text.to_str() {
            Ok(text) => Ok(text),
            Err(_) => Err(ErrorKind::StringNotUtf8),
        }
    }
}

pub const fn add(a: usize, b: usize) -> Result<usize, ErrorKind> {
    match a.checked_add(b) {
        Some(sum) => Ok(sum),
        None => Err(ErrorKind::OffsetOverflow),
    }
}

pub const fn mul(a: usize, b: usize) -> Result<usize, ErrorKind> {
    match a.checked_mul(b) {
        Some(product) => Ok(product),
        None => Err(ErrorKind::OffsetOverflow),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_follow_the_endian() {
        let bytes = [0, 0, 0, 1];
        assert_eq!(Input::new(&bytes, Endian::Big).u32(0), Ok(1));
        assert_eq!(Input::new(&bytes, Endian::Little).u32(0), Ok(1 << 24));
    }

    #[test]
    fn out_of_range_is_an_error() {
        let input = Input::new(&[0; 4], Endian::Little);
        assert_eq!(input.u32(1), Err(ErrorKind::UnexpectedEof { need: 4 }));
        assert_eq!(
            input.u32(usize::MAX),
            Err(ErrorKind::UnexpectedEof { need: 4 })
        );
        assert_eq!(input.slice(usize::MAX, 2), Err(ErrorKind::OffsetOverflow));
    }

    #[test]
    fn strings_need_an_end_and_utf8() {
        let input = Input::new(b"ab\0\xff\0cd", Endian::Little);
        assert_eq!(input.c_str(0), Ok("ab"));
        assert_eq!(input.c_str(3), Err(ErrorKind::StringNotUtf8));
        assert_eq!(input.c_str(5), Err(ErrorKind::StringWithoutEnd));
    }
}
