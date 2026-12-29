//! [`Document`] -> the objects of a tag file
use crate::types::{Member, TagKind, TagShape, classes_to_define, members};
use core::fmt;
use havok_document::{
    Document, IdMaps, ObjId, Place, Value, ValueError, half_to_f32, pod,
    schema::{Class, HK2010, Kind},
};
use std::{collections::HashMap, rc::Rc};
use stdx::num::{saturate_u32, to_usize};

/// Why a tag file could not be written, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteError {
    pub kind: ErrorKind,
    /// `None`: not in an object.
    pub place: Option<Place>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ErrorKind {
    /// The document has the classes of a version that is not in tag files.
    OtherSchema {
        schema: &'static str,
    },
    Value(ValueError),
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OtherSchema { schema } => write!(
                f,
                "tag files can only have the classes of {}, not {schema}",
                HK2010.name
            ),
            Self::Value(error) => error.fmt(f),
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

impl From<ValueError> for WriteError {
    fn from(error: ValueError) -> Self {
        ErrorKind::Value(error).into()
    }
}

type Result<T, E = WriteError> = std::result::Result<T, E>;

/// A value, without the types that a tag file does not have
#[derive(Debug, Clone, PartialEq)]
pub enum Data<'d> {
    /// Also of [`TagKind::Byte`]
    Int(i64),
    Real(f32),
    /// Little endian reals
    Vector(&'d [u8]),
    /// Index in [`File::numbers`]. `None`: null pointer
    Ref(Option<usize>),
    /// `None`: null
    String(Option<&'d str>),
    /// Values of all members. `None`: it is zero, and left out.
    Struct(Vec<Option<Self>>),
    /// Of an array or tuple
    List(Vec<Self>),
}

/// The members of each used class
#[derive(Debug, Default)]
pub struct AllMembers {
    of: HashMap<&'static Class, Rc<[Member]>>,
    with_ignored: bool,
}

impl AllMembers {
    pub fn get(&mut self, class: &'static Class) -> Rc<[Member]> {
        let new = || members(class, self.with_ignored).into();
        Rc::clone(self.of.entry(class).or_insert_with(new))
    }

    /// Of the struct in `member`
    pub fn of_struct(&mut self, member: &Member) -> Rc<[Member]> {
        match member.field.class {
            Some(class) => self.get(class),
            None => Rc::from([]),
        }
    }
}

/// The content of a tag file. The number of an object is its position, from 1.
pub struct File<'d> {
    /// Definitions, in their order
    pub classes: Vec<&'static Class>,
    pub objects: Vec<(&'static Class, Vec<Option<Data<'d>>>)>,
    /// Numbers of the objects that a [`Data::Ref`] has
    pub numbers: Vec<u32>,
    pub members: AllMembers,
}

impl File<'_> {
    /// 0: null pointer
    pub fn number(&self, target: Option<usize>) -> u32 {
        let number = target.and_then(|target| self.numbers.get(target));
        number.copied().unwrap_or_default()
    }
}

#[derive(Clone, Copy)]
enum Source<'d, 'a> {
    Object(ObjId),
    /// Element of an array whose elements are objects in tag files
    Struct(&'static Class, &'d [Value<'a>]),
}

struct Converter<'d, 'a> {
    document: &'d Document<'a>,
    ids: &'d IdMaps,
    order: Order,
    members: AllMembers,
    sources: Vec<Source<'d, 'a>>,
    by_id: HashMap<ObjId, usize>,
    /// Targets of the current object
    targets: Vec<usize>,
}

/// Which target of an object comes first in a file. The others follow after all that the first one reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    /// XML of hkxcmd
    FirstTarget,
    /// Bytes of hkxcmd
    LastTarget,
}

/// Takes the objects that the root reaches.
pub fn convert<'d>(
    document: &'d Document<'_>,
    ids: &'d IdMaps,
    order: Order,
    with_ignored: bool,
) -> Result<File<'d>> {
    if document.schema.file_version != HK2010.file_version {
        let schema = document.schema.name;
        return Err(ErrorKind::OtherSchema { schema }.into());
    }
    let mut converter = Converter {
        document,
        ids,
        order,
        members: AllMembers {
            with_ignored,
            ..AllMembers::default()
        },
        sources: Vec::new(),
        by_id: HashMap::new(),
        targets: Vec::new(),
    };
    let mut objects = Vec::new();
    let mut numbers: Vec<u32> = Vec::new();
    let mut stack = Vec::new();
    if let Some(root) = document.root() {
        stack.push(converter.target(root));
    }
    while let Some(index) = stack.pop() {
        numbers.resize(converter.sources.len(), 0);
        match numbers.get_mut(index) {
            Some(number @ 0) => *number = saturate_u32(objects.len()).saturating_add(1),
            _ => continue,
        }
        let Some(source) = converter.sources.get(index).copied() else {
            continue;
        };
        let (class, fields) = converter.object(source)?;
        let targets = &mut converter.targets;
        match order {
            Order::FirstTarget => stack.extend(targets.drain(..).rev()),
            Order::LastTarget => {
                targets.clear();
                push_targets_by_member(&[&fields], &mut stack);
            }
        }
        objects.push((class, fields));
    }
    numbers.resize(converter.sources.len(), 0);
    Ok(File {
        classes: classes_to_define(objects.iter().map(|(class, _)| *class), with_ignored),
        objects,
        numbers,
        members: converter.members,
    })
}

