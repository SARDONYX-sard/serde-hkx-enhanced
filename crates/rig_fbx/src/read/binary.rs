//! Binary form. See the crate docs for the layout.
use super::node::{self, MAX_DEPTH, Node, Result, Value};
use crate::{Error, MAGIC};
use std::borrow::Cow;
use stdx::{Reader, TooShort, num};

pub fn read(bytes: &[u8]) -> Result<Node<'_>> {
    let mut file = File {
        input: Reader::new(bytes),
        has_large_offsets: false,
    };
    match file.root() {
        Ok(children) => Ok(Node {
            children,
            ..Node::default()
        }),
        Err(message) => Err(Error::Binary {
            offset: file.input.position(),
            message,
        }),
    }
}

struct File<'a> {
    input: Reader<'a>,
    has_large_offsets: bool,
}

type Part<T> = std::result::Result<T, &'static str>;

impl<'a> File<'a> {
    fn root(&mut self) -> Part<Vec<Node<'a>>> {
        self.input.skip(MAGIC.len())?;
        self.input.skip(2)?;
        self.has_large_offsets = self.input.u32()? >= 7500;
        let mut nodes = Vec::new();
        while !self.input.is_empty()
            && let Some(node) = self.node(MAX_DEPTH)?
        {
            nodes.push(node);
        }
        Ok(nodes)
    }

    fn offset(&mut self) -> Part<usize> {
        match self.has_large_offsets {
            true => usize::try_from(self.input.u64()?).map_err(|_| TooShort::MESSAGE),
            false => Ok(self.input.count()?),
        }
    }

    /// `None`: null record
    fn node(&mut self, depth: usize) -> Part<Option<Node<'a>>> {
        let depth = depth.checked_sub(1).ok_or("there are too many levels")?;
        let end = self.offset()?;
        let count = self.offset()?;
        let _size = self.offset()?;
        let name = self.input.u8()?;
        if end == 0 {
            return Ok(None);
        }
        let name = String::from_utf8_lossy(self.input.take(name.into())?);
        // A wrong count must not take all memory.
        let mut values = Vec::with_capacity(count.min(16));
        for _ in 0..count {
            values.push(self.value()?);
        }
        let mut children = Vec::new();
        while self.input.position() < end {
            match self.node(depth)? {
                Some(child) => children.push(child),
                None => break,
            }
        }
        if self.input.position() != end {
            return Err("the node has another size than its contents");
        }
        Ok(Some(Node {
            name,
            values,
            children,
        }))
    }

    fn value(&mut self) -> Part<Value<'a>> {
        let input = &mut self.input;
        let kind = input.u8()?;
        Ok(match kind {
            b'C' => Value::Int(input.u8()?.into()),
            b'Y' => Value::Int(input.i16()?.into()),
            b'I' => Value::Int(input.i32()?.into()),
            b'L' => Value::Int(input.i64()?),
            b'F' => Value::Real(input.f32()?.into()),
            b'D' => Value::Real(input.f64()?),
            b'S' | b'R' => {
                let length = input.count()?;
                let bytes = input.take(length)?;
                match kind {
                    b'S' => Value::Text(String::from_utf8_lossy(bytes)),
                    _ => Value::Bytes,
                }
            }
            b'b' | b'c' | b'i' | b'l' | b'f' | b'd' => {
                let count = input.count()?;
                let is_compressed = input.u32()? != 0;
                let size = input.count()?;
                Value::Array(node::Array::Binary(Array {
                    kind,
                    count,
                    is_compressed,
                    offset: input.position(),
                    bytes: input.take(size)?,
                }))
            }
            _ => return Err("unknown type of a value"),
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Array<'a> {
    kind: u8,
    count: usize,
    is_compressed: bool,
    /// In the file, for errors
    offset: usize,
    bytes: &'a [u8],
}

impl Array<'_> {
    pub fn numbers(&self) -> Result<Vec<f64>> {
        let size = match self.kind {
            b'b' | b'c' => 1,
            b'i' | b'f' => 4,
            _ => 8,
        };
        let error = |message| Error::Binary {
            offset: self.offset,
            message,
        };
        let size = self.count.saturating_mul(size);
        let bytes = match self.is_compressed {
            true => miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(self.bytes, size)
                .map(Cow::Owned)
                .map_err(|_| error("the array cannot be decompressed"))?,
            false => Cow::Borrowed(self.bytes),
        };
        if bytes.len() != size {
            return Err(error("the array has another size than its numbers"));
        }
        Ok(match self.kind {
            b'i' => convert(&bytes, |n| i32::from_le_bytes(n).into()),
            b'f' => convert(&bytes, |n| f32::from_le_bytes(n).into()),
            b'l' => convert(&bytes, |n| num::int_to_f64(i64::from_le_bytes(n))),
            b'd' => convert(&bytes, f64::from_le_bytes),
            _ => convert(&bytes, |[n]| n.into()),
        })
    }
}

fn convert<const N: usize>(bytes: &[u8], number: impl Fn([u8; N]) -> f64) -> Vec<f64> {
    let (numbers, _) = bytes.as_chunks();
    numbers.iter().map(|bytes| number(*bytes)).collect()
}
