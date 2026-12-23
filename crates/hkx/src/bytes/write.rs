//! [`Document`] -> hkx bytes
use super::{
    header::{Endian, Header},
    ids::IdMaps,
    read::swap,
};
use crate::{
    document::{Document, ObjId},
    place::Place,
    value::{Value, pod},
};
use core::fmt;
use hkx_schema::{Class, Field, Kind, PointerSize, Shape};
use std::collections::HashMap;
use stdx::num::to_usize;

/// Writes an hkx file with the pointer size and endian of `header`.
///
/// The objects are written in document order. See [`Document::sort_for_bytes`].
///
/// # Errors
/// - A pointer to a missing object, an unknown event or variable name, or a value of the wrong type.
/// - `header` is one of another Havok version, or has 32bit pointers and the version has no such files.
///
/// # Example
/// XML -> 64bit hkx
/// ```no_run
/// use hkx::{IdMaps, read_xml, schema::PointerSize, write_bytes};
///
/// let xml = std::fs::read_to_string("defaultmale.xml")?;
/// let mut document = read_xml(&xml)?;
/// document.sort_for_bytes();
/// let header = document.header_for(PointerSize::Eight);
/// // The names of events and variables, for patches that have `$eventID[name]$`
/// let ids = IdMaps::of(&document);
/// std::fs::write("defaultmale.hkx", write_bytes(&document, &header, &ids)?)?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn write_bytes(
    document: &Document<'_>,
    header: &Header,
    ids: &IdMaps,
) -> Result<Vec<u8>, WriteError> {
    let schema = document.schema;
    if i32::try_from(header.file_version) != Ok(schema.file_version) {
        return Err(ErrorKind::OtherVersion {
            schema: schema.name,
            file_version: header.file_version,
        }
        .into());
    }
    if header.pointer_size == PointerSize::Four && !schema.has_x86 {
        let schema = schema.name;
        return Err(ErrorKind::No32Bit { schema }.into());
    }
    let mut writer = Writer {
        out: Vec::new(),
        header,
        ids,
        data: 0,
        next: 0,
        local: Vec::new(),
        global: Vec::new(),
    };
    writer.file(document)
}

/// Why an hkx file could not be written, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteError {
    pub kind: ErrorKind,
    /// `None`: not in an object.
    pub place: Option<Place>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ErrorKind {
    TooLarge,
    MissingObject {
        name: String,
    },
    UnknownEvent {
        name: String,
    },
    UnknownVariable {
        name: String,
    },
    OutOfRange {
        index: usize,
        kind: Kind,
    },
    WrongType {
        expected: Kind,
        actual: &'static str,
    },
    WrongLength {
        expected: usize,
        actual: usize,
    },
    NullInString,
    /// The header is not one for the classes of the document.
    OtherVersion {
        schema: &'static str,
        file_version: u32,
    },
    No32Bit {
        schema: &'static str,
    },
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => f.write_str("the data is too large for the hkx format"),
            Self::MissingObject { name } => write!(f, "the object `{name}` does not exist"),
            Self::UnknownEvent { name } => write!(f, "there is no event `{name}`"),
            Self::UnknownVariable { name } => write!(f, "there is no variable `{name}`"),
            Self::OutOfRange { index, kind } => {
                write!(
                    f,
                    "the event or variable has index {index}, which does not fit in {kind}"
                )
            }
            Self::WrongType { expected, actual } => {
                write!(f, "expected {expected}, but got {actual}")
            }
            Self::WrongLength { expected, actual } => {
                write!(
                    f,
                    "expected {expected} bytes, elements or fields, but got {actual}"
                )
            }
            Self::NullInString => f.write_str("the string has a null byte in it"),
            Self::OtherVersion {
                schema,
                file_version,
            } => {
                write!(
                    f,
                    "the objects are of {schema}, but the header has file version {file_version}"
                )
            }
            Self::No32Bit { schema } => {
                write!(f, "{schema} has no 32bit files: write a 64bit file instead")
            }
        }
    }
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.kind)?;
        match &self.place {
            Some(place) => write!(f, "\n  in {place}"),
            None => Ok(()),
        }
    }
}

