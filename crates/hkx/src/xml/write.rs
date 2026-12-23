//! [`Document`] -> XML
use super::{
    NULL_STRING,
    entity::{encode, encode_ascii},
    half_to_f32, math_rows,
};
use crate::{
    WriteError,
    bytes::write::ErrorKind,
    document::{Document, ObjId, Object},
    names::{write_integer, write_names},
    value::{Value, pod},
};
use core::fmt::Write as _;
use hkx_schema::{Class, Field, Kind, Shape};

/// Writes XML. The objects are in document order. See [`Document::sort_for_xml`].
///
/// # Errors
/// A value does not have the type of its field.
///
/// # Example
/// hkx -> XML
/// ```no_run
/// let bytes = std::fs::read("defaultmale.hkx")?;
/// let mut document = hkx::read_bytes(&bytes)?;
/// document.sort_for_xml();
/// std::fs::write("defaultmale.xml", hkx::write_xml(&document)?)?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn write_xml(document: &Document<'_>) -> Result<String, WriteError> {
    write_document(document, false)
}

/// Same as [`write_xml`], but fields that XML usually does not have are written, not only their names.
///
/// [`crate::read_xml`] skips them.
///
/// # Errors
/// A value does not have the type of its field.
pub fn write_xml_with_ignored(document: &Document<'_>) -> Result<String, WriteError> {
    write_document(document, true)
}

