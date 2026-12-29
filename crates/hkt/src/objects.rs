//! What bytes and XML have in common when they are read
use crate::types::{TagKind, members};
use havok_document::{
    Document, Name, ObjId, Object, Value, f32_to_half, pod,
    schema::{Class, Field, HK2010, Kind, Shape},
};
use std::{borrow::Cow, collections::HashMap, hash::Hash};
use stdx::num::to_usize;

/// How deep structs can be in arrays of structs. The classes can contain themselves in this way.
pub const MAX_DEPTH: usize = 64;

/// The objects read so far, by their number or ID in the file
pub struct Objects<'a, K> {
    document: Document<'a>,
    ids: HashMap<K, ObjId>,
}

impl<'a, K: Eq + Hash> Objects<'a, K> {
    pub fn new() -> Self {
        Self {
            document: Document::new(&HK2010),
            ids: HashMap::new(),
        }
    }

    fn id(&mut self, key: K, name: impl FnOnce() -> Name<'a>) -> ObjId {
        let document = &mut self.document;
        let id = self.ids.entry(key);
        *id.or_insert_with(|| document.reserve(name()))
    }

    /// The value of a pointer. `target`: `None` for null, else the key and name of the object
    pub fn pointer(&mut self, field: &Field, target: Option<(K, Name<'a>)>) -> Value<'a> {
        let object = target.map(|(key, name)| self.id(key, || name));
        match field.kind {
            Kind::Variant => Value::Variant {
                object,
                class: None,
            },
            _ => Value::Pointer(object),
        }
    }

    /// # Errors
    /// There already is such an object.
    pub fn define(&mut self, key: K, name: Name<'a>, object: Object<'a>) -> Result<(), String> {
        let id = self.id(key, || name);
        if self.document.get(id).is_some() {
            return Err(format!("the object {} comes twice", self.document.name(id)));
        }
        self.document.define(id, object);
        Ok(())
    }

    /// # Errors
    /// See [`inline_structs`].
    pub fn finish(mut self) -> Result<Document<'a>, String> {
        inline_structs(&mut self.document)?;
        Ok(self.document)
    }
}

/// Puts the structs that are objects in a tag file back into their arrays.
fn inline_structs(document: &mut Document<'_>) -> Result<(), String> {
    let mut arrays = Vec::new();
    for (id, object) in document.objects() {
        for member in members(object.class, false) {
            if member.field.kind == Kind::Struct && member.kind == TagKind::Ref {
                arrays.push((id, member.index, member.field));
            }
        }
    }
    if arrays.is_empty() {
        return Ok(());
    }
    let mut is_inlined = vec![false; document.slot_count()];
    for (id, index, field) in arrays {
        let object = document.get_mut(id);
        let Some(slot) = object.and_then(|object| object.fields.get_mut(index)) else {
            continue;
        };
        let Value::Array(mut elements) = std::mem::replace(slot, Value::Array(Vec::new())) else {
            continue;
        };
        for element in &mut elements {
            let Value::Pointer(target) = element else {
                continue;
            };
            let Some(target) = *target else {
                *element = zero(field);
                continue;
            };
            let name = document.name(target).to_string();
            let object = document.get_mut(target);
            let Some(object) = object.filter(|object| Some(object.class) == field.class) else {
                let class = field.class.map_or("", |class| class.name);
                return Err(format!(
                    "`{}` needs an object {name} of the class `{class}`",
                    field.name
                ));
            };
            // Each is only in one array, so nothing is copied.
            match is_inlined.get_mut(target.index()) {
                Some(is_inlined @ false) => *is_inlined = true,
                _ => return Err(format!("the struct {name} is used twice")),
            }
            *element = Value::Struct(std::mem::take(&mut object.fields));
        }
        if let Some(object) = document.get_mut(id)
            && let Some(slot) = object.fields.get_mut(index)
        {
            *slot = Value::Array(elements);
        }
    }
    let objects = document.objects().map(|(id, _)| id);
    let order = objects.filter(|id| is_inlined.get(id.index()) != Some(&true));
    document.set_order(order.collect());
    Ok(())
}

/// # Errors
/// The number does not fit in the type.
pub fn integer<'a>(kind: Kind, number: i64) -> Result<Value<'a>, String> {
    let fits = match pod(kind).map(|pod| pod.size) {
        Some(1) => (i8::MIN.into()..=u8::MAX.into()).contains(&number),
        Some(2) => (i16::MIN.into()..=u16::MAX.into()).contains(&number),
        Some(4) => (i32::MIN.into()..=u32::MAX.into()).contains(&number),
        _ => true,
    };
    let bits = match kind {
        // Tag files have all numbers up to 32 bits as `i32`.
        Kind::Ulong => match i32::try_from(number) {
            Ok(number) => number.cast_unsigned().into(),
            Err(_) => number.cast_unsigned(),
        },
        _ => number.cast_unsigned(),
    };
    let [byte, ..] = bits.to_le_bytes();
    let value = match kind {
        Kind::Bool => Some(Value::Bool(byte != 0)),
        Kind::Char => Some(Value::Char(byte)),
        _ => Value::from_bits(kind, bits),
    };
    match value {
        Some(value) if fits => Ok(value),
        _ => Err(format!("{number} is no {kind}")),
    }
}

pub const fn real<'a>(kind: Kind, real: f32) -> Value<'a> {
    match kind {
        Kind::Half => Value::Half(f32_to_half(real)),
        _ => Value::F32(real),
    }
}

/// An array or tuple. Numbers and vectors become the bytes that hkx files have.
pub fn list<'a>(field: &Field, values: Vec<Value<'a>>) -> Value<'a> {
    let Some(pod) = pod(field.kind) else {
        return Value::Array(values);
    };
    let mut bytes = Vec::with_capacity(values.len().saturating_mul(pod.size));
    for value in &values {
        value.push_pod(&mut bytes);
    }
    Value::Pod(Cow::Owned(bytes))
}

