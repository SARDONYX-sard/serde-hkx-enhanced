//! Reads the values of fields from XML.
use super::{
    NULL_STRING, f32_to_half, math_rows,
    scan::{Failure, Result, Scanner, error_at},
};
use crate::{
    document::{ObjId, Object},
    names::parse_names,
    value::{Value, pod},
};
use hkx_schema::{Class, EnumRef, Field, Kind, Shape};
use std::borrow::Cow;
use stdx::num::to_usize;

/// What differs between the texts that have values in them, e.g. a whole file and a patch.
pub trait Dialect<'a> {
    /// What the name of an object (e.g. `#0050`) becomes. It is not one of the names for a null pointer.
    fn pointer(&mut self, name: &'a str) -> Value<'a>;

    /// Finds a field. `Ok(None)`: it is skipped.
    ///
    /// # Errors
    /// Why the text cannot have a field with this name.
    fn field(
        &self,
        class: &'static Class,
        name: &str,
    ) -> std::result::Result<Option<(usize, &'static Field)>, String> {
        Ok(class.field(name))
    }

    /// Reads an integer that is not the name of an event or variable.
    ///
    /// # Errors
    /// Why `word` is no `kind`.
    fn integer(&self, kind: Kind, word: &str) -> std::result::Result<Value<'a>, String> {
        parse_integer(kind, word, Limits::Exact)
    }
}

/// Which numbers fit in an integer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limits {
    /// Those of its type.
    Exact,
    /// Also the bits of a negative number as an unsigned one, and the reverse: mods write both.
    /// e.g. `4294967295` for `-1`
    Bits,
}

/// Reads values as the types that the class table has for their fields.
#[derive(Debug)]
pub struct ValueReader<'a, D> {
    pub scanner: Scanner<'a>,
    pub dialect: D,
}

impl Failure {
    #[must_use]
    pub fn in_field(mut self, name: &'static str) -> Self {
        self.place.get_or_insert_default().enter_field(name);
        self
    }

    #[must_use]
    pub fn in_index(mut self, index: usize) -> Self {
        self.place.get_or_insert_default().enter_index(index);
        self
    }
}

