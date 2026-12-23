//! The small part of XML that is needed.
use crate::Error;
use core::fmt;
use std::borrow::Cow;

/// Text with `&`, `<`, `>` and `\r` replaced. (XML programs change `\r\n` to `\n`.)
pub fn escape(text: &str) -> impl fmt::Display {
    fmt::from_fn(move |f| {
        let mut rest = text;
        while let Some(at) = rest.find(['&', '<', '>', '\r']) {
            let (before, after) = rest.split_at_checked(at).unwrap_or_default();
            f.write_str(before)?;
            let mut letters = after.chars();
            f.write_str(match letters.next() {
                Some('&') => "&amp;",
                Some('<') => "&lt;",
                Some('>') => "&gt;",
                _ => "&#13;",
            })?;
            rest = letters.as_str();
        }
        f.write_str(rest)
    })
}

/// Two letters for each byte. Most of a plugin is numbers, so this must be fast.
#[expect(clippy::indexing_slicing, reason = "checked at compile time")]
static HEX: [[u8; 2]; 256] = {
    let digits = b"0123456789abcdef";
    let mut table = [[0; 2]; 256];
    let mut byte = 0;
    while byte < 256 {
        table[byte] = [digits[byte >> 4], digits[byte & 15]];
        byte += 1;
    }
    table
};

/// The value of each letter, or [`NO_DIGIT`]
#[expect(
    clippy::indexing_slicing,
    clippy::as_conversions,
    reason = "checked at compile time"
)]
static DIGITS: [u8; 256] = {
    let mut table = [NO_DIGIT; 256];
    let mut value: u8 = 0;
    while value < 16 {
        let [_, digit] = HEX[value as usize];
        table[digit as usize] = value;
        table[digit.to_ascii_uppercase() as usize] = value;
        value += 1;
    }
    table
};
const NO_DIGIT: u8 = 0xff;

/// With a space after 4 bytes, because most fields are numbers with this size.
pub fn push_hex(out: &mut Vec<u8>, bytes: &[u8]) {
    let hex = |byte: u8| HEX.get(usize::from(byte)).copied().unwrap_or_default();
    let (numbers, rest) = bytes.as_chunks();
    out.reserve(numbers.len().saturating_mul(9).saturating_add(rest.len()));
    for [a, b, c, d] in numbers {
        let [a, b, c, d] = [hex(*a), hex(*b), hex(*c), hex(*d)];
        out.extend_from_slice(&[a[0], a[1], b[0], b[1], c[0], c[1], d[0], d[1], b' ']);
    }
    match rest {
        [] if !numbers.is_empty() => drop(out.pop()),
        _ => out.extend(rest.iter().flat_map(|byte| hex(*byte))),
    }
}

/// Adds the bytes to `out`. `None`: this is something else.
pub fn parse_hex(text: &str, out: &mut Vec<u8>) -> Option<()> {
    let digit = |letter: u8| DIGITS.get(usize::from(letter)).copied().unwrap_or(NO_DIGIT);
    let mut rest = text.as_bytes();
    out.reserve(rest.len() / 2);
    loop {
        rest = match rest {
            [] => return Some(()),
            [space, rest @ ..] if space.is_ascii_whitespace() => rest,
            [high, low, rest @ ..] => {
                let (high, low) = (digit(*high), digit(*low));
                if high | low == NO_DIGIT {
                    return None;
                }
                out.push((high << 4) | low);
                rest
            }
            [_] => return None,
        };
    }
}

pub enum Event<'a> {
    /// `<name attributes>`. `is_closed`: `<name/>`
    Start {
        name: &'a str,
        attributes: Attributes<'a>,
        is_closed: bool,
    },
    /// `</name>`
    End(&'a str),
}

#[derive(Clone, Copy)]
pub struct Attributes<'a>(&'a str);

impl<'a> Attributes<'a> {
    pub fn get(&self, name: &str) -> Option<&'a str> {
        let mut rest = self.0;
        loop {
            let (key, after) = rest.split_once('=')?;
            let after = after.trim_start();
            let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            let (value, after) = after.get(1..)?.split_once(quote)?;
            if key.trim() == name {
                return Some(value);
            }
            rest = after;
        }
    }
}

type Result<T> = std::result::Result<T, &'static str>;

pub struct Scanner<'a> {
    all: &'a str,
    rest: &'a str,
}

impl<'a> Scanner<'a> {
    pub const fn new(xml: &'a str) -> Self {
        Self {
            all: xml,
            rest: xml,
        }
    }

