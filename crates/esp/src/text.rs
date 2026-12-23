//! Which fields are text, and how their bytes are shown.
use crate::Kind;
use core::fmt;
use std::borrow::Cow;

/// `encoding` of texts that are not UTF-8. Old plugins have the encoding of western Windows.
pub const WINDOWS_1252: &str = "windows-1252";

/// `0x80..0xa0` of Windows-1252. `\0`: not used
const HIGH: [char; 32] = [
    '€', '\0', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\0', 'Ž', '\0', '\0', '‘',
    '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\0', 'ž', 'Ÿ',
];

/// The text of a field, and if it is Windows-1252. `None`: the field is not text.
///
/// The bytes do not say what they are. A wrong guess is only harder to read.
pub fn decode(kind: Kind, bytes: &[u8]) -> Option<(Cow<'_, str>, bool)> {
    let (0, text) = bytes.split_last()? else {
        return None;
    };
    // Short ones could also be a number.
    let is_text = matches!(&kind, b"EDID" | b"FULL" | b"DESC" | b"MAST" | b"MODL");
    let is_control = |byte: &u8| *byte < b' ' && !matches!(byte, b'\t' | b'\n' | b'\r');
    if (text.len() < 4 && !is_text) || text.iter().any(is_control) {
        return None;
    }
    if let Ok(text) = str::from_utf8(text) {
        return Some((Cow::Borrowed(text), false));
    }
    let decode = |byte: &u8| match byte.checked_sub(0x80) {
        Some(high) => match HIGH.get(usize::from(high)) {
            Some('\0') => None,
            Some(letter) => Some(*letter),
            None => Some(char::from(*byte)),
        },
        None => Some(char::from(*byte)),
    };
    let text: Option<String> = text.iter().map(decode).collect();
    // Bytes of a structure can also be letters like `é`.
    let letters = |text: &String| {
        let is_plain = |c: &char| c.is_ascii() || c.is_alphabetic();
        text.chars().filter(is_plain).count() >= text.chars().count().div_ceil(2)
    };
    Some((Cow::Owned(text.filter(letters)?), true))
}

/// The byte of Windows-1252
pub fn encode(letter: char) -> Option<u8> {
    let high = HIGH
        .iter()
        .position(|high| *high == letter && letter != '\0');
    match high {
        Some(index) => u8::try_from(index).ok()?.checked_add(0x80),
        None => match u8::try_from(letter).ok()? {
            0x80..0xa0 => None,
            byte => Some(byte),
        },
    }
}

/// `BOOK`. Other bytes than letters are `\x00`.
pub struct ShowKind(pub Kind);

impl fmt::Display for ShowKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            match byte {
                b'\\' | b'"' | b'&' | b'<' | b'>' => write!(f, "\\x{byte:02x}")?,
                b' '..=b'~' => write!(f, "{}", char::from(byte))?,
                _ => write!(f, "\\x{byte:02x}")?,
            }
        }
        Ok(())
    }
}

/// The opposite of [`ShowKind`]
pub fn parse_kind(text: &str) -> Option<Kind> {
    let mut rest = text;
    let mut kind = Kind::default();
    for byte in &mut kind {
        *byte = match rest.strip_prefix("\\x") {
            Some(hex) => {
                let (hex, after) = hex.split_at_checked(2)?;
                rest = after;
                u8::from_str_radix(hex, 16).ok()?
            }
            None => {
                let (letter, after) = rest.split_at_checked(1)?;
                rest = after;
                *letter.as_bytes().first()?
            }
        };
    }
    rest.is_empty().then_some(kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guesses() {
        let text = |kind, bytes| decode(kind, bytes).map(|(text, _)| text.into_owned());
        assert_eq!(text(*b"EDID", b"a\0").unwrap(), "a");
        assert_eq!(text(*b"FULL", b"\0").unwrap(), "");
        assert_eq!(text(*b"DNAM", b"abc\0"), None); // A form id
        assert_eq!(text(*b"DNAM", b"abcd\0").unwrap(), "abcd");
        assert_eq!(text(*b"EDID", b"abcd"), None);
        assert_eq!(text(*b"EDID", b"ab\0d\0"), None);
        assert_eq!(text(*b"FULL", b"\x93Caf\xe9\x94\0").unwrap(), "“Café”");
        assert_eq!(text(*b"FULL", b"Caf\x81\0"), None);
        assert_eq!(text(*b"DATA", b"\x80\xbf\xb1\xb2a\0"), None);
    }

    #[test]
    fn windows_1252() {
        for byte in 1..=u8::MAX {
            if let Some((text, true)) = decode(*b"FULL", &[b'a', b'a', byte, 0]) {
                assert_eq!(encode(text.chars().nth(2).unwrap()), Some(byte));
            }
        }
        for letter in ['\u{81}', '鉄', '\u{80}'] {
            assert_eq!(encode(letter), None);
        }
    }

    #[test]
    fn kinds() {
        for kind in [*b"BOOK", *b"\0IAD", *b"\\x\"\xff", *b"N C_"] {
            assert_eq!(parse_kind(&ShowKind(kind).to_string()), Some(kind));
        }
        for text in ["", "BOO", "BOOKS", "\\x0", "BOO鉄"] {
            assert_eq!(parse_kind(text), None, "{text}");
        }
    }
}