fn write_document(document: &Document<'_>, with_ignored: bool) -> Result<String, WriteError> {
    let mut writer = Writer {
        document: Some(document),
        with_ignored,
        out: String::new(),
    };
    let top = match document.root() {
        Some(root) => document.name(root).to_string(),
        None => String::new(),
    };
    writer.line(0, r#"<?xml version="1.0" encoding="ascii"?>"#);
    writer.text(format_args!(
        "<hkpackfile classversion=\"{}\" contentsversion=\"{}\" toplevelobject=\"{top}\">\n\n",
        document.header.file_version,
        document.header.contents_version(),
    ));
    writer.line(1, r#"<hksection name="__data__">"#);
    for (id, object) in document.objects() {
        if let Err(mut error) = writer.object(id, object) {
            let place = error.place.get_or_insert_default();
            place.object = document.name(id).to_string();
            place.class = object.class.name;
            return Err(error);
        }
    }
    writer.out.push('\n');
    writer.line(1, "</hksection>");
    writer.out.push('\n');
    writer.line(0, "</hkpackfile>");
    Ok(writer.out)
}

/// Writes the value of a field, or one element of its array, as it is in XML. Not for structs and arrays.
///
/// A [`Value::Pointer`] has no name without its document, so it is written as `#?`.
#[must_use]
pub fn element_text(field: &Field, value: &Value<'_>) -> Option<String> {
    let mut writer = Writer {
        document: None,
        with_ignored: false,
        out: String::new(),
    };
    writer.element(field, value).ok()?;
    Some(writer.out)
}

struct Writer<'d, 'a> {
    /// `None`: only one value is written.
    document: Option<&'d Document<'a>>,
    with_ignored: bool,
    out: String,
}

impl Writer<'_, '_> {
    fn text(&mut self, text: core::fmt::Arguments<'_>) {
        let _ = self.out.write_fmt(text); // Writing to a `String` cannot fail.
    }

    fn indent(&mut self, depth: usize) {
        for _ in 0..depth {
            self.out.push('\t');
        }
    }

    fn line(&mut self, depth: usize, text: &str) {
        self.indent(depth);
        self.out.push_str(text);
        self.out.push('\n');
    }

    fn object(&mut self, id: ObjId, object: &Object<'_>) -> Result<(), WriteError> {
        const DEPTH: usize = 2;

        let Class {
            name, signature, ..
        } = object.class;
        self.out.push('\n');
        self.indent(DEPTH);
        self.out.push_str("<hkobject name=\"");
        self.name(id);
        self.text(format_args!(
            "\" class=\"{name}\" signature=\"{signature:#x}\">\n"
        ));
        self.fields(object.class, &object.fields, DEPTH.saturating_add(1))?;
        self.line(DEPTH, "</hkobject>");
        Ok(())
    }

    fn fields(
        &mut self,
        class: &'static Class,
        values: &[Value<'_>],
        depth: usize,
    ) -> Result<(), WriteError> {
        for (field, value) in class.fields.iter().zip(values) {
            self.indent(depth);
            if field.ignored && !self.with_ignored {
                self.text(format_args!("<!-- {} SERIALIZE_IGNORED -->\n", field.name));
                continue;
            }
            self.text(format_args!("<hkparam name=\"{}\"", field.name));
            let result = match field.shape {
                Shape::One => {
                    self.out.push('>');
                    self.single(field, value, depth)
                }
                _ => self.array(field, value, depth),
            };
            if let Err(mut error) = result {
                error.place.get_or_insert_default().enter_field(field.name);
                return Err(error);
            }
            self.out.push_str("</hkparam>\n");
        }
        Ok(())
    }

    fn single(&mut self, field: &Field, value: &Value<'_>, depth: usize) -> Result<(), WriteError> {
        if field.kind != Kind::Struct {
            return self.element(field, value);
        }
        self.out.push('\n');
        self.struct_(field, value, depth.saturating_add(1))?;
        self.indent(depth);
        Ok(())
    }

    fn array(&mut self, field: &Field, value: &Value<'_>, depth: usize) -> Result<(), WriteError> {
        const IN_ONE_LINE: usize = 16;

        let decoded: Vec<Value<'_>>;
        let elements = match value {
            Value::Array(elements) => elements,
            Value::Pod(bytes) => {
                let Some(pod) = pod(field.kind) else {
                    return Err(wrong_type(field, value));
                };
                decoded = bytes
                    .chunks_exact(pod.size)
                    .map(|element| Value::from_pod(field.kind, element))
                    .collect();
                &decoded
            }
            value => return Err(wrong_type(field, value)),
        };
        match field.shape {
            Shape::Fixed(_) => self.out.push('>'),
            _ => self.text(format_args!(" numelements=\"{}\">", elements.len())),
        }
        if elements.is_empty() {
            return Ok(());
        }
        if matches!(field.shape, Shape::Fixed(_)) && field.kind != Kind::Struct {
            return self.fixed_array(field, elements);
        }
        self.out.push('\n');

        let inner = depth.saturating_add(1);
        for (index, element) in elements.iter().enumerate() {
            let result = match field.kind {
                Kind::Struct => self.struct_(field, element, inner),
                Kind::String => {
                    self.indent(inner);
                    self.out.push_str("<hkcstring>");
                    let result = self.element(field, element);
                    self.out.push_str("</hkcstring>\n");
                    result
                }
                kind if math_rows(kind).is_some() || kind == Kind::Variant => {
                    self.indent(inner);
                    let result = self.element(field, element);
                    self.out.push('\n');
                    result
                }
                _ => {
                    match index.checked_rem(IN_ONE_LINE) {
                        Some(0) => {
                            if index != 0 {
                                self.out.push('\n');
                            }
                            self.indent(inner);
                        }
                        _ => self.out.push(' '),
                    }
                    let result = self.element(field, element);
                    if index.saturating_add(1) == elements.len() {
                        self.out.push('\n');
                    }
                    result
                }
            };
            if let Err(mut error) = result {
                error.place.get_or_insert_default().enter_index(index);
                return Err(error);
            }
        }
        self.indent(depth);
        Ok(())
    }

    /// Characters are written as a string, other elements in lines without indent.
    fn fixed_array(&mut self, field: &Field, elements: &[Value<'_>]) -> Result<(), WriteError> {
        const IN_ONE_LINE: usize = 50;

        for (index, element) in elements.iter().enumerate() {
            if matches!(element, Value::Char(0)) {
                continue;
            }
            if index != 0 && field.kind != Kind::Char {
                self.out.push(match index.checked_rem(IN_ONE_LINE) {
                    Some(0) => '\n',
                    _ => ' ',
                });
            }
            if let Err(mut error) = self.element(field, element) {
                error.place.get_or_insert_default().enter_index(index);
                return Err(error);
            }
        }
        Ok(())
    }

    fn struct_(
        &mut self,
        field: &Field,
        value: &Value<'_>,
        depth: usize,
    ) -> Result<(), WriteError> {
        let (Some(class), Value::Struct(values)) = (field.class, value) else {
            return Err(wrong_type(field, value));
        };
        self.line(depth, "<hkobject>");
        self.fields(class, values, depth.saturating_add(1))?;
        self.line(depth, "</hkobject>");
        Ok(())
    }

    /// Everything but structs and arrays.
    fn element(&mut self, field: &Field, value: &Value<'_>) -> Result<(), WriteError> {
        if let Some(names) = field.names
            && let Some(bits) = value.bits()
        {
            write_names(&mut self.out, names, value, bits);
            return Ok(());
        }
        match value {
            Value::Bool(v) => self.text(format_args!("{v}")),
            Value::Char(v) => self.out.push(char::from(*v)),
            Value::F32(v) => self.real(*v),
            Value::Half(v) => self.real(half_to_f32(*v)),
            Value::EventId(name) => self.text(format_args!("$eventID[{name}]$")),
            Value::VariableId(name) => self.text(format_args!("$variableID[{name}]$")),
            Value::Pod(bytes) => self.math(field, value, bytes)?,
            Value::String(Some(text)) => {
                match self.document {
                    Some(_) => encode_ascii(text, &mut self.out),
                    None => encode(text, &mut self.out), // for people
                }
            }
            Value::String(None) => self.text(format_args!("&#{};", u32::from(NULL_STRING))),
            Value::Pointer(target) => self.pointer(*target),
            Value::Named(name) => self.out.push_str(name),
            Value::Variant {
                object: None,
                class: None,
            } => {}
            Value::Variant { object, class } => {
                self.pointer(*object);
                self.pointer(*class);
            }
            Value::Array(_) if field.kind == Kind::Void => {}
            Value::Struct(_) | Value::Array(_) => return Err(wrong_type(field, value)),
            integer => write_integer(&mut self.out, integer),
        }
        Ok(())
    }

    /// Not a number has the text that C++ gives it, as in hkxcmd.
    fn real(&mut self, real: f32) {
        // The result of a wrong calculation, e.g. `0.0 / 0.0`
        const INDEFINITE: u32 = 0xffc0_0000;

        if !real.is_nan() {
            self.text(format_args!("{real:.6}"));
        } else if real.to_bits() == INDEFINITE {
            self.out.push_str("-nan(ind)");
        } else if real.is_sign_negative() {
            self.out.push_str("-nan");
        } else {
            self.out.push_str("nan");
        }
    }

    fn name(&mut self, id: ObjId) {
        match self.document {
            Some(document) => self.text(format_args!("{}", document.name(id))),
            None => self.out.push_str("#?"),
        }
    }

    fn pointer(&mut self, target: Option<ObjId>) {
        match target {
            Some(id) => self.name(id),
            None => self.out.push_str("null"),
        }
    }

    /// e.g. `(0.000000 1.000000 0.000000)`
    fn math(&mut self, field: &Field, value: &Value<'_>, bytes: &[u8]) -> Result<(), WriteError> {
        let Some(rows) = math_rows(field.kind) else {
            return Err(wrong_type(field, value));
        };
        let mut memory = bytes.as_chunks::<16>().0.iter();
        for len in rows {
            let Some(row) = memory.next() else {
                return Err(wrong_type(field, value));
            };
            let mut separator = '(';
            for number in row.as_chunks().0.iter().take(*len) {
                self.out.push(separator);
                self.real(f32::from_le_bytes(*number));
                separator = ' ';
            }
            self.out.push(')');
        }
        Ok(())
    }
}

fn wrong_type(field: &Field, value: &Value<'_>) -> WriteError {
    ErrorKind::WrongType {
        expected: field.kind,
        actual: value.type_name(),
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Header, Value, document::Object, read_xml};
    use hkx_schema::HK2010;

    /// The texts are those of hkxcmd.
    #[test]
    fn special_numbers_survive() {
        for (bits, text) in [
            (0x7f80_0000, "inf"),
            (0xff80_0000, "-inf"),
            (0x7fc0_0000, "nan"),
            (0xffc0_0000, "-nan(ind)"),
            (0xffc0_0001, "-nan"),
            (0x8000_0000, "-0.000000"),
            (
                0x7f7f_ffff,
                "340282346638528859811704183484516925440.000000",
            ),
        ] {
            let mut document = Document::new(&HK2010, Header::skyrim_se());
            let mut object = Object::new(HK2010.find("hkbClipGenerator").unwrap());
            *object.get_mut("playbackSpeed").unwrap() = Value::F32(f32::from_bits(bits));
            document.push("#0001", object);
            let xml = write_xml(&document).unwrap();
            assert!(xml.contains(&format!("\"playbackSpeed\">{text}<")), "{xml}");

            let document = read_xml(&xml).unwrap();
            let (_, object) = document.objects().next().unwrap();
            let Some(Value::F32(real)) = object.get("playbackSpeed") else {
                panic!("{object:?}");
            };
            assert_eq!(real.to_bits(), bits, "{text}");
        }
    }
}
