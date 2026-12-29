//! hkx bytes -> [`Document`]
use super::{
    header::{Endian, Header, Section},
    input::{Input, add, mul},
};
use core::fmt;
use havok_document::{Document, Name, ObjId, Object, Value, pod};
use hkx_schema::{Class, Field, Kind, PointerSize, Schema, Shape};
use std::{borrow::Cow, collections::HashMap};
use stdx::{dump, num::to_usize, place::Place};

/// Reads an hkx file. The document borrows strings and arrays from `bytes`.
///
/// # Errors
/// The file is broken, is not hkx, or has an unknown class. The error shows the field and the bytes.
///
/// # Example
/// ```no_run
/// let bytes = std::fs::read("defaultmale.hkx")?;
/// let document = hkx::from_bytes(&bytes)?;
/// for (id, object) in document.objects() {
///     println!("{} {}", document.name(id), object.class.name);
/// }
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn from_bytes(bytes: &[u8]) -> Result<Document<'_>, ReadError> {
    from_bytes_with_header(bytes).map(|(document, _)| document)
}

/// Same as [`from_bytes`], but also returns the header, to write the file with the same pointer size and endian.
///
/// # Errors
/// Same as [`from_bytes`].
///
/// # Example
/// ```no_run
/// use hkx::{IdMaps, Value};
///
/// let bytes = std::fs::read("defaultmale.hkx")?;
/// let (mut document, header) = hkx::from_bytes_with_header(&bytes)?;
/// let id = document.ids_by_name()["#0002"];
/// if let Some(name) = document.get_mut(id).and_then(|object| object.get_mut("name")) {
///     *name = Value::String(Some("New name".into()));
/// }
/// let bytes = hkx::to_bytes(&document, &header, &IdMaps::of(&document))?;
/// std::fs::write("new.hkx", bytes)?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn from_bytes_with_header(bytes: &[u8]) -> Result<(Document<'_>, Header), ReadError> {
    match read(bytes) {
        Ok(read) => Ok(read),
        Err(error) => Err(ReadError {
            dump: dump::around(bytes, error.offset),
            kind: error.kind,
            offset: error.offset,
            place: error.place,
        }),
    }
}

/// Why an hkx file could not be read, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadError {
    pub kind: ErrorKind,
    /// Position in the file.
    pub offset: usize,
    /// `None`: before the objects.
    pub place: Option<Place>,
    /// Hex dump around `offset`.
    dump: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ErrorKind {
    UnexpectedEof { need: usize },
    OffsetOverflow,
    NotHkx { magic: [u8; 8] },
    TagFile,
    UnsupportedPointerSize { size: u8 },
    InvalidEndian { value: u8 },
    UnsupportedVersion { file_version: u32 },
    No32Bit { schema: &'static str },
    MissingSection { index: u32, count: u32 },
    UnknownClass { name: String },
    MisalignedFixup { source: u32 },
    StringWithoutEnd,
    StringNotUtf8,
    InvalidBool { value: u8 },
    InvalidArray { capacity_and_flags: u32 },
    ArrayWithoutData { len: u32 },
    UnknownElementType { len: u32 },
    TooDeep,
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedEof { need } => {
                write!(
                    f,
                    "unexpected end of the data: {need} more bytes are needed here"
                )
            }
            Self::OffsetOverflow => f.write_str("an offset or size is too large"),
            Self::NotHkx { magic } => write!(f, "not an hkx file: it starts with {magic:02x?}"),
            Self::TagFile => f.write_str("this is a tag file (hkt), and not an hkx file"),
            Self::UnsupportedPointerSize { size } => {
                write!(f, "expected a pointer size of 4 or 8, but got {size}")
            }
            Self::InvalidEndian { value } => {
                write!(
                    f,
                    "expected 0 (big endian) or 1 (little endian), but got {value}"
                )
            }
            Self::UnsupportedVersion { file_version } => {
                write!(
                    f,
                    "file version {file_version} is not supported, {}",
                    crate::SupportedVersions
                )
            }
            Self::No32Bit { schema } => {
                write!(
                    f,
                    "{schema} has no 32bit files: expected a pointer size of 8"
                )
            }
            Self::MissingSection { index, count } => {
                write!(
                    f,
                    "section {index} is used, but the file has {count} sections"
                )
            }
            Self::UnknownClass { name } => write!(f, "unknown class `{name}`"),
            Self::MisalignedFixup { source } => {
                write!(f, "a pointer at data offset {source:#x} is not aligned")
            }
            Self::StringWithoutEnd => f.write_str("the string has no null byte at its end"),
            Self::StringNotUtf8 => f.write_str("the string is not UTF-8"),
            Self::InvalidBool { value } => {
                write!(f, "expected 0 or 1 for hkBool, but got {value}")
            }
            Self::InvalidArray { capacity_and_flags } => write!(
                f,
                "this is not an hkArray: its capacity and flags are {capacity_and_flags:#010x}, but the highest bit must be 1"
            ),
            Self::ArrayWithoutData { len } => {
                write!(f, "the array has {len} elements, but no pointer to them")
            }
            Self::UnknownElementType { len } => {
                write!(f, "the array has {len} elements of an unknown type (void)")
            }
            Self::TooDeep => f.write_str("arrays are nested too deeply"),
        }
    }
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{}", self.kind)?;
        if let Some(place) = &self.place {
            writeln!(f, "  in {place}")?;
        }
        writeln!(f, "  at {:#x}", self.offset)?;
        f.write_str(&self.dump)
    }
}