impl<'a, D: Dialect<'a>> ValueReader<'a, D> {
    /// Reads the fields of an object up to its end tag, which is passed.
    ///
    /// # Errors
    /// The XML is broken, or a value does not fit in its field.
    pub fn fields(&mut self, class: &'static Class) -> Result<Box<[Value<'a>]>> {
        let mut values: Vec<Option<Value<'a>>> = vec![None; class.fields.len()];
        loop {
            self.scanner.skip_space()?;
            if self.scanner.is_end("hkobject") {
                self.scanner.end("hkobject")?;
                break;
            }
            if !self.scanner.is_start("hkparam") {
                return self.scanner.error("expected `<hkparam>` or `</hkobject>`");
            }
            let tag = self.scanner.start("hkparam")?;
            let (name, position) = tag.required("name")?;
            let found = match self.dialect.field(class, &name) {
                Ok(found) => found,
                Err(message) => return error_at(position, message),
            };
            if tag.is_empty {
                continue;
            }
            // Unknown, ignored and repeated fields are skipped.
            if let Some((index, field)) = found
                && !field.ignored
                && let Some(slot @ None) = values.get_mut(index)
            {
                match self.field(field) {
                    Ok(value) => *slot = Some(value),
                    Err(failure) => return Err(failure.in_field(field.name)),
                }
            } else {
                self.scanner.skip_content("hkparam")?;
            }
        }
        Ok(class
            .fields
            .iter()
            .zip(values)
            .map(|(field, value)| match value {
                Some(value) => value,
                None => Value::default_of(field),
            })
            .collect())
    }

    /// Reads the value of a field up to its end tag, which is passed.
    ///
    /// # Errors
    /// The XML is broken, or the value does not fit in the field.
    pub fn field(&mut self, field: &'static Field) -> Result<Value<'a>> {
        let start = self.scanner.position();
        let value = match field.shape {
            Shape::One => match field.names {
                Some(names) => self.named(field.kind, names)?,
                None => self.element(field)?,
            },
            Shape::Fixed(len) if field.kind == Kind::Char => self.chars(to_usize(len))?,
            _ => self.array(field)?,
        };
        if let Shape::Fixed(expected) = field.shape {
            let actual = match (&value, pod(field.kind)) {
                (Value::Pod(bytes), Some(pod)) => bytes.chunks_exact(pod.size).len(),
                (Value::Array(values), _) => values.len(),
                _ => 0,
            };
            if actual != to_usize(expected) {
                let message = format!("expected {expected} elements, but got {actual}");
                return error_at(start, message);
            }
        }
        self.scanner.end("hkparam")?;
        Ok(value)
    }

    /// Characters of an array with a fixed length: `abcd`, or with spaces between them: `a b c d`
    fn chars(&mut self, len: usize) -> Result<Value<'a>> {
        let start = self.scanner.position();
        let text = self.scanner.string()?;
        let text = text.trim_matches(['\t', '\r', '\n']);
        let has_spaces = text.chars().count() > len;
        let mut values = Vec::with_capacity(len);
        for char in text.chars() {
            if has_spaces && char.is_ascii_whitespace() {
                continue;
            }
            match u8::try_from(char) {
                Ok(byte) => values.push(Value::Char(byte)),
                Err(_) => return error_at(start, format!("`{char}` does not fit in hkChar")),
            }
        }
        if values.len() < len {
            values.resize(len, Value::Char(0));
        }
        Ok(Value::Array(values))
    }

    fn array(&mut self, field: &'static Field) -> Result<Value<'a>> {
        let mut array = match pod(field.kind) {
            Some(_) => Value::Pod(Cow::Owned(Vec::new())),
            None => Value::Array(Vec::new()),
        };
        for index in 0_usize.. {
            self.scanner.skip_space()?;
            if self.scanner.rest().is_empty() || self.scanner.rest().starts_with("</") {
                break;
            }
            let element = match self.array_element(field) {
                Ok(element) => element,
                Err(failure) => return Err(failure.in_index(index)),
            };
            // `$eventID[name]$` has no bytes yet. Then all elements are kept as values.
            if let Value::Pod(bytes) = &mut array
                && element.push_pod(bytes.to_mut())
            {
                continue;
            }
            if let Some(elements) = array.elements(field.kind) {
                elements.push(element);
            }
        }
        match array {
            Value::Pod(bytes) if bytes.is_empty() => Ok(Value::Array(Vec::new())),
            array => Ok(array),
        }
    }

    /// Reads one element of an array.
    ///
    /// # Errors
    /// The XML is broken, or the value does not fit in the field.
    pub fn array_element(&mut self, field: &'static Field) -> Result<Value<'a>> {
        match (field.kind, field.names) {
            (Kind::String, _) => self.c_string(),
            (_, Some(names)) => {
                let position = self.scanner.position();
                let word = self.scanner.word(b"");
                Self::name_to_number(field.kind, names, word, position)
            }
            _ => {
                let start = self.scanner.position();
                let element = self.element(field)?;
                match self.scanner.position() == start {
                    true => self
                        .scanner
                        .error(format!("expected {}, but got a tag", field.kind)),
                    false => Ok(element),
                }
            }
        }
    }

    fn c_string(&mut self) -> Result<Value<'a>> {
        if self.scanner.start("hkcstring")?.is_empty {
            return Ok(Value::String(Some(Cow::Borrowed(""))));
        }
        let value = self.string()?;
        self.scanner.end("hkcstring")?;
        Ok(value)
    }

    /// Spaces are a part of the string. e.g. ` iState_NPCSneaking` in `magicbehavior.hkx`
    fn string(&mut self) -> Result<Value<'a>> {
        let text = self.scanner.string()?;
        let is_null = text.strip_prefix(NULL_STRING) == Some("");
        Ok(Value::String(match is_null {
            true => None,
            false => Some(text),
        }))
    }

    fn element(&mut self, field: &'static Field) -> Result<Value<'a>> {
        if field.kind == Kind::String {
            return self.string();
        }
        if field.kind == Kind::Char {
            return self.char();
        }
        self.scanner.skip_space()?;
        let position = self.scanner.position();
        match field.kind {
            Kind::Bool => match self.scanner.word(b"") {
                "true" => Ok(Value::Bool(true)),
                "false" => Ok(Value::Bool(false)),
                word => {
                    let message = format!("expected `true` or `false`, but got `{word}`");
                    error_at(position, message)
                }
            },
            Kind::F32 => Ok(Value::F32(self.real()?)),
            Kind::Half => Ok(Value::Half(f32_to_half(self.real()?))),
            Kind::Pointer => {
                let name = self.scanner.word(b"");
                Ok(self.pointer(name))
            }
            Kind::Variant => {
                let word = self.scanner.word(b"");
                let (object, class) = split_variant(word);
                Ok(Value::Variant {
                    object: self.object_id(object),
                    class: self.object_id(class),
                })
            }
            Kind::Struct => {
                let Some(class) = field.class else {
                    return self.scanner.error("the class of this struct is unknown");
                };
                match self.scanner.start("hkobject")?.is_empty {
                    true => Ok(Value::Struct(Object::new(class).fields)),
                    false => Ok(Value::Struct(self.fields(class)?)),
                }
            }
            Kind::Void => {
                self.scanner.word(b"");
                Ok(Value::Array(Vec::new()))
            }
            kind => match math_rows(kind) {
                Some(rows) => self.math(kind, rows),
                None => self.integer(kind),
            },
        }
    }

    /// One character. The original has no escape for it, so `\0` is itself.
    fn char(&mut self) -> Result<Value<'a>> {
        let Some(char) = self.scanner.rest().chars().next() else {
            return self.scanner.error("expected a character");
        };
        if char == '<' {
            return Ok(Value::Char(0));
        }
        match u8::try_from(char) {
            Ok(byte) => {
                self.scanner.advance(char.len_utf8());
                Ok(Value::Char(byte))
            }
            Err(_) => self
                .scanner
                .error(format!("`{char}` does not fit in hkChar")),
        }
    }

    fn pointer(&mut self, name: &'a str) -> Value<'a> {
        match name {
            "" | "#0000" => Value::Pointer(None),
            name if name.eq_ignore_ascii_case("null") => Value::Pointer(None),
            name => self.dialect.pointer(name),
        }
    }

    fn object_id(&mut self, name: &'a str) -> Option<ObjId> {
        match self.pointer(name) {
            Value::Pointer(id) => id,
            _ => None,
        }
    }

    fn integer(&mut self, kind: Kind) -> Result<Value<'a>> {
        if self.scanner.rest().starts_with('$') {
            return self.id_name(kind);
        }
        let position = self.scanner.position();
        let word = self.scanner.word(b"");
        match self.dialect.integer(kind, word) {
            Ok(value) => Ok(value),
            Err(message) => error_at(position, message),
        }
    }

    /// `$eventID[name]$` or `$variableID[name]$`
    fn id_name(&mut self, kind: Kind) -> Result<Value<'a>> {
        const EVENT: &str = "$eventID[";
        const VARIABLE: &str = "$variableID[";

        let rest = self.scanner.rest();
        let starts_with = |prefix: &str| match rest.get(..prefix.len()) {
            Some(start) => start.eq_ignore_ascii_case(prefix),
            None => false,
        };
        let (prefix, new): (&str, fn(Cow<'a, str>) -> Value<'a>) = if starts_with(EVENT) {
            (EVENT, Value::EventId)
        } else if starts_with(VARIABLE) {
            (VARIABLE, Value::VariableId)
        } else {
            let message = format!("expected {kind}, `$eventID[name]$` or `$variableID[name]$`");
            return self.scanner.error(message);
        };
        let name = rest.get(prefix.len()..).unwrap_or_default();
        match name.split_once("]$") {
            Some((name, _)) if !name.contains('<') => {
                self.scanner.advance(prefix.len());
                self.scanner.advance(name.len());
                self.scanner.advance(2);
                Ok(new(Cow::Borrowed(name)))
            }
            _ => self.scanner.error(format!("`{prefix}` has no `]$`")),
        }
    }

    /// Reads a real number, also as C++ writes NaN and infinity.
    ///
    /// # Errors
    /// This is not a number.
    pub fn real(&mut self) -> Result<f32> {
        // C++ writes these. The rest of the zeros, e.g. of `1.#INF00`, is skipped.
        /// Not the same as `-nan(ind)`
        const NEGATIVE_NAN: f32 = f32::from_bits(0xffc0_0001);
        const SPECIAL: [(&str, f32); 7] = [
            ("-nan(ind)", -f32::NAN),
            ("-nan", NEGATIVE_NAN),
            ("1.#IND", f32::NAN),
            ("-1.#IND", -f32::NAN),
            ("1.#QNAN", f32::NAN),
            ("1.#INF", f32::INFINITY),
            ("-1.#INF", f32::NEG_INFINITY),
        ];
        for (text, real) in SPECIAL {
            if self.scanner.eat(text) {
                while self.scanner.eat("0") {}
                return Ok(real);
            }
        }
        let position = self.scanner.position();
        let word = self.scanner.word(b",()");
        match word.parse() {
            Ok(real) => Ok(real),
            Err(_) => {
                let message = format!("expected a real number (e.g. `0.100000`), but got `{word}`");
                error_at(position, message)
            }
        }
    }

    /// e.g. `(0.000000 1.000000 0.000000)`. Parentheses can be left out, and commas can be added.
    fn math(&mut self, kind: Kind, rows: &[usize]) -> Result<Value<'a>> {
        let mut bytes = Vec::with_capacity(64);
        for (row, len) in rows.iter().enumerate() {
            self.scanner.skip_space()?;
            self.scanner.eat("(");
            for column in 0..4 {
                let number = if column < *len {
                    self.scanner.skip_space()?;
                    if column > 0 && self.scanner.eat(",") {
                        self.scanner.skip_space()?;
                    }
                    self.real()?
                } else if kind == Kind::Transform && row == 3 {
                    1.0 // The last row of an affine matrix is `0 0 0 1`.
                } else {
                    0.0
                };
                bytes.extend_from_slice(&number.to_le_bytes());
            }
            // Not comments: numbers without `(` can be followed by one that ends a block of a patch.
            self.scanner.skip_space_only();
            self.scanner.eat(")");
        }
        Ok(Value::Pod(Cow::Owned(bytes)))
    }

    /// Reads an enum or flags up to the end tag.
    fn named(&mut self, kind: Kind, names: EnumRef) -> Result<Value<'a>> {
        self.scanner.skip_space()?;
        if self.scanner.rest().starts_with('$') {
            return self.id_name(kind);
        }
        let position = self.scanner.position();
        let text = self.scanner.string()?;
        Self::name_to_number(kind, names, &text, position)
    }

    fn name_to_number(
        kind: Kind,
        names: EnumRef,
        text: &str,
        position: usize,
    ) -> Result<Value<'a>> {
        match parse_names(kind, names, text) {
            Ok(value) => Ok(value),
            Err(message) => error_at(position, message),
        }
    }
}