/// The value of one element that is not in the file. Enums are 0 too, unlike in the XML of hkx files.
fn zero<'a>(field: &'static Field) -> Value<'a> {
    match (field.kind, field.class) {
        (Kind::Struct, Some(class)) => Value::Struct(zeros(class)),
        (kind, _) => Value::from_bits(kind, 0).unwrap_or_else(|| Value::default_element(field)),
    }
}

/// The value of a field that is not in the file
fn zero_field<'a>(field: &'static Field) -> Value<'a> {
    match field.shape {
        Shape::One => zero(field),
        Shape::Fixed(len) if field.kind == Kind::Struct => {
            let structs = std::iter::repeat_with(|| zero(field)).take(to_usize(len));
            Value::Array(structs.collect())
        }
        _ => Value::default_of(field),
    }
}

/// The values of an object or struct without any in the file
pub fn zeros<'a>(class: &'static Class) -> Box<[Value<'a>]> {
    class.fields.iter().map(zero_field).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integers_have_the_sign_of_their_type() {
        for (kind, number, value) in [
            (Kind::U32, -1, Some(Value::U32(u32::MAX))),
            (Kind::U32, 0xffff_ffff, Some(Value::U32(u32::MAX))),
            (Kind::U32, 0x1_0000_0000, None),
            (Kind::I8, -1, Some(Value::I8(-1))),
            (Kind::I16, -40_000, None),
            (Kind::Ulong, -1, Some(Value::Ulong(0xffff_ffff))),
            (
                Kind::Ulong,
                0x1_0000_0000,
                Some(Value::Ulong(0x1_0000_0000)),
            ),
            (Kind::U64, -1, Some(Value::U64(u64::MAX))),
            (Kind::Bool, 1, Some(Value::Bool(true))),
            (Kind::Bool, 256, None),
        ] {
            assert_eq!(integer(kind, number).ok(), value, "{kind} {number}");
        }
    }
}