impl std::error::Error for ReadError {}

/// An error on its way out. Each level adds its step to `place`.
#[derive(Debug)]
struct Failure {
    kind: ErrorKind,
    offset: usize,
    place: Option<Place>,
}

type Result<T, E = Failure> = std::result::Result<T, E>;

fn at<T>(offset: usize, result: Result<T, ErrorKind>) -> Result<T> {
    match result {
        Ok(value) => Ok(value),
        Err(kind) => Err(Failure {
            kind,
            offset,
            place: None,
        }),
    }
}

impl Failure {
    fn in_field(mut self, name: &'static str) -> Self {
        self.place.get_or_insert_default().enter_field(name);
        self
    }

    fn in_index(mut self, index: usize) -> Self {
        self.place.get_or_insert_default().enter_index(index);
        self
    }
}

fn read(bytes: &[u8]) -> Result<(Document<'_>, Header)> {
    let header = match Header::read(bytes) {
        Ok(header) => header,
        Err((offset, kind)) => {
            return Err(Failure {
                kind,
                offset,
                place: None,
            });
        }
    };
    let file_version = header.file_version;
    let schema = match i32::try_from(file_version) {
        Ok(version) => Schema::of_file_version(version),
        Err(_) => None,
    };
    let Some(schema) = schema else {
        return at(12, Err(ErrorKind::UnsupportedVersion { file_version }));
    };
    if header.pointer_size == PointerSize::Four && !schema.has_x86 {
        let schema = schema.name;
        return at(16, Err(ErrorKind::No32Bit { schema }));
    }

    let file = Input::new(bytes, header.endian);
    let names = section(file, &header, header.class_name_section)?;
    let data = section(file, &header, header.data_section)?;

    let mut document = Document::new(schema);
    let objects = objects(file, names.start, data, &mut document)?;
    let mut reader = Reader {
        // Without the fixups, so that no field can be read from them.
        data: Input::new(
            at(data.start, slice(file, data.start, data.local))?,
            file.endian,
        ),
        start: data.start,
        pointer: header.pointer_size,
        local: LocalFixups::read(file, data)?,
        global: global_fixups(file, data, &objects, &mut document)?,
        depth: 0,
    };

    for (offset, id, class) in objects {
        match reader.fields(class, to_usize(offset)) {
            Ok(fields) => document.define(id, Object { class, fields }),
            Err(mut failure) => {
                let place = failure.place.get_or_insert_default();
                place.object = document.name(id).to_string();
                place.class = class.name;
                return Err(failure);
            }
        }
    }
    Ok((document, header))
}

fn slice(file: Input<'_>, start: usize, end: usize) -> Result<&[u8], ErrorKind> {
    match end.checked_sub(start) {
        Some(len) => file.slice(start, len),
        None => Err(ErrorKind::OffsetOverflow),
    }
}