/// Two pointers without a space between them. e.g. `#0001#0002`, `nullnull`
fn split_variant(word: &str) -> (&str, &str) {
    const NULL: &str = "null";

    let starts_with_null = match word.get(..NULL.len()) {
        Some(start) => start.eq_ignore_ascii_case(NULL),
        None => false,
    };
    let middle = if starts_with_null {
        Some(NULL.len())
    } else if let Some(second) = word.rfind('#').filter(|position| *position > 0) {
        Some(second)
    } else {
        word.strip_suffix(NULL).map(str::len)
    };
    match middle {
        Some(middle) => word.split_at_checked(middle).unwrap_or((word, "")),
        None => (word, ""),
    }
}

/// Reads an integer.
///
/// # Errors
/// This is not an integer, or it does not fit in `kind`.
pub fn parse_integer(
    kind: Kind,
    word: &str,
    limits: Limits,
) -> std::result::Result<Value<'static>, String> {
    let number: i128 = match word.parse() {
        Ok(number) => number,
        Err(_) => {
            return Err(format!(
                "expected {kind}, event ID (e.g. `$eventID[name]$`) or variable ID (e.g. `$variableID[name]$`), but got `{word}`"
            ));
        }
    };
    match integer(kind, number, limits) {
        Some(value) => Ok(value),
        None => Err(format!("`{word}` does not fit in {kind}")),
    }
}

