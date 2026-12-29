//! Tag XML -> [`Document`]
use crate::{
    objects::{MAX_DEPTH, Objects, integer, list, real, zeros},
    types::{FileType, FileTypes, Member, TagKind, TagShape},
};
use havok_document::{Document, Name, Object, Value, XmlError, schema::Class};
use std::borrow::Cow;
use stdx::{
    failure::{Result, error_at},
    num::to_usize,
    xml::scan::Scanner,
};

const ROOT: &str = "hktagfile";
/// What null pointers in arrays have
const NULL_ID: &str = "#0000";

/// Is this tag XML, and not the XML of an hkx file?
#[must_use]
pub fn is_tag_xml(text: &str) -> bool {
    let mut scanner = Scanner::new(text);
    let _ = scanner.skip_space();
    if scanner.rest().starts_with("<?") {
        scanner.seek("?>");
        scanner.advance(2);
        let _ = scanner.skip_space();
    }
    scanner.is_start(ROOT)
}

/// Reads tag XML (`<hktagfile>`). The document borrows strings from `text`.
///
/// # Errors
/// The XML is broken, or has other classes than those of Skyrim. The error shows the field and the line.
///
/// # Example
/// ```no_run
/// let xml = std::fs::read_to_string("defaultmale_tag.xml")?;
/// let document = hkt::from_xml(&xml)?;
/// for (id, object) in document.objects() {
///     println!("{} {}", document.name(id), object.class.name);
/// }
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn from_xml(text: &str) -> std::result::Result<Document<'_>, XmlError> {
    let reader = Reader {
        scanner: Scanner::new(text),
        types: FileTypes::default(),
        objects: Objects::new(),
    };
    reader
        .file()
        .map_err(|failure| XmlError::new(failure, text))
}

struct Reader<'a> {
    scanner: Scanner<'a>,
    types: FileTypes,
    /// By ID, e.g. `#0001`
    objects: Objects<'a, Cow<'a, str>>,
}

