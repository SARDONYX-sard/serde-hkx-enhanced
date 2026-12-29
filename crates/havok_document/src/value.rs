//! Values of fields.
use crate::document::{ObjId, Object};
use hkx_schema::{EnumRef, Field, Kind, Shape};
use std::borrow::Cow;
use stdx::num::to_usize;

/// Value of a [`Field`].
///
/// Integers have one variant for each width, so a value always fits in its field.
#[derive(Debug, Clone, PartialEq)]
pub enum Value<'a> {
    Bool(bool),
    Char(u8),
    I8(i8),
    U8(u8),
    I16(i16),
    U16(u16),
    I32(i32),
    U32(u32),
    I64(i64),
    U64(u64),
    /// 4 bytes on x86, 8 bytes on x64.
    Ulong(u64),
    F32(f32),
    /// Raw bits of a 16 bit float.
    Half(u16),
    /// `$eventID[name]$` in place of an integer.
    EventId(Cow<'a, str>),
    /// `$variableID[name]$` in place of an integer.
    VariableId(Cow<'a, str>),
    /// Little endian bytes of a math type, or of an array of numbers or math types.
    ///
    /// Borrowed from the input when possible. See [`Value::elements`] to edit single elements.
    Pod(Cow<'a, [u8]>),
    /// `None`: null pointer.
    String(Option<Cow<'a, str>>),
    Pointer(Option<ObjId>),
    /// A pointer by the name of its target (e.g. `#0050`), for a value that is not in a document yet.
    /// It must be a [`Value::Pointer`] before the document is written.
    Named(Cow<'a, str>),
    Variant {
        object: Option<ObjId>,
        class: Option<ObjId>,
    },
    Struct(Box<[Self]>),
    Array(Vec<Self>),
}

impl<'a> Value<'a> {
    /// The value of a field that is missing in XML.
    ///
    /// Zero, except for enums: they get their first item, as in the original SDK output.
    #[must_use]
    pub fn default_of(field: &Field) -> Self {
        match field.shape {
            Shape::One => Self::default_element(field),
            Shape::Fixed(count) => match pod(field.kind) {
                Some(pod) => {
                    let zeros = std::iter::repeat_n([0].repeat(pod.size), to_usize(count));
                    Self::Pod(Cow::Owned(zeros.flatten().collect()))
                }
                None => Self::Array(
                    std::iter::repeat_with(|| Self::default_element(field))
                        .take(to_usize(count))
                        .collect(),
                ),
            },
            Shape::Array | Shape::SimpleArray | Shape::RelArray => Self::Array(Vec::new()),
        }
    }

    /// One element of an array, or the value of any other field
    #[must_use]
    pub fn default_element(field: &Field) -> Self {
        if let Some(EnumRef::Enum(names)) = field.names
            && let Some((_, first)) = names.items.first()
            && let Some(value) = Self::from_bits(field.kind, first.cast_unsigned())
        {
            return value;
        }
        if let Some(zero) = Self::from_bits(field.kind, 0) {
            return zero;
        }
        match field.kind {
            Kind::Bool => Self::Bool(false),
            Kind::Char => Self::Char(0),
            Kind::F32 => Self::F32(0.0),
            Kind::Half => Self::Half(0),
            Kind::String => Self::String(None),
            Kind::Pointer => Self::Pointer(None),
            Kind::Variant => Self::Variant {
                object: None,
                class: None,
            },
            Kind::Struct => match field.class {
                Some(class) => Self::Struct(Object::new(class).fields),
                None => Self::Struct(Box::default()),
            },
            kind => match pod(kind) {
                Some(pod) => Self::Pod(Cow::Owned(vec![0; pod.size])),
                None => Self::Array(Vec::new()),
            },
        }
    }

    /// An integer from the low bits of `bits`. `None` if `kind` is not an integer.
    #[must_use]
    pub const fn from_bits(kind: Kind, bits: u64) -> Option<Self> {
        let [a, b, c, d, ..] = bits.to_le_bytes();
        Some(match kind {
            Kind::I8 => Self::I8(i8::from_le_bytes([a])),
            Kind::U8 => Self::U8(a),
            Kind::I16 => Self::I16(i16::from_le_bytes([a, b])),
            Kind::U16 => Self::U16(u16::from_le_bytes([a, b])),
            Kind::I32 => Self::I32(i32::from_le_bytes([a, b, c, d])),
            Kind::U32 => Self::U32(u32::from_le_bytes([a, b, c, d])),
            Kind::I64 => Self::I64(bits.cast_signed()),
            Kind::U64 => Self::U64(bits),
            Kind::Ulong => Self::Ulong(bits),
            _ => return None,
        })
    }

    /// The stored bits of an integer, without sign extension. `None` if this is not an integer.
    #[must_use]
    pub fn bits(&self) -> Option<u64> {
        Some(match *self {
            Self::I8(n) => u64::from(n.cast_unsigned()),
            Self::U8(n) => u64::from(n),
            Self::I16(n) => u64::from(n.cast_unsigned()),
            Self::U16(n) => u64::from(n),
            Self::I32(n) => u64::from(n.cast_unsigned()),
            Self::U32(n) => u64::from(n),
            Self::I64(n) => n.cast_unsigned(),
            Self::U64(n) | Self::Ulong(n) => n,
            _ => return None,
        })
    }

    /// Turns a [`Value::Pod`] array of `kind` into a [`Value::Array`], and returns its elements.
    ///
    /// `None` if this is not an array.
    pub fn elements(&mut self, kind: Kind) -> Option<&mut Vec<Self>> {
        if let Self::Pod(bytes) = self {
            let pod = pod(kind)?;
            let elements = bytes
                .chunks_exact(pod.size)
                .map(|chunk| Value::from_pod(kind, chunk).into_owned())
                .collect();
            *self = Self::Array(elements);
        }
        match self {
            Self::Array(elements) => Some(elements),
            _ => None,
        }
    }

    /// One element of a [`Value::Pod`] array. `element` must have the size of `kind`.
    #[must_use]
    pub fn from_pod(kind: Kind, element: &'a [u8]) -> Self {
        let mut bits = [0; 8];
        for (to, from) in bits.iter_mut().zip(element) {
            *to = *from;
        }
        let [a, b, c, d, ..] = bits;
        if let Some(integer) = Self::from_bits(kind, u64::from_le_bytes(bits)) {
            return integer;
        }
        match kind {
            Kind::Bool => Self::Bool(a != 0),
            Kind::Char => Self::Char(a),
            Kind::F32 => Self::F32(f32::from_le_bytes([a, b, c, d])),
            Kind::Half => Self::Half(u16::from_le_bytes([a, b])),
            _ => Self::Pod(Cow::Borrowed(element)),
        }
    }

    /// Appends the little endian bytes. `false` if this value has no fixed bytes.
    pub fn push_pod(&self, out: &mut Vec<u8>) -> bool {
        match self {
            Self::Bool(b) => out.push(u8::from(*b)),
            Self::Char(n) | Self::U8(n) => out.push(*n),
            Self::I8(n) => out.extend_from_slice(&n.to_le_bytes()),
            Self::I16(n) => out.extend_from_slice(&n.to_le_bytes()),
            Self::U16(n) | Self::Half(n) => out.extend_from_slice(&n.to_le_bytes()),
            Self::I32(n) => out.extend_from_slice(&n.to_le_bytes()),
            Self::U32(n) => out.extend_from_slice(&n.to_le_bytes()),
            Self::I64(n) => out.extend_from_slice(&n.to_le_bytes()),
            Self::U64(n) => out.extend_from_slice(&n.to_le_bytes()),
            Self::F32(n) => out.extend_from_slice(&n.to_le_bytes()),
            Self::Pod(bytes) => out.extend_from_slice(bytes),
            _ => return false,
        }
        true
    }

    /// Copies everything borrowed.
    #[must_use]
    pub fn into_owned(self) -> Value<'static> {
        match self {
            Self::Bool(v) => Value::Bool(v),
            Self::Char(v) => Value::Char(v),
            Self::I8(v) => Value::I8(v),
            Self::U8(v) => Value::U8(v),
            Self::I16(v) => Value::I16(v),
            Self::U16(v) => Value::U16(v),
            Self::I32(v) => Value::I32(v),
            Self::U32(v) => Value::U32(v),
            Self::I64(v) => Value::I64(v),
            Self::U64(v) => Value::U64(v),
            Self::Ulong(v) => Value::Ulong(v),
            Self::F32(v) => Value::F32(v),
            Self::Half(v) => Value::Half(v),
            Self::EventId(v) => Value::EventId(Cow::Owned(v.into_owned())),
            Self::VariableId(v) => Value::VariableId(Cow::Owned(v.into_owned())),
            Self::Pod(v) => Value::Pod(Cow::Owned(v.into_owned())),
            Self::String(Some(v)) => Value::String(Some(Cow::Owned(v.into_owned()))),
            Self::String(None) => Value::String(None),
            Self::Pointer(v) => Value::Pointer(v),
            Self::Named(v) => Value::Named(Cow::Owned(v.into_owned())),
            Self::Variant { object, class } => Value::Variant { object, class },
            Self::Struct(v) => Value::Struct(v.into_iter().map(Self::into_owned).collect()),
            Self::Array(v) => Value::Array(v.into_iter().map(Self::into_owned).collect()),
        }
    }

    /// For error messages.
    #[must_use]
    pub const fn type_name(&self) -> &'static str {
        match self {
            Self::Bool(_) => "hkBool",
            Self::Char(_) => "hkChar",
            Self::I8(_) => "hkInt8",
            Self::U8(_) => "hkUint8",
            Self::I16(_) => "hkInt16",
            Self::U16(_) => "hkUint16",
            Self::I32(_) => "hkInt32",
            Self::U32(_) => "hkUint32",
            Self::I64(_) => "hkInt64",
            Self::U64(_) => "hkUint64",
            Self::Ulong(_) => "hkUlong",
            Self::F32(_) => "hkReal",
            Self::Half(_) => "hkHalf",
            Self::EventId(_) => "event ID",
            Self::VariableId(_) => "variable ID",
            Self::Pod(_) => "raw bytes",
            Self::String(_) => "hkStringPtr",
            Self::Pointer(_) => "pointer",
            Self::Named(_) => "name of an object",
            Self::Variant { .. } => "hkVariant",
            Self::Struct(_) => "struct",
            Self::Array(_) => "array",
        }
    }
}

/// Size of a type that is kept as bytes in [`Value::Pod`].
#[derive(Debug, Clone, Copy)]
pub struct Pod {
    /// Bytes of one element.
    pub size: usize,
    /// Bytes of one number in it. This is the unit of a byte swap.
    pub number: usize,
}

/// `None` for types that need more than their bytes, or whose size depends on the pointer size.
#[must_use]
pub const fn pod(kind: Kind) -> Option<Pod> {
    let (size, number) = match kind {
        Kind::Bool | Kind::Char | Kind::I8 | Kind::U8 => (1, 1),
        Kind::I16 | Kind::U16 | Kind::Half => (2, 2),
        Kind::I32 | Kind::U32 | Kind::F32 => (4, 4),
        Kind::I64 | Kind::U64 => (8, 8),
        Kind::Vector4 | Kind::Quaternion => (16, 4),
        Kind::Matrix3 | Kind::Rotation | Kind::QsTransform => (48, 4),
        Kind::Matrix4 | Kind::Transform => (64, 4),
        Kind::Void | Kind::Ulong | Kind::Pointer | Kind::String | Kind::Struct | Kind::Variant => {
            return None;
        }
    };
    Some(Pod { size, number })
}

#[cfg(test)]
mod tests {
    use super::*;
    use hkx_schema::HK2010;

    #[test]
    fn value_is_small() {
        assert_eq!(size_of::<Value<'_>>(), 32);
    }

    #[test]
    fn integers_keep_their_bits() {
        for (kind, bits, value) in [
            (Kind::I8, 0xff, Value::I8(-1)),
            (Kind::U8, 0xff, Value::U8(255)),
            (Kind::I16, 0x8000, Value::I16(i16::MIN)),
            (Kind::U32, 0xffff_ffff, Value::U32(u32::MAX)),
            (Kind::I64, u64::MAX, Value::I64(-1)),
            (Kind::U64, u64::MAX, Value::U64(u64::MAX)),
        ] {
            assert_eq!(Value::from_bits(kind, bits), Some(value.clone()));
            assert_eq!(value.bits(), Some(bits));
        }
        assert_eq!(Value::from_bits(Kind::F32, 0), None);
    }

    #[test]
    fn pod_expands_on_demand() {
        let mut value = Value::Pod(Cow::Borrowed(&[1, 0, 0xff, 0xff]));
        let elements = value.elements(Kind::I16).unwrap();
        assert_eq!(elements, &[Value::I16(1), Value::I16(-1)]);
        elements.push(Value::EventId("jump".into()));
        assert!(matches!(value, Value::Array(v) if v.len() == 3));
    }

    #[test]
    fn missing_enum_is_the_first_item() {
        let class = HK2010.find("hkbVariableInfo").unwrap();
        let (_, field) = class.field("type").unwrap();
        assert_eq!(Value::default_of(field), Value::I8(-1)); // VARIABLE_TYPE_INVALID
    }
}