impl std::error::Error for WriteError {}

impl From<ErrorKind> for WriteError {
    fn from(kind: ErrorKind) -> Self {
        Self { kind, place: None }
    }
}

type Result<T, E = WriteError> = std::result::Result<T, E>;

struct Writer<'d> {
    out: Vec<u8>,
    header: &'d Header,
    ids: &'d IdMaps,
    /// Start of the data section.
    data: usize,
    /// Where the next array or string goes. It is after the object, or after the array of structs, that
    /// is being written.
    next: usize,
    /// Fixup table, ready to be written.
    local: Vec<u8>,
    /// Position of a pointer, target
    global: Vec<(u32, ObjId)>,
}

const fn add(a: usize, b: usize) -> Result<usize, ErrorKind> {
    match a.checked_add(b) {
        Some(sum) => Ok(sum),
        None => Err(ErrorKind::TooLarge),
    }
}

const fn mul(a: usize, b: usize) -> Result<usize, ErrorKind> {
    match a.checked_mul(b) {
        Some(product) => Ok(product),
        None => Err(ErrorKind::TooLarge),
    }
}

const fn align(offset: usize, to: usize) -> Result<usize, ErrorKind> {
    match offset.checked_next_multiple_of(to) {
        Some(aligned) => Ok(aligned),
        None => Err(ErrorKind::TooLarge),
    }
}

fn to_u32(n: usize) -> Result<u32, ErrorKind> {
    match u32::try_from(n) {
        Ok(n) => Ok(n),
        Err(_) => Err(ErrorKind::TooLarge),
    }
}

