//! [`Document`] -> tag XML
use crate::{
    WriteError,
    convert::{AllMembers, Data, File, Order, convert},
    types::{Member, TagKind, TagShape, own_members},
};
use core::fmt::Write as _;
use havok_document::{Document, IdMaps, schema::Class};
use stdx::xml::entity;

/// Writes tag XML (`<hktagfile>`), as hkxcmd writes it with `-v:TAGXML`.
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
/// let xml = hkt::to_xml(&document, &IdMaps::of(&document), false)?;
/// std::fs::write("defaultmale_tag.xml", xml)?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn to_xml(
    document: &Document<'_>,
    ids: &IdMaps,
    with_ignored: bool,
) -> Result<String, WriteError> {
    let mut file = convert(document, ids, Order::FirstTarget, with_ignored)?;
    let mut writer = Writer {
        out: String::new(),
        members: std::mem::take(&mut file.members),
        file: &file,
    };
    writer.line(0, r#"<?xml version="1.0" encoding="ascii"?>"#);
    writer.line(0, r#"<hktagfile version="1">"#);
    for class in &file.classes {
        writer.class(class, with_ignored);
    }
    writer.out.push('\n');
    for (index, (class, fields)) in file.objects.iter().enumerate() {
        let number = index.saturating_add(1);
        writer.text(format_args!(
            "  <object id=\"#{number:04}\" type=\"{}\">\n",
            class.name
        ));
        let members = writer.members.get(class);
        writer.fields(&members, fields, 2);
        writer.line(1, "</object>");
    }
    writer.line(0, "</hktagfile>");
    Ok(writer.out)
}

struct Writer<'d> {
    out: String,
    file: &'d File<'d>,
    members: AllMembers,
}

impl Writer<'_> {
    fn text(&mut self, text: core::fmt::Arguments<'_>) {
        let _ = self.out.write_fmt(text); // Writing to a `String` cannot fail.
    }

    fn indent(&mut self, depth: usize) {
        for _ in 0..depth {
            self.out.push_str("  ");
        }
    }

    fn line(&mut self, depth: usize, text: &str) {
        self.indent(depth);
        self.out.push_str(text);
        self.out.push('\n');
    }

    fn class(&mut self, class: &'static Class, with_ignored: bool) {
        let name = class.name;
        self.text(format_args!(
            "  <class name=\"{name}\" version=\"{}\"",
            class.version
        ));
        if let Some(parent) = class.parent {
            self.text(format_args!(" parent=\"{}\"", parent.name));
        }
        self.out.push_str(">\n");
        for member in own_members(class, with_ignored) {
            self.text(format_args!(
                "    <member name=\"{}\" type=\"{}\"",
                member.field.name,
                member.kind.name()
            ));
            match member.shape {
                TagShape::One => {}
                TagShape::Array => self.out.push_str(" array=\"true\""),
                TagShape::Tuple(len) => self.text(format_args!(" count=\"{len}\"")),
            }
            if let Some(class) = member.class {
                self.text(format_args!(" class=\"{class}\""));
            }
            self.out.push_str("/>\n");
        }
        self.line(1, "</class>");
    }

    fn fields(&mut self, members: &[Member], fields: &[Option<Data<'_>>], depth: usize) {
        for (member, value) in members.iter().zip(fields) {
            let Some(value) = value else { continue };
            let tag = match member.shape {
                TagShape::One => member.kind.name(),
                TagShape::Array => "array",
                TagShape::Tuple(_) => "tuple",
            };
            self.indent(depth);
            self.text(format_args!("<{tag} name=\"{}\"", member.field.name));
            match value {
                Data::List(list) => {
                    self.text(format_args!(" size=\"{}\">\n", list.len()));
                    self.list(member, list, depth.saturating_add(1));
                    self.indent(depth);
                }
                Data::Struct(fields) => {
                    self.out.push_str(">\n");
                    self.struct_(member, fields, depth.saturating_add(1));
                    self.indent(depth);
                }
                value => {
                    self.out.push('>');
                    self.value(value);
                }
            }
            self.text(format_args!("</{tag}>\n"));
        }
    }

    fn struct_(&mut self, member: &Member, fields: &[Option<Data<'_>>], depth: usize) {
        let members = self.members.of_struct(member);
        self.fields(&members, fields, depth);
    }

    fn list(&mut self, member: &Member, list: &[Data<'_>], depth: usize) {
        let in_one_line = match member.kind {
            TagKind::Byte => 16,
            TagKind::Int | TagKind::Real => 8,
            _ => {
                let tag = member.kind.name();
                for value in list {
                    self.indent(depth);
                    match value {
                        Data::String(None) => self.out.push_str("<null/>\n"),
                        Data::Struct(fields) => {
                            self.out.push_str("<struct>\n");
                            self.struct_(member, fields, depth.saturating_add(1));
                            self.line(depth, "</struct>");
                        }
                        value => {
                            self.text(format_args!("<{tag}>"));
                            self.value(value);
                            self.text(format_args!("</{tag}>\n"));
                        }
                    }
                }
                return;
            }
        };
        for values in list.chunks(in_one_line) {
            self.indent(depth);
            for value in values {
                self.value(value);
                self.out.push(' ');
            }
            self.out.push('\n');
        }
    }

    /// Everything but structs and lists
    fn value(&mut self, value: &Data<'_>) {
        match value {
            Data::Int(number) => self.text(format_args!("{number}")),
            Data::Real(value) => real(&mut self.out, *value),
            Data::Vector(bytes) => {
                for (index, bytes) in bytes.as_chunks().0.iter().enumerate() {
                    if index != 0 {
                        self.out.push(' ');
                    }
                    real(&mut self.out, f32::from_le_bytes(*bytes));
                }
            }
            Data::Ref(target) => {
                let number = self.file.number(*target);
                self.text(format_args!("#{number:04}"));
            }
            Data::String(text) => {
                entity::encode(text.unwrap_or_default(), &mut self.out);
            }
            Data::Struct(_) | Data::List(_) => {}
        }
    }
}

/// The bits, and the number for people: `x3f800000 <!-- 1.0 -->`
fn real(out: &mut String, real: f32) {
    let _ = write!(out, "x{:08x} <!-- ", real.to_bits());
    let start = out.len();
    short_number(out, real);
    let has_point = out.get(start..).is_some_and(|text| text.contains('.'));
    out.push_str(if has_point { " -->" } else { ".0 -->" });
}

/// `%g` of the C++ library that hkxcmd has: 6 digits, without zeros at the end
fn short_number(out: &mut String, real: f32) {
    if !real.is_finite() {
        out.push_str(match (real.is_nan(), real.is_sign_negative()) {
            (true, _) if real.to_bits() == 0xffc0_0000 => "-1.#IND00",
            (true, true) => "-1.#QNAN0",
            (true, false) => "1.#QNAN0",
            (false, true) => "-1.#INF00",
            (false, false) => "1.#INF00",
        });
        return;
    }
    let rounded = format!("{real:.5e}");
    let (digits, exponent) = rounded.split_once('e').unwrap_or((&rounded, "0"));
    let exponent: i32 = exponent.parse().unwrap_or_default();
    let start = out.len();
    let is_long = !(-4..6).contains(&exponent);
    let _ = match is_long {
        true => write!(out, "{digits}"),
        false => {
            let decimals = usize::try_from(5_i32.saturating_sub(exponent)).unwrap_or_default();
            write!(out, "{real:.decimals$}")
        }
    };
    if out.get(start..).is_some_and(|text| text.contains('.')) {
        out.truncate(out.trim_end_matches('0').len());
        out.truncate(out.trim_end_matches('.').len());
    }
    if is_long {
        let sign = if exponent < 0 { '-' } else { '+' };
        let _ = write!(out, "e{sign}{:02}", exponent.unsigned_abs());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The texts are those of hkxcmd.
    #[test]
    fn numbers_for_people() {
        for (bits, text) in [
            (0x7f80_0000, "1.#INF00"),
            (0xff80_0000, "-1.#INF00"),
            (0x7fc0_0000, "1.#QNAN0"),
            (0xffc0_0000, "-1.#IND00"),
            (0xffc0_0001, "-1.#QNAN0"),
            (0, "0.0"),
            (0x8000_0000, "-0.0"),
            (1, "1.4013e-45"),
            (0x7f7f_ffff, "3.40282e+38"),
            (0x3dcc_cccd, "0.1"),
            (0x4b18_9680, "1e+07.0"),
            (0x4974_2400, "1e+06.0"),
            (0x4974_2410, "1e+06.0"),
            (0x38d1_b717, "0.0001"),
            (0x38d1_b716, "0.0001"),
            (0x47c3_5000, "100000.0"),
            (0x3727_c5ac, "1e-05.0"),
            (0xc0b7_0000, "-5.71875"),
        ] {
            let mut out = String::new();
            real(&mut out, f32::from_bits(bits));
            assert_eq!(out, format!("x{bits:08x} <!-- {text} -->"));
        }
    }
}