impl<'d, 'a> Converter<'d, 'a> {
    /// Index of an object in `sources`
    fn target(&mut self, id: ObjId) -> usize {
        let index = self.sources.len();
        let index = *self.by_id.entry(id).or_insert(index);
        if index == self.sources.len() {
            self.sources.push(Source::Object(id));
        }
        index
    }

    fn object(
        &mut self,
        source: Source<'d, 'a>,
    ) -> Result<(&'static Class, Vec<Option<Data<'d>>>)> {
        match source {
            Source::Struct(class, fields) => Ok((class, self.fields(class, fields)?)),
            Source::Object(id) => {
                let Some(object) = self.document.get(id) else {
                    let name = self.document.name(id).to_string();
                    return Err(ValueError::MissingObject { name }.into());
                };
                match self.fields(object.class, &object.fields) {
                    Ok(fields) => Ok((object.class, fields)),
                    Err(mut error) => {
                        let place = error.place.get_or_insert_default();
                        place.object = self.document.name(id).to_string();
                        place.class = object.class.name;
                        Err(error)
                    }
                }
            }
        }
    }

    fn fields(
        &mut self,
        class: &'static Class,
        values: &'d [Value<'a>],
    ) -> Result<Vec<Option<Data<'d>>>> {
        let (expected, actual) = (class.fields.len(), values.len());
        if expected != actual {
            return Err(ValueError::WrongLength { expected, actual }.into());
        }
        let members = self.members.get(class);
        let mut fields = Vec::with_capacity(members.len());
        for (member, value) in members.iter().zip(values) {
            match self.field(member, value) {
                Ok(data) => fields.push(data),
                Err(mut error) => {
                    let place = error.place.get_or_insert_default();
                    place.enter_field(member.field.name);
                    return Err(error);
                }
            }
        }
        Ok(fields)
    }

    /// `None`: it is left out.
    fn field(&mut self, member: &Member, value: &'d Value<'a>) -> Result<Option<Data<'d>>> {
        if member.kind == TagKind::Void {
            return Ok(None);
        }
        let list = match member.shape {
            TagShape::One => {
                let data = self.element(member, value)?;
                return Ok((!is_zero(&data)).then_some(data));
            }
            TagShape::Array | TagShape::Tuple(_) => self.list(member, value)?,
        };
        if let TagShape::Tuple(len) = member.shape {
            let (expected, actual) = (to_usize(len), list.len());
            if expected != actual {
                return Err(ValueError::WrongLength { expected, actual }.into());
            }
        }
        // hkxcmd leaves out zeros in tuples only in XML.
        let is_left_out = match member.shape {
            TagShape::Tuple(_) => self.order == Order::FirstTarget && list.iter().all(is_zero),
            _ => list.is_empty(),
        };
        Ok((!is_left_out).then_some(Data::List(list)))
    }

    fn list(&mut self, member: &Member, value: &'d Value<'a>) -> Result<Vec<Data<'d>>> {
        let kind = member.field.kind;
        match (value, pod(kind)) {
            (Value::Array(values), _) => {
                let mut list = Vec::with_capacity(values.len());
                for (index, value) in values.iter().enumerate() {
                    match self.element(member, value) {
                        Ok(data) => list.push(data),
                        Err(mut error) => {
                            error.place.get_or_insert_default().enter_index(index);
                            return Err(error);
                        }
                    }
                }
                Ok(list)
            }
            (Value::Pod(bytes), Some(pod)) => {
                let elements = bytes.chunks_exact(pod.size);
                let elements = elements.map(|element| match member.kind.reals() {
                    Some(_) => Some(Data::Vector(element)),
                    None => number(&Value::from_pod(kind, element)),
                });
                elements
                    .collect::<Option<_>>()
                    .ok_or_else(|| wrong_type(kind, value))
            }
            _ => Err(wrong_type(kind, value)),
        }
    }

    fn element(&mut self, member: &Member, value: &'d Value<'a>) -> Result<Data<'d>> {
        let kind = member.field.kind;
        Ok(match (kind, value) {
            (Kind::Struct, Value::Struct(fields)) => match (member.kind, member.field.class) {
                (TagKind::Ref, Some(class)) => {
                    let index = self.sources.len();
                    self.sources.push(Source::Struct(class, fields));
                    self.targets.push(index);
                    Data::Ref(Some(index))
                }
                (_, Some(class)) => Data::Struct(self.fields(class, fields)?),
                (_, None) => return Err(wrong_type(kind, value)),
            },
            (Kind::Pointer, Value::Pointer(target))
            // The class of an `hkVariant` is not in tag files.
            | (Kind::Variant, Value::Variant { object: target, .. }) => {
                Data::Ref(target.map(|target| {
                    let index = self.target(target);
                    self.targets.push(index);
                    index
                }))
            }
            (Kind::String, Value::String(text)) => Data::String(text.as_deref()),
            (_, Value::Pod(bytes))
                if pod(kind).is_some_and(|pod| pod.size == bytes.len())
                    && member.kind.reals().is_some() =>
            {
                Data::Vector(bytes)
            }
            (_, Value::EventId(_) | Value::VariableId(_)) => {
                let value = self.ids.resolve(kind, value)?;
                number(&value).ok_or_else(|| wrong_type(kind, &value))?
            }
            _ => match (number(value), member.kind) {
                (Some(data @ Data::Int(_)), TagKind::Int | TagKind::Byte)
                | (Some(data @ Data::Real(_)), TagKind::Real) => data,
                _ => return Err(wrong_type(kind, value)),
            },
        })
    }
}