impl<'a> Reader<'a> {
    fn file(mut self) -> Result<Document<'a>> {
        if !self.scanner.seek("<hktagfile") {
            return self.scanner.error("there is no `<hktagfile>`");
        }
        let root = self.scanner.start(ROOT)?;
        let start = root.position;
        let (version, position) = root.required("version")?;
        if version != "1" {
            return error_at(
                position,
                format!("version {version} is not supported, only 1"),
            );
        }
        loop {
            self.scanner.skip_space()?;
            if self.scanner.is_start("class") {
                self.class()?;
            } else if self.scanner.is_start("object") {
                self.object()?;
            } else if self.scanner.is_end(ROOT) {
                break;
            } else {
                return self
                    .scanner
                    .error("expected `<class>`, `<object>` or `</hktagfile>`");
            }
        }
        self.objects
            .finish()
            .or_else(|message| error_at(start, message))
    }

    fn class(&mut self) -> Result<()> {
        let tag = self.scanner.start("class")?;
        let (name, position) = tag.required("name")?;
        let version = match tag.attribute("version") {
            Some((version, position)) => number(&version, position)?,
            None => 0,
        };
        let parent = tag.attribute("parent").map(|(parent, _)| parent);
        let new = self.types.new_type(&name, version, parent.as_deref());
        let mut new = new.or_else(|message| error_at(position, message))?;
        if !tag.is_empty {
            loop {
                self.scanner.skip_space()?;
                if self.scanner.is_end("class") {
                    self.scanner.end("class")?;
                    break;
                }
                self.class_member(&mut new)?;
            }
        }
        self.types.push(new);
        Ok(())
    }

    fn class_member(&mut self, new: &mut FileType) -> Result<()> {
        let tag = self.scanner.start("member")?;
        if !tag.is_empty {
            self.scanner.end("member")?;
        }
        let (name, position) = tag.required("name")?;
        let (kind, kind_position) = tag.required("type")?;
        let Some(kind) = TagKind::of_name(&kind) else {
            return error_at(kind_position, format!("unknown type `{kind}`"));
        };
        let is_array = tag.attribute("array").is_some_and(|(is, _)| is == "true");
        let shape = match tag.attribute("count") {
            _ if is_array => TagShape::Array,
            Some((count, position)) => match count.parse() {
                Ok(count) => TagShape::Tuple(count),
                Err(_) => return error_at(position, format!("`{count}` is no length")),
            },
            None => TagShape::One,
        };
        let class = tag.attribute("class").map(|(class, _)| class);
        new.add(&name, kind, shape, class.as_deref())
            .or_else(|message| error_at(position, message))
    }

    fn object(&mut self) -> Result<()> {
        let tag = self.scanner.start("object")?;
        let (id, id_position) = tag.required("id")?;
        let (class_name, position) = tag.required("type")?;
        let Some(file_type) = self.types.find(&class_name).cloned() else {
            return error_at(position, format!("the file has no class `{class_name}`"));
        };
        let class = file_type.class;
        let fields = match tag.is_empty {
            true => Ok(zeros(class)),
            false => self.fields(&file_type, class, "object", 0),
        };
        let fields = fields.map_err(|mut failure| {
            let place = failure.place.get_or_insert_default();
            place.object = id.to_string();
            place.class = class.name;
            failure
        })?;
        let object = Object { class, fields };
        let defined = self.objects.define(id.clone(), Name::Text(id), object);
        defined.or_else(|message| error_at(id_position, message))
    }

    /// Up to `</end>`, which is passed
    fn fields(
        &mut self,
        file_type: &FileType,
        class: &'static Class,
        end: &str,
        depth: usize,
    ) -> Result<Box<[Value<'a>]>> {
        if depth > MAX_DEPTH {
            return self.scanner.error("structs are nested too deeply");
        }
        let mut fields = zeros(class);
        loop {
            self.scanner.skip_space()?;
            if self.scanner.is_end(end) {
                self.scanner.end(end)?;
                return Ok(fields);
            }
            let tag_name = self.tag_name();
            if tag_name.is_empty() {
                return self
                    .scanner
                    .error(format!("expected a value or `</{end}>`"));
            }
            let tag = self.scanner.start(tag_name)?;
            let (name, position) = tag.required("name")?;
            let members = &file_type.members;
            let member = members.iter().find(|member| member.field.name == name);
            let Some(member) = member else {
                let class = file_type.class.name;
                return error_at(position, format!("`{class}` has no member `{name}`"));
            };
            let expected = match member.shape {
                TagShape::One => member.kind.name(),
                TagShape::Array => "array",
                TagShape::Tuple(_) => "tuple",
            };
            if tag_name != expected {
                return error_at(
                    tag.position,
                    format!("expected `<{expected}>` for `{name}`"),
                );
            }
            let value = match member.shape {
                TagShape::One => self.element(member, tag.is_empty, depth),
                TagShape::Array | TagShape::Tuple(_) => {
                    let (size, position) = tag.required("size")?;
                    let size = usize::try_from(number(&size, position)?).unwrap_or(usize::MAX);
                    match member.shape {
                        TagShape::Tuple(len) if to_usize(len) != size => {
                            error_at(position, format!("the size must be {len}"))
                        }
                        _ => self.list(member, size, tag_name, tag.is_empty, depth),
                    }
                }
            };
            let value = value.map_err(|failure| failure.in_field(member.field.name))?;
            if let Some(field) = fields.get_mut(member.index) {
                *field = value;
            }
        }
    }

    /// Of the next start tag
    fn tag_name(&self) -> &'a str {
        let name = self.scanner.rest().strip_prefix('<').unwrap_or_default();
        let end = name.find(|char: char| !char.is_ascii_alphanumeric());
        name.get(..end.unwrap_or_default()).unwrap_or_default()
    }

    /// The elements up to `</end>`, which is passed
    fn list(
        &mut self,
        member: &Member,
        size: usize,
        end: &str,
        is_empty: bool,
        depth: usize,
    ) -> Result<Value<'a>> {
        let mut values = Vec::new();
        let position = self.scanner.position();
        loop {
            if !is_empty {
                self.scanner.skip_space()?;
            }
            if is_empty || self.scanner.is_end(end) {
                break;
            }
            let value = self.list_element(member, depth);
            values.push(value.map_err(|failure| failure.in_index(values.len()))?);
        }
        if !is_empty {
            self.scanner.end(end)?;
        }
        match values.len() == size {
            true => Ok(list(member.field, values)),
            false => {
                let count = values.len();
                error_at(
                    position,
                    format!("the size is {size}, but there are {count} elements"),
                )
            }
        }
    }

    fn list_element(&mut self, member: &Member, depth: usize) -> Result<Value<'a>> {
        match member.kind {
            TagKind::Void | TagKind::Byte | TagKind::Int | TagKind::Real => {
                self.word(member, "a number")
            }
            TagKind::String if self.scanner.is_start("null") => {
                if !self.scanner.start("null")?.is_empty {
                    self.scanner.end("null")?;
                }
                Ok(Value::String(None))
            }
            _ => {
                let tag = self.scanner.start(member.kind.name())?;
                self.element(member, tag.is_empty, depth)
            }
        }
    }

    /// The content of an element, and its end tag
    fn element(&mut self, member: &Member, is_empty: bool, depth: usize) -> Result<Value<'a>> {
        let position = self.scanner.position();
        let field = member.field;
        let name = member.kind.name();
        match member.kind {
            TagKind::String => {
                let text = match is_empty {
                    true => Cow::Borrowed(""),
                    false => self.scanner.string()?,
                };
                if !is_empty {
                    self.scanner.end(name)?;
                }
                return Ok(Value::String(Some(text)));
            }
            TagKind::Struct => {
                let class_name = member.class.unwrap_or_default();
                let file_type = self.types.find(class_name).cloned();
                let (Some(file_type), Some(class)) = (file_type, field.class) else {
                    return error_at(position, format!("the file has no class `{class_name}`"));
                };
                return Ok(Value::Struct(match is_empty {
                    true => zeros(class),
                    false => self.fields(&file_type, class, name, depth.saturating_add(1))?,
                }));
            }
            _ => {}
        }
        if is_empty {
            return error_at(position, format!("`<{name}>` has no value"));
        }
        let value = match member.kind.reals() {
            Some(reals) => {
                let mut bytes = Vec::with_capacity(reals.saturating_mul(4));
                for _ in 0..reals {
                    bytes.extend_from_slice(&self.real()?.to_le_bytes());
                }
                Value::Pod(Cow::Owned(bytes))
            }
            None => self.word(member, "a value")?,
        };
        self.scanner.end(name)?;
        Ok(value)
    }

    /// A number or an ID
    fn word(&mut self, member: &Member, expected: &str) -> Result<Value<'a>> {
        self.scanner.skip_space()?;
        let position = self.scanner.position();
        let kind = member.field.kind;
        match member.kind {
            TagKind::Real => Ok(real(kind, self.real()?)),
            TagKind::Byte | TagKind::Int => {
                let number = number(self.scanner.word(b""), position)?;
                integer(kind, number).or_else(|message| error_at(position, message))
            }
            TagKind::Ref => {
                let id = self.scanner.word(b"");
                if id.is_empty() {
                    return error_at(position, "expected the ID of an object");
                }
                let id = (id != NULL_ID).then_some(Cow::Borrowed(id));
                let target = id.map(|id| (id.clone(), Name::Text(id)));
                Ok(self.objects.pointer(member.field, target))
            }
            _ => error_at(position, format!("expected {expected}")),
        }
    }

    /// The bits (`x3f800000`) or a decimal number
    fn real(&mut self) -> Result<f32> {
        self.scanner.skip_space()?;
        let position = self.scanner.position();
        let word = self.scanner.word(b"");
        let real = match word.strip_prefix('x') {
            Some(bits) if bits.len() == 8 => u32::from_str_radix(bits, 16).ok().map(f32::from_bits),
            Some(_) => None,
            None => word.parse().ok(),
        };
        match real {
            Some(real) => Ok(real),
            None => error_at(position, format!("expected a real, but got `{word}`")),
        }
    }
}

fn number(text: &str, position: usize) -> Result<i64> {
    match text.parse() {
        Ok(number) => Ok(number),
        Err(_) => error_at(position, format!("expected an integer, but got `{text}`")),
    }
}
