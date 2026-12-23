use crate::num;
use core::fmt;

/// The data ends before the value that is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooShort;

impl TooShort {
    pub const MESSAGE: &str = "the data is too short";
}

impl From<TooShort> for &'static str {
    fn from(_: TooShort) -> Self {
        TooShort::MESSAGE
    }
}

impl fmt::Display for TooShort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(Self::MESSAGE)
    }
}

impl core::error::Error for TooShort {}

type Result<T> = core::result::Result<T, TooShort>;

/// Reads little endian numbers and parts of bytes, one after the other, without a copy.
#[derive(Debug, Clone)]
pub struct Reader<'a> {
    rest: &'a [u8],
    /// Of all bytes, to know the position.
    len: usize,
}

impl<'a> Reader<'a> {
    #[inline]
    #[must_use]
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self {
            rest: bytes,
            len: bytes.len(),
        }
    }

    /// What is not read yet.
    #[inline]
    #[must_use]
    pub const fn rest(&self) -> &'a [u8] {
        self.rest
    }

    #[inline]
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.rest.is_empty()
    }

    /// Number of bytes that are read.
    #[inline]
    #[must_use]
    pub const fn position(&self) -> usize {
        self.len.saturating_sub(self.rest.len())
    }

    /// The next `len` bytes.
    ///
    /// # Errors
    /// There are not enough bytes. This is the only error of all methods.
    #[inline]
    pub const fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        match self.rest.split_at_checked(len) {
            Some((part, rest)) => {
                self.rest = rest;
                Ok(part)
            }
            None => Err(TooShort),
        }
    }

    /// # Errors
    /// There are not enough bytes.
    #[inline]
    pub const fn skip(&mut self, len: usize) -> Result<()> {
        match self.take(len) {
            Ok(_) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Skips to the next position that is a multiple of `to`, or to the end.
    #[inline]
    pub const fn align(&mut self, to: usize) {
        let position = self.position();
        let gap = position.next_multiple_of(to).saturating_sub(position);
        self.rest = match self.rest.split_at_checked(gap) {
            Some((_, rest)) => rest,
            None => &[],
        };
    }

    /// # Errors
    /// There are not enough bytes.
    #[inline]
    pub const fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        match self.rest.split_first_chunk() {
            Some((part, rest)) => {
                self.rest = rest;
                Ok(*part)
            }
            None => Err(TooShort),
        }
    }

    /// The next `count` items of `size` bytes.
    ///
    /// # Errors
    /// There are not enough bytes.
    #[inline]
    pub const fn take_items(&mut self, count: usize, size: usize) -> Result<&'a [u8]> {
        match count.checked_mul(size) {
            Some(len) => self.take(len),
            None => Err(TooShort),
        }
    }

    /// The next `count` items of `N` bytes.
    ///
    /// # Errors
    /// There are not enough bytes.
    #[inline]
    pub const fn arrays<const N: usize>(&mut self, count: usize) -> Result<&'a [[u8; N]]> {
        match self.take_items(count, N) {
            Ok(bytes) => Ok(bytes.as_chunks().0),
            Err(error) => Err(error),
        }
    }

    /// # Errors
    /// There are not enough bytes.
    #[inline]
    pub const fn u8(&mut self) -> Result<u8> {
        match self.array() {
            Ok([byte]) => Ok(byte),
            Err(error) => Err(error),
        }
    }

    /// A `u32` number of items.
    ///
    /// # Errors
    /// There are not enough bytes.
    #[inline]
    pub fn count(&mut self) -> Result<usize> {
        self.u32().map(num::to_usize)
    }

    /// # Errors
    /// There are not enough bytes.
    #[inline]
    pub fn floats<const N: usize>(&mut self) -> Result<[f32; N]> {
        let mut floats = [0.0; N];
        let bytes = self.arrays(N)?;
        for (float, bytes) in floats.iter_mut().zip(bytes) {
            *float = f32::from_le_bytes(*bytes);
        }
        Ok(floats)
    }
}

macro_rules! numbers {
    ($($number:ident)*) => {
        impl Reader<'_> {
            $(
                /// # Errors
                /// There are not enough bytes.
                #[inline]
                pub fn $number(&mut self) -> Result<$number> {
                    self.array().map($number::from_le_bytes)
                }
            )*
        }
    };
}
numbers!(u16 u32 u64 i16 i32 i64 f32 f64);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_parts() {
        let bytes = [1, 2, 0, 0, 0, 0, 0, 0, 0x80, 0x3f, 9, 9];
        let mut input = Reader::new(&bytes);
        assert_eq!(input.u8(), Ok(1));
        assert_eq!(input.clone().count(), Ok(2));
        input.align(4);
        input.align(4);
        assert_eq!(input.position(), 4);
        assert_eq!(input.u16(), Ok(0));
        assert_eq!(input.floats(), Ok([1.0]));
        assert_eq!(input.arrays(1), Ok([[9u8, 9]].as_slice()));
        assert!(input.is_empty());
    }

    #[test]
    fn nothing_is_read_after_an_error() {
        let mut input = Reader::new(&[1, 2, 3]);
        assert_eq!(input.u32(), Err(TooShort));
        assert_eq!(input.take(4), Err(TooShort));
        assert_eq!(input.arrays::<2>(usize::MAX), Err(TooShort));
        assert_eq!(input.rest(), [1, 2, 3]);
        input.align(8);
        assert_eq!(input.position(), 0);
        assert_eq!(input.u8(), Ok(1));
        input.align(8);
        assert!(input.is_empty());
    }
}
