//! [`Document`] -> bytes of a tag file (`.hkt`)
use super::{ARRAY, FORMAT, MAGIC, TUPLE, tag};
use crate::{
    WriteError,
    convert::{AllMembers, Data, File, Order, convert},
    types::{Member, TagKind, TagShape, own_members},
};
use havok_document::{Document, IdMaps, schema::Class};
use std::collections::HashMap;
use stdx::num::to_u64;

/// Writes a tag file (`.hkt`), as hkxcmd writes it with `-v:TAGFILE`.
///
/// Only has the objects that the root reaches. `with_ignored`: also has the values of `SERIALIZE_IGNORED` fields.
///
/// # Errors
/// - A pointer to a missing object, an unknown event or variable name, or a value of the wrong type.
/// - The document is not one of hk2010.
///
/// # Example
/// ```no_run
/// use hkx::IdMaps;
///
/// let bytes = std::fs::read("defaultmale.hkx")?;
/// let document = hkx::from_bytes(&bytes)?;
/// let tag_file = hkt::to_bytes(&document, &IdMaps::of(&document), false)?;
/// std::fs::write("defaultmale.hkt", tag_file)?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn to_bytes(
    document: &Document<'_>,
    ids: &IdMaps,
    with_ignored: bool,
) -> Result<Vec<u8>, WriteError> {
    let mut file = convert(document, ids, Order::LastTarget, with_ignored)?;
    let mut writer = Writer {
        out: MAGIC.to_vec(),
        strings: HashMap::from([(Some(""), 0), (None, 1)]),
        numbers: std::mem::take(&mut file.numbers),
        members: std::mem::take(&mut file.members),
    };
    writer.file(&file, with_ignored);
    Ok(writer.out)
}

struct Writer<'d> {
    out: Vec<u8>,
    /// Strings that were written, with their index
    strings: HashMap<Option<&'d str>, usize>,
    numbers: Vec<u32>,
    members: AllMembers,
}

impl<'d> Writer<'d> {
    fn file(&mut self, file: &File<'d>, with_ignored: bool) {
        self.integer(tag::FILE_INFO);
        self.integer(FORMAT);
        let mut types = HashMap::with_capacity(file.classes.len());
        for class in &file.classes {
            self.integer(tag::CLASS);
            self.class(class, &types, with_ignored);
            types.insert(*class, types.len().saturating_add(1));
        }
        for (class, fields) in &file.objects {
            self.integer(tag::NUMBERED_OBJECT);
            self.len(types.get(class).copied().unwrap_or_default());
            let members = self.members.get(class);
            self.structs(&members, &[fields], false);
        }
        self.integer(tag::END);
    }

    fn class(
        &mut self,
        class: &'static Class,
        types: &HashMap<&'static Class, usize>,
        with_ignored: bool,
    ) {
        self.string(Some(class.name));
        self.integer(class.version.into());
        let parent = class.parent.and_then(|parent| types.get(parent));
        self.len(parent.copied().unwrap_or_default());
        let members: Vec<_> = own_members(class, with_ignored).collect();
        self.len(members.len());
        for member in members {
            self.string(Some(member.field.name));
            let shape = match member.shape {
                TagShape::One => 0,
                TagShape::Array => ARRAY,
                TagShape::Tuple(_) => TUPLE,
            };
            self.len(member.kind.number() | shape);
            if let TagShape::Tuple(len) = member.shape {
                self.integer(len.into());
            }
            if matches!(member.kind, TagKind::Ref | TagKind::Struct) {
                self.string(member.class);
            }
        }
    }

    /// The first byte has the sign and 6 bits, and all others 7 bits. The highest bit: there are more.
    fn integer(&mut self, number: i64) {
        let mut rest = number.unsigned_abs();
        let [low, ..] = rest.to_le_bytes();
        let mut byte = (low & 0x3f) << 1 | u8::from(number < 0);
        rest >>= 6;
        while rest != 0 {
            self.out.push(byte | 0x80);
            let [low, ..] = rest.to_le_bytes();
            byte = low & 0x7f;
            rest >>= 7;
        }
        self.out.push(byte);
    }

    fn len(&mut self, len: usize) {
        self.integer(to_u64(len).cast_signed());
    }