/// The targets in the order of the bytes: those of the first member of all structs of an array, and so on.
fn push_targets_by_member(structs: &[&[Option<Data<'_>>]], targets: &mut Vec<usize>) {
    let len = structs.iter().map(|fields| fields.len()).max();
    for index in 0..len.unwrap_or_default() {
        let values = structs
            .iter()
            .filter_map(|fields| fields.get(index).and_then(Option::as_ref));
        let mut inner: Vec<&[_]> = Vec::new();
        for value in values {
            match value {
                Data::Ref(target) => targets.extend(target),
                Data::Struct(fields) => inner.push(fields),
                Data::List(list) => {
                    let mut structs: Vec<&[_]> = Vec::new();
                    for value in list {
                        match value {
                            Data::Ref(target) => targets.extend(target),
                            Data::Struct(fields) => structs.push(fields),
                            _ => {}
                        }
                    }
                    push_targets_by_member(&structs, targets);
                }
                _ => {}
            }
        }
        push_targets_by_member(&inner, targets);
    }
}

/// Vectors and structs are written even if they are zero.
const fn is_zero(value: &Data<'_>) -> bool {
    match value {
        Data::Int(0) | Data::Ref(None) | Data::String(None) => true,
        Data::Real(real) => real.abs().to_bits() == 0,
        _ => false,
    }
}

/// hkxcmd only has integers of 32 bits with a sign. Those with more bits are written as they are, though it
/// cannot read them.
fn number<'d>(value: &Value<'_>) -> Option<Data<'d>> {
    let signed = |bits: u32| i64::from(bits.cast_signed());
    Some(Data::Int(match *value {
        Value::F32(real) => return Some(Data::Real(real)),
        Value::Half(half) => return Some(Data::Real(half_to_f32(half))),
        Value::Bool(value) => value.into(),
        Value::Char(value) => value.into(),
        Value::I8(value) => value.into(),
        Value::I16(value) => value.into(),
        Value::I32(value) => value.into(),
        Value::U32(value) => signed(value),
        Value::Ulong(value) => match u32::try_from(value) {
            Ok(value) => signed(value),
            Err(_) => value.cast_signed(),
        },
        _ => value.bits()?.cast_signed(),
    }))
}

fn wrong_type(expected: Kind, value: &Value<'_>) -> WriteError {
    ValueError::WrongType {
        expected,
        actual: value.type_name(),
    }
    .into()
}