impl Writer<'_> {
    fn file(&mut self, document: &Document<'_>) -> Result<Vec<u8>> {
        let Some(()) = self.header.write(&mut self.out) else {
            return Err(ErrorKind::TooLarge.into());
        };
        let section_headers = self.out.len();
        let class_names = add(section_headers, mul(self.header.section_header_size(), 3)?)?;
        self.out.resize(class_names, 0);
        let name_offsets = self.class_names(document, class_names)?;

        self.data = self.out.len();
        self.next = self.data;
        let (positions, virtual_) = self.objects(document, &name_offsets)?;

        let end = align(self.next.max(self.out.len()), 16)?;
        self.out.resize(end, 0);
        let local = self.data_offset(self.out.len())?;
        let table = std::mem::take(&mut self.local);
        self.fixup_table(&table)?;
        let global = self.data_offset(self.out.len())?;
        let table = self.global_fixups(document, &positions)?;
        self.fixup_table(&table)?;
        let virtual_start = self.data_offset(self.out.len())?;
        self.fixup_table(&virtual_)?;
        let exports = self.data_offset(self.out.len())?;

        let data = to_u32(self.data)?;
        let names_start = to_u32(class_names)?;
        let names_size = self.data.saturating_sub(class_names);
        let names_size = to_u32(names_size)?;
        let sections: [(&[u8], [u32; 7]); 3] = [
            (b"__classnames__", {
                let mut numbers = [names_size; 7];
                numbers[0] = names_start;
                numbers
            }),
            (b"__types__", [data, 0, 0, 0, 0, 0, 0]),
            (
                b"__data__",
                [
                    data,
                    local,
                    global,
                    virtual_start,
                    exports,
                    exports,
                    exports,
                ],
            ),
        ];
        let mut offset = section_headers;
        for (tag, numbers) in sections {
            self.section_header(offset, tag, numbers)?;
            offset = add(offset, self.header.section_header_size())?;
        }
        Ok(std::mem::take(&mut self.out))
    }

    fn section_header(&mut self, start: usize, tag: &[u8], numbers: [u32; 7]) -> Result<()> {
        self.put(start, tag)?;
        self.put(add(start, 19)?, &[0xff])?;
        let mut offset = add(start, 20)?;
        for number in numbers {
            self.put_u32(offset, number)?;
            offset = add(offset, 4)?;
        }
        if self.header.is_hk2014() {
            self.put(offset, &[0xff; 16])?;
        }
        Ok(())
    }

    /// Writes the class names. Returns the position of each, from the start of the section.
    fn class_names(
        &mut self,
        document: &Document<'_>,
        section: usize,
    ) -> Result<HashMap<&'static str, u32>> {
        // The original SDK always writes the classes of its reflection.
        let (class, member) = match self.header.is_hk2014() {
            true => (0x33D4_2383, 0xB0EF_A719),
            false => (0x7558_5EF6, 0x5C7E_A4C2),
        };
        for (signature, name) in [
            (class, "hkClass"),
            (member, "hkClassMember"),
            (0x8A36_09CF, "hkClassEnum"),
            (0xCE6F_8A6C, "hkClassEnumItem"),
        ] {
            self.class_name(signature, name);
        }

        let mut offsets = HashMap::new();
        for (_, object) in document.objects() {
            let Class {
                name, signature, ..
            } = object.class;
            if !offsets.contains_key(name) {
                let start = self.class_name(*signature, name);
                offsets.insert(*name, to_u32(start.saturating_sub(section))?);
            }
        }
        let end = align(self.out.len(), 16)?;
        self.out.resize(end, 0xff);
        Ok(offsets)
    }

    /// Returns the position of the name.
    fn class_name(&mut self, signature: u32, name: &str) -> usize {
        let signature = self.u32(signature);
        self.out.extend_from_slice(&signature);
        self.out.push(b'\t');
        let start = self.out.len();
        self.out.extend_from_slice(name.as_bytes());
        self.out.push(0);
        start
    }

    /// Returns the positions by `ObjId`, and the virtual fixups.
    fn objects(
        &mut self,
        document: &Document<'_>,
        name_offsets: &HashMap<&'static str, u32>,
    ) -> Result<(Vec<Option<u32>>, Vec<u8>)> {
        let mut positions = vec![None; document.slot_count()];
        let mut virtual_ = Vec::new();
        for (id, object) in document.objects() {
            let class = object.class;
            let start = align(self.next, 16)?;
            let position = self.data_offset(start)?;
            if let Some(slot) = positions.get_mut(id.index()) {
                *slot = Some(position);
            }
            let name = name_offsets.get(class.name).copied().unwrap_or_default();
            for number in [position, self.header.class_name_section, name] {
                virtual_.extend_from_slice(&self.u32(number));
            }

            let size = to_usize(class.size.get(self.header.pointer_size));
            self.next = align(add(start, size)?, 16)?;
            if let Err(mut error) = self.fields(class, &object.fields, start) {
                let place = error.place.get_or_insert_default();
                place.object = document.name(id).to_string();
                place.class = class.name;
                return Err(error);
            }
            self.next = align(self.next, 16)?;
        }
        Ok((positions, virtual_))
    }

    fn global_fixups(&self, document: &Document<'_>, positions: &[Option<u32>]) -> Result<Vec<u8>> {
        let mut table = Vec::new();
        for (source, target) in &self.global {
            let Some(position) = positions.get(target.index()).copied().flatten() else {
                let name = document.name(*target).to_string();
                return Err(ErrorKind::MissingObject { name }.into());
            };
            for number in [*source, self.header.data_section, position] {
                table.extend_from_slice(&self.u32(number));
            }
        }
        Ok(table)
    }

    fn fixup_table(&mut self, table: &[u8]) -> Result<()> {
        self.out.extend_from_slice(table);
        let end = align(self.out.len(), 16)?;
        self.out.resize(end, 0xff);
        Ok(())
    }

    fn fields(&mut self, class: &'static Class, values: &[Value<'_>], start: usize) -> Result<()> {
        if class.fields.len() != values.len() {
            return Err(ErrorKind::WrongLength {
                expected: class.fields.len(),
                actual: values.len(),
            }
            .into());
        }
        // The padding is zero.
        self.reserve(add(
            start,
            to_usize(class.size.get(self.header.pointer_size)),
        )?);

        for (field, value) in class.fields.iter().zip(values) {
            let offset = add(start, to_usize(field.offset.get(self.header.pointer_size)))?;
            // What the first field points to follows the elements of an array without padding, as in
            // hkxcmd. e.g. `hkRootLevelContainer.namedVariants[0].name`
            let has_data = field.kind == Kind::String || field.shape != Shape::One;
            if has_data && offset != start {
                self.next = align(self.next, 16)?;
            }
            if let Err(mut error) = self.field(field, value, offset) {
                error.place.get_or_insert_default().enter_field(field.name);
                return Err(error);
            }
        }
        Ok(())
    }

    fn field(&mut self, field: &'static Field, value: &Value<'_>, offset: usize) -> Result<()> {
        match field.shape {
            Shape::One => self.element(field, value, offset, StringEnd::Align16),
            Shape::Fixed(len) => {
                let (expected, actual) = (to_usize(len), self.len(field, value)?);
                if expected != actual {
                    return Err(ErrorKind::WrongLength { expected, actual }.into());
                }
                self.elements(field, value, offset)
            }
            Shape::Array | Shape::SimpleArray => {
                let len = self.len(field, value)?;
                let number = to_u32(len)?;
                let len_offset = add(offset, self.pointer_bytes())?;
                self.put_u32(len_offset, number)?;
                if field.shape == Shape::Array {
                    const OWNED: u32 = 1 << 31;
                    if number >= OWNED {
                        return Err(ErrorKind::TooLarge.into());
                    }
                    self.put_u32(add(len_offset, 4)?, number | OWNED)?;
                }
                if len == 0 {
                    return Ok(());
                }
                let first = self.next;
                self.local_fixup(offset, first)?;
                self.pointed_elements(field, value, first, len)
            }
            Shape::RelArray => {
                let len = self.len(field, value)?;
                let Ok(number) = u16::try_from(len) else {
                    return Err(ErrorKind::TooLarge.into());
                };
                self.put_u16(offset, number)?;
                if len == 0 {
                    return Ok(());
                }
                let first = align(self.next, 16)?;
                let Ok(distance) = u16::try_from(first.saturating_sub(offset)) else {
                    return Err(ErrorKind::TooLarge.into());
                };
                self.put_u16(add(offset, 2)?, distance)?;
                self.pointed_elements(field, value, first, len)
            }
        }
    }

    /// Number of elements of an array.
    fn len(&self, field: &Field, value: &Value<'_>) -> Result<usize, ErrorKind> {
        match value {
            Value::Array(values) => Ok(values.len()),
            Value::Pod(bytes) => {
                let size = to_usize(field.size.get(self.header.pointer_size));
                match (bytes.len().checked_div(size), bytes.len().checked_rem(size)) {
                    (Some(len), Some(0)) => Ok(len),
                    _ => Err(ErrorKind::WrongLength {
                        expected: size,
                        actual: bytes.len(),
                    }),
                }
            }
            value => Err(ErrorKind::WrongType {
                expected: field.kind,
                actual: value.type_name(),
            }),
        }
    }

    /// Writes elements after the object. What they point to goes after the last element.
    fn pointed_elements(
        &mut self,
        field: &'static Field,
        value: &Value<'_>,
        first: usize,
        len: usize,
    ) -> Result<()> {
        let size = to_usize(field.size.get(self.header.pointer_size));
        self.next = add(first, mul(size, len)?)?;
        self.reserve(self.next);
        self.elements(field, value, first)?;
        self.next = align(self.next, 16)?;
        Ok(())
    }

    fn elements(&mut self, field: &'static Field, value: &Value<'_>, first: usize) -> Result<()> {
        let Value::Array(values) = value else {
            return self.pod(field.kind, value, first);
        };
        let size = to_usize(field.size.get(self.header.pointer_size));
        let mut offset = first;
        for (index, value) in values.iter().enumerate() {
            if let Err(mut error) = self.element(field, value, offset, StringEnd::Align2) {
                error.place.get_or_insert_default().enter_index(index);
                return Err(error);
            }
            offset = add(offset, size)?;
        }
        Ok(())
    }

    fn element(
        &mut self,
        field: &'static Field,
        value: &Value<'_>,
        offset: usize,
        string_end: StringEnd,
    ) -> Result<()> {
        match (field.kind, value) {
            (Kind::Ulong, Value::Ulong(n)) => match self.header.pointer_size {
                PointerSize::Eight => self.put_u64(offset, *n),
                PointerSize::Four => match u32::try_from(*n) {
                    Ok(n) => self.put_u32(offset, n),
                    Err(_) => Err(ErrorKind::TooLarge.into()),
                },
            },
            (Kind::Pointer, Value::Pointer(target)) => self.pointer(*target, offset),
            (Kind::Variant, Value::Variant { object, class }) => {
                self.pointer(*object, offset)?;
                self.pointer(*class, add(offset, self.pointer_bytes())?)
            }
            (Kind::String, Value::String(None)) => Ok(()),
            (Kind::String, Value::String(Some(text))) => self.string(text, offset, string_end),
            (Kind::Struct, Value::Struct(values)) => match field.class {
                Some(class) => {
                    self.fields(class, values, offset)?;
                    self.next = align(self.next, 16)?;
                    Ok(())
                }
                None => Err(wrong_type(field.kind, value)),
            },
            (kind, Value::EventId(name)) => match self.ids.events.get(name) {
                Some(index) => self.index(kind, value, index, offset),
                None => Err(ErrorKind::UnknownEvent {
                    name: name.to_string(),
                }
                .into()),
            },
            (kind, Value::VariableId(name)) => match self.ids.variables.get(name) {
                Some(index) => self.index(kind, value, index, offset),
                None => Err(ErrorKind::UnknownVariable {
                    name: name.to_string(),
                }
                .into()),
            },
            (kind, value) => {
                if let Value::Pod(bytes) = value
                    && let Some(pod) = pod(kind)
                    && pod.size != bytes.len()
                {
                    return Err(ErrorKind::WrongLength {
                        expected: pod.size,
                        actual: bytes.len(),
                    }
                    .into());
                }
                self.pod(kind, value, offset)
            }
        }
    }

    /// The index of an event or variable, in an integer field.
    fn index(&mut self, kind: Kind, value: &Value<'_>, index: usize, offset: usize) -> Result<()> {
        let bits = u64::try_from(index).unwrap_or(u64::MAX);
        let Some(integer) = Value::from_bits(kind, bits) else {
            return Err(wrong_type(kind, value));
        };
        // A signed type must not turn it into a negative number.
        let fits = match integer {
            Value::I8(n) => u64::try_from(n) == Ok(bits),
            Value::I16(n) => u64::try_from(n) == Ok(bits),
            Value::I32(n) => u64::try_from(n) == Ok(bits),
            Value::I64(n) => u64::try_from(n) == Ok(bits),
            _ => integer.bits() == Some(bits),
        };
        match fits {
            true => self.pod(kind, &integer, offset),
            false => Err(ErrorKind::OutOfRange { index, kind }.into()),
        }
    }

    /// Numbers and math types: one, or a whole array as [`Value::Pod`].
    fn pod(&mut self, kind: Kind, value: &Value<'_>, offset: usize) -> Result<()> {
        let Some(pod) = pod(kind) else {
            return Err(wrong_type(kind, value));
        };
        let bits = match (kind, value) {
            (_, Value::Pod(bytes)) => {
                return match self.header.endian {
                    Endian::Little => self.put(offset, bytes),
                    Endian::Big => self.put(offset, &swap(bytes, pod.number)),
                };
            }
            (Kind::Bool, Value::Bool(v)) => u64::from(*v),
            (Kind::Char, Value::Char(v)) => u64::from(*v),
            (Kind::F32, Value::F32(v)) => u64::from(v.to_bits()),
            (Kind::Half, Value::Half(v)) => u64::from(*v),
            (Kind::I8, Value::I8(_))
            | (Kind::U8, Value::U8(_))
            | (Kind::I16, Value::I16(_))
            | (Kind::U16, Value::U16(_))
            | (Kind::I32, Value::I32(_))
            | (Kind::U32, Value::U32(_))
            | (Kind::I64, Value::I64(_))
            | (Kind::U64, Value::U64(_)) => value.bits().unwrap_or_default(),
            _ => return Err(wrong_type(kind, value)),
        };
        // The low bytes. Fixed lengths are faster to copy than a slice.
        let [a, b, c, d, ..] = bits.to_le_bytes();
        match pod.size {
            1 => self.put_array(offset, [a]),
            2 => self.put_u16(offset, u16::from_le_bytes([a, b])),
            4 => self.put_u32(offset, u32::from_le_bytes([a, b, c, d])),
            _ => self.put_u64(offset, bits),
        }
    }

    fn pointer(&mut self, target: Option<ObjId>, offset: usize) -> Result<()> {
        if let Some(target) = target {
            let source = self.data_offset(offset)?;
            self.global.push((source, target));
        }
        Ok(())
    }

    fn string(&mut self, text: &str, offset: usize, end: StringEnd) -> Result<()> {
        if text.contains('\0') {
            return Err(ErrorKind::NullInString.into());
        }
        let start = self.next;
        self.local_fixup(offset, start)?;
        self.put(start, text.as_bytes())?;
        let null = add(start, text.len())?;
        self.put(null, &[0])?;
        self.next = align(
            add(null, 1)?,
            match end {
                StringEnd::Align2 => 2,
                StringEnd::Align16 => 16,
            },
        )?;
        Ok(())
    }

    fn local_fixup(&mut self, source: usize, target: usize) -> Result<()> {
        for offset in [source, target] {
            let number = self.data_offset(offset)?;
            let number = self.u32(number);
            self.local.extend_from_slice(&number);
        }
        Ok(())
    }

    const fn pointer_bytes(&self) -> usize {
        match self.header.pointer_size {
            PointerSize::Four => 4,
            PointerSize::Eight => 8,
        }
    }

    /// Position from the start of the data section.
    fn data_offset(&self, offset: usize) -> Result<u32, ErrorKind> {
        match offset.checked_sub(self.data) {
            Some(offset) => to_u32(offset),
            None => Err(ErrorKind::TooLarge),
        }
    }

    fn reserve(&mut self, end: usize) {
        if self.out.len() < end {
            self.out.resize(end, 0);
        }
    }

    #[inline]
    fn put_array<const N: usize>(&mut self, offset: usize, bytes: [u8; N]) -> Result<()> {
        // Usually `fields` has reserved it.
        let target = self.out.get_mut(offset..).and_then(<[u8]>::first_chunk_mut);
        match target {
            Some(target) => {
                *target = bytes;
                Ok(())
            }
            None => self.put(offset, &bytes),
        }
    }

    fn put(&mut self, offset: usize, bytes: &[u8]) -> Result<()> {
        let end = add(offset, bytes.len())?;
        self.reserve(end);
        match self.out.get_mut(offset..end) {
            Some(target) => {
                target.copy_from_slice(bytes);
                Ok(())
            }
            None => Err(ErrorKind::TooLarge.into()),
        }
    }

    fn put_u16(&mut self, offset: usize, n: u16) -> Result<()> {
        let bytes = match self.header.endian {
            Endian::Little => n.to_le_bytes(),
            Endian::Big => n.to_be_bytes(),
        };
        self.put_array(offset, bytes)
    }

    fn put_u32(&mut self, offset: usize, n: u32) -> Result<()> {
        let bytes = self.u32(n);
        self.put_array(offset, bytes)
    }

    fn put_u64(&mut self, offset: usize, n: u64) -> Result<()> {
        let bytes = match self.header.endian {
            Endian::Little => n.to_le_bytes(),
            Endian::Big => n.to_be_bytes(),
        };
        self.put_array(offset, bytes)
    }

    const fn u32(&self, n: u32) -> [u8; 4] {
        match self.header.endian {
            Endian::Little => n.to_le_bytes(),
            Endian::Big => n.to_be_bytes(),
        }
    }
}

/// Padding after a string.
#[derive(Debug, Clone, Copy)]
enum StringEnd {
    /// Element of an array of strings.
    Align2,
    /// A single field.
    Align16,
}

fn wrong_type(expected: Kind, value: &Value<'_>) -> WriteError {
    ErrorKind::WrongType {
        expected,
        actual: value.type_name(),
    }
    .into()
}