    pub fn error(&self, message: &'static str) -> Error {
        let read = self.all.len().saturating_sub(self.rest.len());
        let read = self.all.as_bytes().get(..read).unwrap_or_default();
        Error::Xml {
            line: read.split(|byte| *byte == b'\n').count(),
            message,
        }
    }

    /// The next tag. `None`: the end of the file. Comments, `<?xml ... ?>` and spaces are skipped.
    pub fn next(&mut self) -> Result<Option<Event<'a>>> {
        loop {
            self.rest = self.rest.trim_start_matches('\u{feff}').trim_start();
            if self.rest.is_empty() {
                return Ok(None);
            }
            let end = if self.rest.starts_with("<!--") {
                "-->"
            } else if self.rest.starts_with("<?") {
                "?>"
            } else {
                break;
            };
            let (_, rest) = self.rest.split_once(end).ok_or("the comment has no end")?;
            self.rest = rest;
        }
        let tag = self.rest.strip_prefix('<').ok_or("expected a tag")?;
        let (tag, rest) = tag.split_once('>').ok_or("the tag has no end")?;
        self.rest = rest;
        if let Some(name) = tag.strip_prefix('/') {
            return Ok(Some(Event::End(name.trim_end())));
        }
        let (tag, is_closed) = match tag.strip_suffix('/') {
            Some(tag) => (tag, true),
            None => (tag, false),
        };
        let (name, attributes) = tag.split_once(char::is_whitespace).unwrap_or((tag, ""));
        Ok(Some(Event::Start {
            name,
            attributes: Attributes(attributes),
            is_closed,
        }))
    }

    /// The text up to `</name>`, which is skipped.
    pub fn text(&mut self, name: &str) -> Result<Cow<'a, str>> {
        let (text, rest) = self.rest.split_once("</").ok_or("the text has no end")?;
        let rest = rest.strip_prefix(name).map(str::trim_start);
        let rest = rest.and_then(|rest| rest.strip_prefix('>'));
        self.rest = rest.ok_or("expected the end of the text")?;
        match text.contains(['&', '<', '\r']) {
            true => unescape(text).map(Cow::Owned),
            false => Ok(Cow::Borrowed(text)),
        }
    }
}

fn unescape(text: &str) -> Result<String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(['&', '<', '\r']) {
        let (before, after) = rest.split_at_checked(at).unwrap_or_default();
        out.push_str(before);
        if let Some(after) = after.strip_prefix('\r') {
            // As the standard says. `\r` that belongs to the text is `&#13;`.
            out.push('\n');
            rest = after.strip_prefix('\n').unwrap_or(after);
            continue;
        }
        let entity = after
            .strip_prefix('&')
            .ok_or("`<` in a text must be `&lt;`")?;
        let (name, after) = entity
            .split_once(';')
            .ok_or("`&` in a text must be `&amp;`")?;
        out.push(match name {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let number =
                    name.strip_prefix('#')
                        .and_then(|number| match number.strip_prefix('x') {
                            Some(hex) => u32::from_str_radix(hex, 16).ok(),
                            None => number.parse().ok(),
                        });
                let letter = number.and_then(char::from_u32);
                letter.ok_or("`&` in a text must be `&amp;`")?
            }
        });
        rest = after;
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_survives() {
        let text = "a & b <c> \"d\"\r\n鉄";
        let xml = escape(text).to_string();
        assert_eq!(xml, "a &amp; b &lt;c&gt; \"d\"&#13;\n鉄");
        assert_eq!(unescape(&xml).unwrap(), text);
        assert_eq!(unescape("&#x41;\r\n&quot;").unwrap(), "A\n\"");
        assert!(unescape("a & b").is_err());
        assert!(unescape("&#xffffffff;").is_err());
    }

    #[test]
    fn hex() {
        let mut out = Vec::new();
        push_hex(&mut out, &[1, 2, 0xff, 0xa4, 5]);
        assert_eq!(out, b"0102ffa4 05");
        out.clear();
        push_hex(&mut out, &[1, 2, 3, 4]);
        assert_eq!(out, b"01020304");
        out.clear();
        assert_eq!(parse_hex("0102FFa4\n05 ", &mut out), Some(()));
        assert_eq!(out, [1, 2, 0xff, 0xa4, 5]);
        for text in ["0102f", "0g", "g0", "0 1"] {
            assert_eq!(parse_hex(text, &mut out), None, "{text}");
        }
    }

    #[test]
    fn attributes() {
        let attributes = Attributes(r#"a="1" ba = '2"' c="x=y""#);
        assert_eq!(attributes.get("a"), Some("1"));
        assert_eq!(attributes.get("ba"), Some("2\""));
        assert_eq!(attributes.get("c"), Some("x=y"));
        assert_eq!(attributes.get("d"), None);
    }
}
