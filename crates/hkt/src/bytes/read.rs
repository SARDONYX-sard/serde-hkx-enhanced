//! Bytes of a tag file (`.hkt`) -> [`Document`]
use super::{ARRAY, FORMAT, MAGIC, TUPLE, tag};
use crate::{
    objects::{MAX_DEPTH, Objects, integer, list, real, zeros},
    types::{FileType, FileTypes, Member, TagKind, TagShape},
};
use core::fmt;
use havok_document::{
    Document, Name, Object, Value,
    schema::{Class, Kind},
};
use std::borrow::Cow;
use stdx::{
    TooShort, dump,
    failure::{Result, error_at},
    num::{saturate_u32, to_usize},
    place::Place,
};

/// Reads a tag file (`.hkt`). The document borrows strings and bytes from `bytes`.
///
/// # Errors
/// The file is broken, or has other classes than those of Skyrim. The error shows the field and the bytes.
///
/// # Example
/// ```no_run
/// let bytes = std::fs::read("defaultmale.hkt")?;
/// let document = hkt::from_bytes(&bytes)?;
/// for (id, object) in document.objects() {
///     println!("{} {}", document.name(id), object.class.name);
/// }
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn from_bytes(bytes: &[u8]) -> std::result::Result<Document<'_>, ReadError> {
    let reader = Reader {
        input: stdx::Reader::new(bytes),
        strings: vec![Some(""), None],
        types: FileTypes::default(),
        objects: Objects::new(),
        values_left: bytes.len().saturating_mul(64).saturating_add(1 << 20),
    };
    match reader.file() {
        Ok(document) => Ok(document),
        Err(failure) => Err(ReadError {
            dump: dump::around(bytes, failure.position),
            message: failure.message,
            offset: failure.position,
            place: failure.place,
        }),
    }
}

/// Why the bytes of a tag file could not be read, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadError {
    pub message: String,
    /// Position in the file.
    pub offset: usize,
    /// `None`: not in an object.
    pub place: Option<Place>,
    /// Hex dump around `offset`.
    dump: String,
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{}", self.message)?;
        if let Some(place) = &self.place {
            writeln!(f, "  in {place}")?;
        }
        writeln!(f, "  at {:#x}", self.offset)?;
        f.write_str(&self.dump)
    }
}

impl std::error::Error for ReadError {}

struct Reader<'a> {
    input: stdx::Reader<'a>,
    /// All strings so far. Later ones refer to them.
    strings: Vec<Option<&'a str>>,
    types: FileTypes,
    /// By number
    objects: Objects<'a, usize>,
    /// How many values structs can still have. An array of empty structs has no bytes for them, so a small file could
    /// need all memory.
    values_left: usize,
}