fn section(file: Input<'_>, header: &Header, index: u32) -> Result<Section> {
    let count = header.section_count;
    if index >= count {
        return at(20, Err(ErrorKind::MissingSection { index, count }));
    }
    let offset = match mul(to_usize(index), header.section_header_size()) {
        Ok(offset) => at(header.size(), add(header.size(), offset))?,
        Err(kind) => return at(header.size(), Err(kind)),
    };
    at(offset, Section::read(file, offset))
}

/// Calls `on_entry` for each entry of a fixup table. An entry is `N` numbers.
///
/// The rest of a table is filled with `0xff`.
fn for_each_fixup<const N: usize>(
    file: Input<'_>,
    start: usize,
    end: usize,
    mut on_entry: impl FnMut([u32; N]) -> Result<(), ErrorKind>,
) -> Result<()> {
    let table = Input::new(at(start, slice(file, start, end))?, file.endian);
    let size = at(start, mul(N, 4))?;
    let mut offset = 0;
    while let Ok(next) = add(offset, size)
        && next <= table.len()
    {
        let mut entry = [0; N];
        for (index, number) in entry.iter_mut().enumerate() {
            *number = at(
                start,
                table.u32(at(start, add(offset, at(start, mul(index, 4))?))?),
            )?;
        }
        if entry.first() == Some(&u32::MAX) {
            break;
        }
        let position = at(start, add(start, offset))?;
        at(position, on_entry(entry))?;
        offset = next;
    }
    Ok(())
}