    /// A new string with its length, or the index of an old one as a negative number
    fn string(&mut self, text: Option<&'d str>) {
        match (self.strings.get(&text), text) {
            (Some(index), _) => self.integer(to_u64(*index).cast_signed().saturating_neg()),
            (None, Some(new)) => {
                self.strings.insert(text, self.strings.len());
                self.len(new.len());
                self.out.extend_from_slice(new.as_bytes());
            }
            (None, None) => {} // It is always there.
        }
    }

    /// A bit for each member that any of the structs has, and then all values of the first one, and so on.
    ///
    /// `is_array`: `false` for an object, and the structs in it.
    fn structs(&mut self, members: &[Member], structs: &[&[Option<Data<'d>>]], is_array: bool) {
        let is_used = |index: usize| {
            let mut fields = structs.iter().filter_map(|fields| fields.get(index));
            fields.any(Option::is_some)
        };
        let used: Vec<bool> = (0..members.len()).map(is_used).collect();
        for bits in used.chunks(8) {
            let bits = bits.iter().rev();
            self.out
                .push(bits.fold(0, |byte, is_used| byte << 1 | u8::from(*is_used)));
        }
        for (index, member) in members.iter().enumerate() {
            if used.get(index) != Some(&true) {
                continue;
            }
            let values = structs
                .iter()
                .map(|fields| fields.get(index).and_then(Option::as_ref));
            if member.shape == TagShape::One {
                let values: Vec<_> = values.collect();
                self.values(member, &values, is_array);
                continue;
            }
            for list in values {
                let list = match list {
                    Some(Data::List(list)) => list.as_slice(),
                    _ => &[],
                };
                if member.shape == TagShape::Array {
                    self.len(list.len());
                }
                let values: Vec<_> = list.iter().map(Some).collect();
                self.values(member, &values, true);
            }
        }
    }

    /// `None`: zero
    fn values(&mut self, member: &Member, values: &[Option<&Data<'d>>], is_array: bool) {
        let integers = values.iter().map(|value| match value {
            Some(Data::Int(number)) => *number,
            _ => 0,
        });
        match member.kind {
            TagKind::Void => {}
            TagKind::Byte => {
                self.out.extend(integers.map(|number| {
                    let [byte, ..] = number.to_le_bytes();
                    byte
                }));
            }
            TagKind::Int => {
                if is_array {
                    let is_small = |number| i32::try_from(number).is_ok();
                    self.integer(if integers.clone().all(is_small) { 4 } else { 8 });
                }
                integers.for_each(|number| self.integer(number));
            }
            TagKind::Real => {
                for value in values {
                    let real = match value {
                        Some(Data::Real(real)) => *real,
                        _ => 0.0,
                    };
                    self.out.extend_from_slice(&real.to_le_bytes());
                }
            }
            TagKind::Vec4 | TagKind::Vec8 | TagKind::Vec12 | TagKind::Vec16 => {
                self.vectors(member.kind, values, is_array);
            }
            TagKind::Ref => {
                for value in values {
                    let number = match value {
                        Some(Data::Ref(Some(target))) => self.numbers.get(*target).copied(),
                        _ => None,
                    };
                    self.integer(number.unwrap_or_default().into());
                }
            }
            TagKind::String => {
                for value in values {
                    self.string(match value {
                        Some(Data::String(text)) => *text,
                        _ => None,
                    });
                }
            }
            TagKind::Struct => {
                let members = self.members.of_struct(member);
                let structs: Vec<&[_]> = values
                    .iter()
                    .map(|value| match value {
                        Some(Data::Struct(fields)) => fields.as_slice(),
                        _ => &[],
                    })
                    .collect();
                self.structs(&members, &structs, is_array);
            }
        }
    }

    /// Arrays of `vec4` tell how many reals each has, because the last one is often zero.
    fn vectors(&mut self, kind: TagKind, values: &[Option<&Data<'d>>], is_array: bool) {
        const ZERO: [u8; 64] = [0; 64];

        let size = kind.reals().unwrap_or_default().saturating_mul(4);
        let mut used = size;
        let vectors = values.iter().map(|value| match value {
            Some(Data::Vector(vector)) => *vector,
            _ => ZERO.get(..size).unwrap_or_default(),
        });
        if kind == TagKind::Vec4 && is_array {
            let has_w = |vector: &[u8]| vector.get(12..) != Some(&[0; 4]);
            let has_w = vectors.clone().any(has_w);
            used = if has_w { 16 } else { 12 };
            self.integer(if has_w { 4 } else { 3 });
        }
        for vector in vectors {
            self.out
                .extend_from_slice(vector.get(..used).unwrap_or_default());
        }
    }
}
