//! Typed access to the fields of an object.
use crate::ReadError;
use havok_document::{Object, Value};
use rig::{Transform, normalize};
use stdx::num;

#[derive(Clone, Copy)]
pub struct Fields<'d, 'a>(pub &'d Object<'a>);

impl<'d, 'a> Fields<'d, 'a> {
    pub const fn error(self, field: &'static str) -> ReadError {
        ReadError::Field {
            class: self.0.class.name,
            field,
        }
    }

    fn get<T>(
        self,
        field: &'static str,
        read: impl Fn(&'d Value<'a>) -> Option<T>,
    ) -> Result<T, ReadError> {
        self.0
            .get(field)
            .and_then(read)
            .ok_or_else(|| self.error(field))
    }

    /// Of an `hkInt32` that is never negative.
    pub fn count(self, field: &'static str) -> Result<usize, ReadError> {
        self.get(field, |value| match value {
            Value::I32(n) => u32::try_from(*n).ok().map(num::to_usize),
            _ => None,
        })
    }

    pub fn f32(self, field: &'static str) -> Result<f32, ReadError> {
        self.get(field, |value| match value {
            Value::F32(n) => Some(*n),
            _ => None,
        })
    }

    /// Little endian bytes of an array of numbers.
    pub fn bytes(self, field: &'static str) -> Result<&'d [u8], ReadError> {
        self.get(field, |value| match value {
            Value::Pod(bytes) => Some(&**bytes),
            Value::Array(items) if items.is_empty() => Some(&[]),
            _ => None,
        })
    }

    /// Fields of each struct in an array.
    pub fn structs(
        self,
        field: &'static str,
    ) -> Result<impl ExactSizeIterator<Item = &'d [Value<'a>]>, ReadError> {
        let items = self.get(field, |value| match value {
            Value::Array(items) => Some(items),
            _ => None,
        })?;
        Ok(items.iter().map(|item| match item {
            Value::Struct(fields) => &**fields,
            _ => &[],
        }))
    }

    /// `-1` is `None`.
    pub fn indices(self, field: &'static str) -> Result<Vec<Option<usize>>, ReadError> {
        let (items, _) = self.bytes(field)?.as_chunks();
        Ok(items
            .iter()
            .map(|item| usize::try_from(i16::from_le_bytes(*item)).ok())
            .collect())
    }

    pub fn transforms(
        self,
        field: &'static str,
    ) -> Result<impl ExactSizeIterator<Item = Transform>, ReadError> {
        let (items, _) = self.bytes(field)?.as_chunks::<48>();
        Ok(items.iter().map(transform))
    }
}

/// `hkQsTransform`: a position, a rotation and a scale of four floats each.
fn transform(bytes: &[u8; 48]) -> Transform {
    let mut floats = bytes.as_chunks().0.iter().map(|n| f32::from_le_bytes(*n));
    let mut next = || floats.next().unwrap_or_default();
    let [x, y, z, _] = [(); 4].map(|()| next());
    let rotation = [(); 4].map(|()| next());
    let scale = [(); 3].map(|()| next());
    Transform {
        position: [x, y, z],
        rotation: normalize(rotation),
        scale,
    }
}