/// Offset in the data, id and class of an object.
type ObjectStart = (u32, ObjId, &'static Class);

/// Reads the virtual fixups: start and class of each object.
fn objects(
    file: Input<'_>,
    names: usize,
    data: Section,
    document: &mut Document<'_>,
) -> Result<Vec<ObjectStart>> {
    let mut objects = Vec::new();
    let mut classes: HashMap<u32, &'static Class> = HashMap::new();
    for_each_fixup(
        file,
        data.virtual_,
        data.exports,
        |[offset, _section, name]| {
            let class = match classes.get(&name) {
                Some(class) => *class,
                None => {
                    let class = class(document.schema, file.c_str(add(names, to_usize(name))?)?)?;
                    classes.insert(name, class);
                    class
                }
            };
            // Not `len + 1`: undefined names do not exist yet, so this is the number of the object.
            let number = match u32::try_from(objects.len()) {
                Ok(index) => index.saturating_add(1),
                Err(_) => return Err(ErrorKind::OffsetOverflow),
            };
            objects.push((offset, document.reserve(Name::Number(number)), class));
            Ok(())
        },
    )?;
    Ok(objects)
}

fn class(schema: &'static Schema, name: &str) -> Result<&'static Class, ErrorKind> {
    match schema.find(name) {
        Some(class) => Ok(class),
        None => Err(ErrorKind::UnknownClass {
            name: name.to_owned(),
        }),
    }
}

/// Position of a pointer in the data -> its target. Pointers are 4 byte aligned, so this is a plain table.
#[derive(Debug)]
struct Fixups<T>(Vec<Option<T>>);

type LocalFixups = Fixups<u32>;

impl<T: Copy> Fixups<T> {
    fn new(data: Section) -> Self {
        let len = data.local.saturating_sub(data.start).div_ceil(4);
        Self(vec![None; len])
    }

    fn insert(&mut self, source: u32, target: T) -> Result<(), ErrorKind> {
        if !source.is_multiple_of(4) {
            return Err(ErrorKind::MisalignedFixup { source });
        }
        match self.0.get_mut(to_usize(source.div_euclid(4))) {
            Some(slot) => {
                *slot = Some(target);
                Ok(())
            }
            None => Err(ErrorKind::OffsetOverflow),
        }
    }

    fn get(&self, source: usize) -> Option<T> {
        self.0.get(source.div_euclid(4)).copied().flatten()
    }
}

impl LocalFixups {
    fn read(file: Input<'_>, data: Section) -> Result<Self> {
        let mut fixups = Self::new(data);
        for_each_fixup(file, data.local, data.global, |[source, target]| {
            fixups.insert(source, target)
        })?;
        Ok(fixups)
    }
}

fn global_fixups(
    file: Input<'_>,
    data: Section,
    objects: &[ObjectStart],
    document: &mut Document<'_>,
) -> Result<Fixups<ObjId>> {
    let mut by_offset: HashMap<u32, ObjId> = objects
        .iter()
        .map(|(offset, id, _)| (*offset, *id))
        .collect();
    let mut fixups = Fixups::new(data);
    for_each_fixup(
        file,
        data.global,
        data.virtual_,
        |[source, _section, target]| {
            // A target that is not an object is kept, so that `check` can report it.
            let id = *by_offset
                .entry(target)
                .or_insert_with(|| document.reserve(Name::Unresolved(target)));
            fixups.insert(source, id)
        },
    )?;
    Ok(fixups)
}

/// Reads the objects. All offsets are from the start of the data.
struct Reader<'a> {
    data: Input<'a>,
    /// Start of the data in the file, for errors.
    start: usize,
    pointer: PointerSize,
    local: LocalFixups,
    global: Fixups<ObjId>,
    /// Arrays of structs above the current one.
    depth: u32,
}

impl<'a> Reader<'a> {
    fn at<T>(&self, offset: usize, result: Result<T, ErrorKind>) -> Result<T> {
        at(self.start.saturating_add(offset), result)
    }

    fn fields(&mut self, class: &'static Class, start: usize) -> Result<Box<[Value<'a>]>> {
        let mut values = Vec::with_capacity(class.fields.len());
        for field in class.fields {
            let offset = to_usize(field.offset.get(self.pointer));
            let offset = self.at(start, add(start, offset))?;
            match self.field(field, offset) {
                Ok(value) => values.push(value),
                Err(failure) => return Err(failure.in_field(field.name)),
            }
        }
        Ok(values.into_boxed_slice())
    }

    fn field(&mut self, field: &'static Field, offset: usize) -> Result<Value<'a>> {
        match field.shape {
            Shape::One => self.element(field, offset),
            Shape::Fixed(len) => self.elements(field, offset, len),
            Shape::Array => {
                let (len, capacity_and_flags) = {
                    let len = self.pointer_bytes().and_then(|size| add(offset, size));
                    let len = self.at(offset, len)?;
                    let capacity = self.at(offset, add(len, 4))?;
                    (
                        self.at(len, self.data.u32(len))?,
                        self.at(capacity, self.data.u32(capacity))?,
                    )
                };
                // The owner flag is always set in files. If not, this is something else.
                if capacity_and_flags.leading_ones() == 0 {
                    return self.at(offset, Err(ErrorKind::InvalidArray { capacity_and_flags }));
                }
                self.array(field, offset, len)
            }
            Shape::SimpleArray => {
                let len = self.pointer_bytes().and_then(|size| add(offset, size));
                let len = self.at(offset, len)?;
                let len = self.at(len, self.data.u32(len))?;
                self.array(field, offset, len)
            }
            Shape::RelArray => {
                let len = self.at(offset, self.data.u16(offset))?;
                let distance = self.at(offset, add(offset, 2))?;
                let distance = self.at(distance, self.data.u16(distance))?;
                if len == 0 {
                    return Ok(Value::Array(Vec::new()));
                }
                let first = self.at(offset, add(offset, usize::from(distance)))?;
                self.elements(field, first, u32::from(len))
            }
        }
    }

    #[expect(clippy::unnecessary_wraps, reason = "Is chained with checked math")]
    const fn pointer_bytes(&self) -> Result<usize, ErrorKind> {
        Ok(match self.pointer {
            PointerSize::Four => 4,
            PointerSize::Eight => 8,
        })
    }

    /// `offset`: the pointer to the elements.
    fn array(&mut self, field: &'static Field, offset: usize, len: u32) -> Result<Value<'a>> {
        if len == 0 {
            return Ok(Value::Array(Vec::new()));
        }
        match self.local.get(offset) {
            Some(first) => self.elements(field, to_usize(first), len),
            None => self.at(offset, Err(ErrorKind::ArrayWithoutData { len })),
        }
    }

    fn elements(&mut self, field: &'static Field, first: usize, len: u32) -> Result<Value<'a>> {
        const MAX_DEPTH: u32 = 32;

        let size = to_usize(field.size.get(self.pointer));
        if size == 0 {
            return self.at(first, Err(ErrorKind::UnknownElementType { len }));
        }
        // Checks the length before any allocation of that length.
        let bytes = mul(to_usize(len), size).and_then(|bytes| self.data.slice(first, bytes));
        let bytes = self.at(first, bytes)?;
        if let Some(pod) = pod(field.kind) {
            return Ok(Value::Pod(match self.data.endian {
                Endian::Little => Cow::Borrowed(bytes),
                Endian::Big => Cow::Owned(swap(bytes, pod.number)),
            }));
        }

        self.depth = self.depth.saturating_add(1);
        if self.depth > MAX_DEPTH {
            return self.at(first, Err(ErrorKind::TooDeep));
        }
        let mut elements = Vec::with_capacity(to_usize(len));
        for index in 0..to_usize(len) {
            let offset = mul(index, size).and_then(|distance| add(first, distance));
            match self
                .at(first, offset)
                .and_then(|offset| self.element(field, offset))
            {
                Ok(value) => elements.push(value),
                Err(failure) => return Err(failure.in_index(index)),
            }
        }
        self.depth = self.depth.saturating_sub(1);
        Ok(Value::Array(elements))
    }

    fn element(&mut self, field: &'static Field, offset: usize) -> Result<Value<'a>> {
        let data = self.data;
        let integer = match field.kind {
            Kind::Bool => {
                return match self.at(offset, data.u8(offset))? {
                    0 => Ok(Value::Bool(false)),
                    1 => Ok(Value::Bool(true)),
                    value => self.at(offset, Err(ErrorKind::InvalidBool { value })),
                };
            }
            Kind::Char => return Ok(Value::Char(self.at(offset, data.u8(offset))?)),
            Kind::F32 => {
                let bits = self.at(offset, data.u32(offset))?;
                return Ok(Value::F32(f32::from_bits(bits)));
            }
            Kind::Half => return Ok(Value::Half(self.at(offset, data.u16(offset))?)),
            Kind::Pointer => return Ok(Value::Pointer(self.global.get(offset))),
            Kind::String => return self.string(offset),
            Kind::Variant => {
                let class = self.pointer_bytes().and_then(|size| add(offset, size));
                return Ok(Value::Variant {
                    object: self.global.get(offset),
                    class: self.global.get(self.at(offset, class)?),
                });
            }
            Kind::Struct => {
                return match field.class {
                    Some(class) => Ok(Value::Struct(self.fields(class, offset)?)),
                    None => self.at(offset, Err(ErrorKind::UnknownElementType { len: 1 })),
                };
            }
            Kind::I8 | Kind::U8 => data.u8(offset).map(u64::from),
            Kind::I16 | Kind::U16 => data.u16(offset).map(u64::from),
            Kind::I32 | Kind::U32 => data.u32(offset).map(u64::from),
            Kind::I64 | Kind::U64 => data.u64(offset),
            Kind::Ulong => match self.pointer {
                PointerSize::Four => data.u32(offset).map(u64::from),
                PointerSize::Eight => data.u64(offset),
            },
            Kind::Vector4
            | Kind::Quaternion
            | Kind::Matrix3
            | Kind::Rotation
            | Kind::QsTransform
            | Kind::Matrix4
            | Kind::Transform => return self.elements(field, offset, 1),
            Kind::Void => {
                return self.at(offset, Err(ErrorKind::UnknownElementType { len: 1 }));
            }
        };
        match Value::from_bits(field.kind, self.at(offset, integer)?) {
            Some(value) => Ok(value),
            None => self.at(offset, Err(ErrorKind::UnknownElementType { len: 1 })),
        }
    }

    fn string(&self, offset: usize) -> Result<Value<'a>> {
        match self.local.get(offset) {
            Some(text) => {
                let text = to_usize(text);
                Ok(Value::String(Some(Cow::Borrowed(
                    self.at(text, self.data.c_str(text))?,
                ))))
            }
            None => Ok(Value::String(None)),
        }
    }
}

/// Reverses each number.
pub(super) fn swap(bytes: &[u8], number: usize) -> Vec<u8> {
    let mut bytes = bytes.to_vec();
    if number > 1 {
        for number in bytes.chunks_exact_mut(number) {
            number.reverse();
        }
    }
    bytes
}