/// `None`: it does not fit, or `kind` is not an integer.
#[must_use]
pub fn integer(kind: Kind, number: i128, limits: Limits) -> Option<Value<'static>> {
    let (signed, unsigned) = match kind {
        Kind::I8 | Kind::U8 => (i64::from(i8::MIN)..=i64::from(i8::MAX), u64::from(u8::MAX)),
        Kind::I16 | Kind::U16 => (
            i64::from(i16::MIN)..=i64::from(i16::MAX),
            u64::from(u16::MAX),
        ),
        Kind::I32 | Kind::U32 => (
            i64::from(i32::MIN)..=i64::from(i32::MAX),
            u64::from(u32::MAX),
        ),
        _ => (i64::MIN..=i64::MAX, u64::MAX),
    };
    let is_signed = matches!(kind, Kind::I8 | Kind::I16 | Kind::I32 | Kind::I64);
    let as_signed = i64::try_from(number)
        .ok()
        .filter(|number| signed.contains(number));
    let as_unsigned = u64::try_from(number)
        .ok()
        .filter(|number| *number <= unsigned);
    let bits = match (is_signed, limits) {
        (true, Limits::Exact) => as_signed.map(i64::cast_unsigned),
        (false, Limits::Exact) => as_unsigned,
        (_, Limits::Bits) => as_signed.map(i64::cast_unsigned).or(as_unsigned),
    };
    Value::from_bits(kind, bits?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integers_keep_to_their_limits() {
        for (kind, word, exact, bits) in [
            (Kind::I8, "-128", true, true),
            (Kind::I8, "255", false, true),
            (Kind::U8, "-1", false, true),
            (Kind::U8, "256", false, false),
            (Kind::I32, "4294967295", false, true),
            (Kind::I32, "4294967296", false, false),
            (Kind::Ulong, "18446744073709551615", true, true),
            (Kind::I64, "-9223372036854775809", false, false),
            (Kind::I32, "1.5", false, false),
            (Kind::I32, "", false, false),
        ] {
            let fits = |limits| parse_integer(kind, word, limits).is_ok();
            assert_eq!(
                (fits(Limits::Exact), fits(Limits::Bits)),
                (exact, bits),
                "{kind} {word}"
            );
        }
        assert_eq!(
            parse_integer(Kind::I32, "4294967295", Limits::Bits),
            Ok(Value::I32(-1))
        );
    }
}