impl<'a> Reader<'a> {
    fn file(mut self) -> Result<Document<'a>> {
        if self.input.take(MAGIC.len()) != Ok(&MAGIC) {
            return error_at(0, "not a tag file (hkt)");
        }
        let mut object_count = 0_usize;
        loop {
            let position = self.input.position();
            match self.integer()? {
                tag::FILE_INFO => {
                    let format = self.integer()?;
                    if format != FORMAT {
                        let message = format!("format {format} is not supported, only {FORMAT}");
                        return error_at(position, message);
                    }
                }
                tag::CLASS => self.class()?,
                tag::NUMBERED_OBJECT => {
                    object_count = object_count.saturating_add(1);
                    self.object(object_count)?;
                }
                tag::END => break,
                other => return error_at(position, format!("unknown item {other}")),
            }
        }
        let position = self.input.position();
        self.objects
            .finish()
            .or_else(|message| error_at(position, message))
    }

    fn class(&mut self) -> Result<()> {
        let position = self.input.position();
        let name = self.name()?;
        let version = self.integer()?;
        let parent = match self.len()?.checked_sub(1) {
            Some(index) => match self.types.get(index) {
                Some(parent) => Some(parent.class.name),
                None => return error_at(position, format!("the parent of `{name}` is missing")),
            },
            None => None,
        };
        let new = self.types.new_type(name, version, parent);
        let mut new = new.or_else(|message| error_at(position, message))?;
        for _ in 0..self.len()? {
            let position = self.input.position();
            let name = self.name()?;
            let number = self.len()?;
            let shape = match number & (ARRAY | TUPLE) {
                0 => TagShape::One,
                ARRAY => TagShape::Array,
                TUPLE => match u32::try_from(self.integer()?) {
                    Ok(len) => TagShape::Tuple(len),
                    Err(_) => return error_at(position, "the tuple is too long"),
                },
                _ => return error_at(position, format!("unknown type {number}")),
            };
            let Some(kind) = TagKind::of_number(number & !(ARRAY | TUPLE)) else {
                return error_at(position, format!("unknown type {number}"));
            };
            let class = match kind {
                TagKind::Ref | TagKind::Struct => self.string()?,
                _ => None,
            };
            let added = new.add(name, kind, shape, class);
            added.or_else(|message| error_at(position, message))?;
        }
        self.types.push(new);
        Ok(())
    }

    fn object(&mut self, number: usize) -> Result<()> {
        let position = self.input.position();
        let index = self.len()?.checked_sub(1);
        let Some(file_type) = index.and_then(|index| self.types.get(index)).cloned() else {
            return error_at(position, "the class of the object is missing");
        };
        let class = file_type.class;
        let name = object_name(number);
        let fields = match self.structs(&file_type, class, 1, false, 0) {
            Ok(mut structs) => structs.pop().unwrap_or_default(),
            Err(mut failure) => {
                let place = failure.place.get_or_insert_default();
                place.object = name.to_string();
                place.class = class.name;
                return Err(failure);
            }
        };
        let object = Object { class, fields };
        let defined = self.objects.define(number, name, object);
        defined.or_else(|message| error_at(position, message))
    }

    /// The first byte has the sign and 6 bits, and all others 7 bits. The highest bit: there are more.
    fn integer(&mut self) -> Result<i64> {
        let position = self.input.position();
        let first = self.byte()?;
        let mut number = u64::from(first >> 1 & 0x3f);
        let mut byte = first;
        let mut shift = 6_u32;
        while byte & 0x80 != 0 {
            byte = self.byte()?;
            let bits = u64::from(byte & 0x7f);
            let shifted = bits.checked_shl(shift).unwrap_or_default();
            if shifted.checked_shr(shift) != Some(bits) {
                return error_at(position, "the number has more than 64 bits");
            }
            number |= shifted;
            shift = shift.saturating_add(7);
        }
        let signed = match first & 1 {
            0 => i64::try_from(number).ok(),
            _ => 0_i64.checked_sub_unsigned(number),
        };
        match signed {
            Some(number) => Ok(number),
            None => error_at(position, "the number has more than 64 bits"),
        }
    }

    fn len(&mut self) -> Result<usize> {
        let position = self.input.position();
        let number = self.integer()?;
        match usize::try_from(number) {
            Ok(len) => Ok(len),
            Err(_) => error_at(position, format!("{number} is no length or index")),
        }
    }

    fn byte(&mut self) -> Result<u8> {
        let position = self.input.position();
        self.input.u8().or_else(|error| too_short(position, error))
    }

    fn take(&mut self, count: usize, size: usize) -> Result<&'a [u8]> {
        let position = self.input.position();
        let bytes = self.input.take_items(count, size);
        bytes.or_else(|error| too_short(position, error))
    }

    /// A new string with its length, or the index of an old one as a negative number
    fn string(&mut self) -> Result<Option<&'a str>> {
        let position = self.input.position();
        let number = self.integer()?;
        let Some(len) = usize::try_from(number).ok().filter(|len| *len != 0) else {
            let index = usize::try_from(number.unsigned_abs()).ok();
            let string = index.and_then(|index| self.strings.get(index));
            return match string {
                Some(string) => Ok(*string),
                None => error_at(position, format!("there is no string {number}")),
            };
        };
        match str::from_utf8(self.take(len, 1)?) {
            Ok(string) => {
                self.strings.push(Some(string));
                Ok(Some(string))
            }
            Err(_) => error_at(position, "the string is not UTF-8"),
        }
    }

    fn name(&mut self) -> Result<&'a str> {
        let position = self.input.position();
        match self.string()? {
            Some(name) => Ok(name),
            None => error_at(position, "the name is null"),
        }
    }

    /// The fields of structs. An array has all values of the first member, and then those of the next one.
    ///
    /// `is_array`: `false` for an object, and the structs in it.
    fn structs(
        &mut self,
        file_type: &FileType,
        class: &'static Class,
        count: usize,
        is_array: bool,
        depth: usize,
    ) -> Result<Vec<Box<[Value<'a>]>>> {
        let position = self.input.position();
        if depth > MAX_DEPTH {
            return error_at(position, "structs are nested too deeply");
        }
        let zeros = zeros(class);
        let size = zeros.iter().map(size).fold(1, usize::saturating_add);
        match self.values_left.checked_sub(size.saturating_mul(count)) {
            Some(left) => self.values_left = left,
            None => return error_at(position, format!("{count} structs are too many")),
        }
        let mut structs = vec![zeros; count];
        let members = &file_type.members;
        let used = self.take(members.len().div_ceil(8), 1)?;
        for (index, member) in members.iter().enumerate() {
            let (byte, bit) = (index.div_euclid(8), index.rem_euclid(8));
            let is_used = used.get(byte).is_some_and(|byte| byte >> bit & 1 == 1);
            if is_used {
                let read = self.member(member, &mut structs, is_array, depth);
                read.map_err(|failure| failure.in_field(member.field.name))?;
            }
        }
        Ok(structs)
    }

    /// Reads one member of all structs.
    fn member(
        &mut self,
        member: &Member,
        structs: &mut [Box<[Value<'a>]>],
        is_array: bool,
        depth: usize,
    ) -> Result<()> {
        let set = |fields: &mut Box<[Value<'a>]>, value| {
            if let Some(field) = fields.get_mut(member.index) {
                *field = value;
            }
        };
        if member.shape == TagShape::One {
            let values = self.values(member, structs.len(), is_array, depth)?;
            for (fields, value) in structs.iter_mut().zip(values) {
                set(fields, value);
            }
            return Ok(());
        }
        for fields in structs {
            let count = match member.shape {
                TagShape::Tuple(len) => to_usize(len),
                _ => self.len()?,
            };
            // The largest arrays, e.g. those of animations
            let is_raw = matches!(member.field.kind, Kind::U8 | Kind::Char);
            let value = match is_raw {
                true => Value::Pod(Cow::Borrowed(self.take(count, 1)?)),
                false => list(member.field, self.values(member, count, true, depth)?),
            };
            set(fields, value);
        }
        Ok(())
    }

    fn values(
        &mut self,
        member: &Member,
        count: usize,
        is_array: bool,
        depth: usize,
    ) -> Result<Vec<Value<'a>>> {
        let position = self.input.position();
        let field = member.field;
        // Each value has at least one byte, but not each struct.
        if count > self.input.rest().len() && member.kind != TagKind::Struct {
            return too_short(position, TooShort);
        }
        let mut values = Vec::new();
        match member.kind {
            TagKind::Void => return error_at(position, "a void member cannot have a value"),
            TagKind::Byte => {
                for byte in self.take(count, 1)? {
                    let value = integer(field.kind, (*byte).into());
                    values.push(value.or_else(|message| error_at(position, message))?);
                }
            }
            TagKind::Int => {
                // The size of the integers. It does not matter for the bytes.
                if is_array && !matches!(self.integer()?, 4 | 8) {
                    return error_at(position, "integers must have 4 or 8 bytes");
                }
                values.reserve_exact(count);
                for _ in 0..count {
                    let position = self.input.position();
                    let value = integer(field.kind, self.integer()?);
                    values.push(value.or_else(|message| error_at(position, message))?);
                }
            }
            TagKind::Real => {
                let (reals, _) = self.take(count, 4)?.as_chunks();
                values.extend(
                    reals
                        .iter()
                        .map(|bytes| real(field.kind, f32::from_le_bytes(*bytes))),
                );
            }
            TagKind::Vec4 | TagKind::Vec8 | TagKind::Vec12 | TagKind::Vec16 => {
                let size = member.kind.reals().unwrap_or_default().saturating_mul(4);
                let used = match member.kind == TagKind::Vec4 && is_array {
                    true => match self.integer()? {
                        3 => 12,
                        4 => 16,
                        _ => return error_at(position, "vectors must have 3 or 4 reals"),
                    },
                    false => size,
                };
                let vectors = self.take(count, used)?.chunks_exact(used);
                values.extend(vectors.map(|vector| {
                    Value::Pod(match used == size {
                        true => Cow::Borrowed(vector),
                        false => {
                            let mut vector = vector.to_vec();
                            vector.resize(size, 0);
                            Cow::Owned(vector)
                        }
                    })
                }));
            }
            TagKind::Ref => {
                for _ in 0..count {
                    let number = self.len()?;
                    let target = (number != 0).then(|| (number, object_name(number)));
                    values.push(self.objects.pointer(field, target));
                }
            }
            TagKind::String => {
                for _ in 0..count {
                    values.push(Value::String(self.string()?.map(Cow::Borrowed)));
                }
            }
            TagKind::Struct => {
                let name = member.class.unwrap_or_default();
                let file_type = self.types.find(name).cloned();
                let (Some(file_type), Some(class)) = (file_type, field.class) else {
                    return error_at(position, format!("the file has no class `{name}`"));
                };
                let depth = depth.saturating_add(1);
                let structs = self.structs(&file_type, class, count, is_array, depth)?;
                values.extend(structs.into_iter().map(Value::Struct));
            }
        }
        Ok(values)
    }
}

/// How many [`Value`]s a value needs.
fn size(value: &Value<'_>) -> usize {
    let all = |values: &[Value<'_>]| values.iter().map(size).fold(1, usize::saturating_add);
    match value {
        Value::Struct(fields) => all(fields),
        Value::Array(values) => all(values),
        Value::Pod(bytes) => bytes
            .len()
            .div_ceil(size_of::<Value<'_>>())
            .saturating_add(1),
        _ => 1,
    }
}

fn object_name<'a>(number: usize) -> Name<'a> {
    Name::Number(saturate_u32(number))
}

fn too_short<T>(position: usize, _: TooShort) -> Result<T> {
    error_at(position, TooShort::MESSAGE)
}
