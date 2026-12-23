//! The two forms of a file. Nodes are written at once, without a tree in memory.
use crate::{MAGIC, write::Format};
use std::io::Write as _;
use stdx::num::saturate_u32; // `finish` fails if a length does not fit.

/// 7400 is the last version with 32 bit offsets. All programs can read it.
pub const VERSION: i32 = 7400;

const NULL_RECORD: [u8; 13] = [0; 13];

#[derive(Debug, Clone, Copy)]
pub enum Value<'a> {
    Bool(bool),
    I32(i32),
    I64(i64),
    F64(f64),
    Text(&'a str),
    /// Name and class of an object. Text: `class::name`, binary: `name\0\x01class`
    Name(&'a str, &'static str),
    Bytes(&'a [u8]),
    I32s(&'a [i32]),
    I64s(&'a [i64]),
    F32s(&'a [f32]),
    F64s(&'a [f64]),
}

/// Writes nodes in one of the forms.
pub struct Output {
    format: Format,
    out: Vec<u8>,
    /// Nodes around the current one
    depth: usize,
}

/// A node whose children are written.
#[must_use]
pub struct Node {
    start: usize,
}

impl Output {
    pub fn new(format: Format) -> Self {
        let mut out = Vec::new();
        match format {
            Format::Binary => {
                out.extend_from_slice(MAGIC);
                out.extend_from_slice(&[0x1a, 0]);
                out.extend_from_slice(&VERSION.to_le_bytes());
            }
            Format::Text => out.extend_from_slice(b"; FBX 7.4.0 project file\n\n"),
        }
        Self {
            format,
            out,
            depth: 0,
        }
    }

    /// `None` if the file is too large for its offsets.
    pub fn finish(self) -> Option<Vec<u8>> {
        /// No program checks these, but the SDK of Autodesk expects them.
        const FOOTER: [u8; 16] = [
            0xfa, 0xbc, 0xab, 0x09, 0xd0, 0xc8, 0xd4, 0x66, 0xb1, 0x76, 0xfb, 0x83, 0x1c, 0xf7,
            0x26, 0x7e,
        ];
        const FOOTER_END: [u8; 16] = [
            0xf8, 0x5a, 0x8c, 0x6a, 0xde, 0xf5, 0xd9, 0x7e, 0xec, 0xe9, 0x0c, 0xe3, 0x75, 0x8f,
            0x29, 0x0b,
        ];
        let Self {
            format, mut out, ..
        } = self;
        if matches!(format, Format::Text) {
            return Some(out);
        }
        out.extend_from_slice(&NULL_RECORD);
        out.extend_from_slice(&FOOTER);
        out.extend_from_slice(&[0; 4]);
        // At least 1 byte
        let padded = out.len().saturating_add(1).next_multiple_of(16);
        out.resize(padded, 0);
        out.extend_from_slice(&VERSION.to_le_bytes());
        out.extend_from_slice(&[0; 120]);
        out.extend_from_slice(&FOOTER_END);
        u32::try_from(out.len()).is_ok().then_some(out)
    }

    /// `name: value`
    pub fn value(&mut self, name: &str, value: Value<'_>) {
        self.values(name, &[value]);
    }

    /// `name: value, value, ...`
    pub fn values(&mut self, name: &str, values: &[Value<'_>]) {
        let node = self.start(name, values);
        match self.format {
            Format::Binary => {
                if values.is_empty() {
                    self.out.extend_from_slice(&NULL_RECORD);
                }
                self.set_end(&node);
            }
            Format::Text => self.out.push(b'\n'),
        }
    }

    /// `name: value, value, ... { children }`
    pub fn node(&mut self, name: &str, values: &[Value<'_>], children: impl FnOnce(&mut Self)) {
        let node = self.open(name, values);
        children(self);
        self.close(node);
    }

    /// `name: value, value, ... {`
    pub fn open(&mut self, name: &str, values: &[Value<'_>]) -> Node {
        let node = self.start(name, values);
        self.depth = self.depth.saturating_add(1);
        if matches!(self.format, Format::Text) {
            self.out.extend_from_slice(b" {\n");
        }
        node
    }

    /// `}`
    #[expect(clippy::needless_pass_by_value, reason = "Each node only has one end")]
    pub fn close(&mut self, node: Node) {
        self.depth = self.depth.saturating_sub(1);
        match self.format {
            Format::Binary => {
                self.out.extend_from_slice(&NULL_RECORD);
                self.set_end(&node);
            }
            Format::Text => {
                self.indent();
                self.out.extend_from_slice(b"}\n");
            }
        }
    }

    /// Name and values
    fn start(&mut self, name: &str, values: &[Value<'_>]) -> Node {
        let start = self.out.len();
        match self.format {
            Format::Binary => {
                self.out.extend_from_slice(&[0; 4]); // See `set_end`
                self.out
                    .extend_from_slice(&saturate_u32(values.len()).to_le_bytes());
                self.out.extend_from_slice(&[0; 4]); // Set below
                // All names are short constants.
                self.out.push(u8::try_from(name.len()).unwrap_or(u8::MAX));
                self.out.extend_from_slice(name.as_bytes());
                let values_start = self.out.len();
                for value in values {
                    push_value(&mut self.out, *value);
                }
                let size = self.out.len().saturating_sub(values_start);
                self.set(start.saturating_add(8), size);
            }
            Format::Text => {
                self.indent();
                self.out.extend_from_slice(name.as_bytes());
                self.out.extend_from_slice(b": ");
                for (index, value) in values.iter().enumerate() {
                    if index > 0 {
                        self.out.extend_from_slice(b", ");
                    }
                    print_value(&mut self.out, *value);
                }
            }
        }
        Node { start }
    }

    fn set_end(&mut self, node: &Node) {
        self.set(node.start, self.out.len());
    }

    fn set(&mut self, at: usize, number: usize) {
        let place = self.out.get_mut(at..).and_then(<[u8]>::first_chunk_mut);
        if let Some(place) = place {
            *place = saturate_u32(number).to_le_bytes();
        }
    }

    /// `P: name, kind, label, flags, values...` in `Properties70`
    pub fn property(&mut self, [name, kind, label, flags]: [&str; 4], values: &[Value<'_>]) {
        let mut all = [Value::Text(""); 7];
        let texts = [name, kind, label, flags].map(Value::Text);
        let count = values.len().saturating_add(4).min(all.len());
        for (place, value) in all.iter_mut().zip(texts.iter().chain(values)) {
            *place = *value;
        }
        self.values("P", all.get(..count).unwrap_or_default());
    }

    fn indent(&mut self) {
        self.out.extend(std::iter::repeat_n(b'\t', self.depth));
    }
}

fn push_value(out: &mut Vec<u8>, value: Value<'_>) {
    match value {
        Value::Bool(value) => out.extend_from_slice(&[b'C', value.into()]),
        Value::I32(value) => {
            out.push(b'I');
            out.extend_from_slice(&value.to_le_bytes());
        }
        Value::I64(value) => {
            out.push(b'L');
            out.extend_from_slice(&value.to_le_bytes());
        }
        Value::F64(value) => {
            out.push(b'D');
            out.extend_from_slice(&value.to_le_bytes());
        }
        Value::Text(text) => push_parts(out, b'S', &[text.as_bytes()]),
        Value::Name(name, class) => {
            push_parts(out, b'S', &[name.as_bytes(), b"\0\x01", class.as_bytes()]);
        }
        Value::Bytes(bytes) => push_parts(out, b'R', &[bytes]),
        Value::I32s(values) => push_array(out, b'i', values, |value| value.to_le_bytes()),
        Value::I64s(values) => push_array(out, b'l', values, |value| value.to_le_bytes()),
        Value::F32s(values) => push_array(out, b'f', values, |value| value.to_le_bytes()),
        Value::F64s(values) => push_array(out, b'd', values, |value| value.to_le_bytes()),
    }
}

fn push_parts(out: &mut Vec<u8>, kind: u8, parts: &[&[u8]]) {
    let length = parts
        .iter()
        .fold(0, |sum: usize, part| sum.saturating_add(part.len()));
    out.push(kind);
    out.extend_from_slice(&saturate_u32(length).to_le_bytes());
    for part in parts {
        out.extend_from_slice(part);
    }
}

fn push_array<T: Copy, const N: usize>(
    out: &mut Vec<u8>,
    kind: u8,
    values: &[T],
    to_bytes: impl Fn(T) -> [u8; N],
) {
    out.push(kind);
    out.extend_from_slice(&saturate_u32(values.len()).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // not compressed
    let size = values.len().saturating_mul(N);
    out.extend_from_slice(&saturate_u32(size).to_le_bytes());

    // Much faster than one push for each number
    let start = out.len();
    out.resize(start.saturating_add(size), 0);
    let (places, _) = out
        .get_mut(start..)
        .unwrap_or_default()
        .as_chunks_mut::<N>();
    for (place, value) in places.iter_mut().zip(values) {
        *place = to_bytes(*value);
    }
}

/// Writing to a `Vec` cannot fail.
macro_rules! print {
    ($out:expr, $($arg:tt)*) => {{
        let _ = write!($out, $($arg)*);
    }};
}

fn print_value(out: &mut Vec<u8>, value: Value<'_>) {
    match value {
        Value::Bool(value) => out.push(if value { b'T' } else { b'F' }),
        Value::I32(value) => print!(out, "{value}"),
        Value::I64(value) => print!(out, "{value}"),
        Value::F64(value) => print!(out, "{value}"),
        Value::Text(text) => {
            out.push(b'"');
            print_text(out, text);
            out.push(b'"');
        }
        Value::Name(name, class) => {
            print!(out, "\"{class}::");
            print_text(out, name);
            out.push(b'"');
        }
        Value::Bytes(bytes) => {
            out.push(b'"');
            print_base64(out, bytes);
            out.push(b'"');
        }
        Value::I32s(values) => print_array(out, values),
        Value::I64s(values) => print_array(out, values),
        Value::F32s(values) => print_array(out, values),
        Value::F64s(values) => print_array(out, values),
    }
}

fn print_text(out: &mut Vec<u8>, text: &str) {
    for (index, part) in text.split('"').enumerate() {
        if index > 0 {
            out.extend_from_slice(b"&quot;");
        }
        out.extend_from_slice(part.as_bytes());
    }
}

/// `*3 { a: 1,2,3 }`
fn print_array(out: &mut Vec<u8>, values: &[impl std::fmt::Display]) {
    print!(out, "*{} {{ a: ", values.len());
    for (index, value) in values.iter().enumerate() {
        if index > 0 {
            out.push(b',');
        }
        print!(out, "{value}");
    }
    out.extend_from_slice(b" }");
}

fn print_base64(out: &mut Vec<u8>, bytes: &[u8]) {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let letter = |bits: u8| {
        let letter = LETTERS.get(usize::from(bits & 63));
        letter.copied().unwrap_or(b'=')
    };
    let (groups, rest) = bytes.as_chunks();
    let print = |[a, b, c]: [u8; 3]| {
        [
            letter(a >> 2),
            letter((a << 4) | (b >> 4)),
            letter((b << 2) | (c >> 6)),
            letter(c),
        ]
    };
    out.extend(groups.iter().flat_map(|group| print(*group)));
    match *rest {
        [a, b] => {
            let [x, y, z, _] = print([a, b, 0]);
            out.extend_from_slice(&[x, y, z, b'=']);
        }
        [a] => {
            let [x, y, ..] = print([a, 0, 0]);
            out.extend_from_slice(&[x, y, b'=', b'=']);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(format: Format) -> Vec<u8> {
        let mut out = Output::new(format);
        out.node("A", &[Value::I32(1)], |out| {
            out.value("B", Value::Name("a\"b", "Model"));
            out.value("C", Value::F32s(&[1.5, -2.0]));
        });
        out.finish().unwrap()
    }

    #[test]
    fn binary() {
        let bytes = sample(Format::Binary);
        let start = MAGIC.len() + 6;
        let u32_at = |at: usize| u32::from_le_bytes(*bytes[at..].first_chunk().unwrap());
        // header, name, i32
        let b = start + 13 + 1 + 5;
        // header, name, text
        let c = b + 13 + 1 + 5 + 10;
        // header, name, array
        let end = c + 13 + 1 + 13 + 8 + NULL_RECORD.len();
        assert_eq!(u32_at(start), saturate_u32(end));
        assert_eq!([u32_at(start + 4), u32_at(start + 8)], [1, 5]);
        assert_eq!(u32_at(b), saturate_u32(c));
        assert_eq!(&bytes[b + 14..c], b"S\x0a\0\0\0a\"b\0\x01Model");
        assert_eq!(bytes[end..end + 13], NULL_RECORD);
        assert_eq!((bytes.len() - 140) % 16, 0);
    }

    #[test]
    fn text() {
        let text = String::from_utf8(sample(Format::Text)).unwrap();
        let (_, text) = text.split_once("\n\n").unwrap();
        assert_eq!(
            text,
            "A: 1 {\n\tB: \"Model::a&quot;b\"\n\tC: *2 { a: 1.5,-2 }\n}\n"
        );
    }

    #[test]
    fn base64() {
        for (bytes, text) in [
            ("", ""),
            ("a", "YQ=="),
            ("ab", "YWI="),
            ("abc~", "YWJjfg=="),
        ] {
            let mut out = Vec::new();
            print_base64(&mut out, bytes.as_bytes());
            assert_eq!(out, text.as_bytes());
        }
    }
}
