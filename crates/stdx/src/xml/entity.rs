//! Entities of XML text, like `&lt;`.
use core::fmt::Write as _;
use std::borrow::Cow;

/// Decodes the 5 entities of XML, and numbers like `&#9216;` and `&#x2400;`. Others stay as they are.
///
/// hkxcmd writes each byte of a string as a number, e.g. `&#195;&#169;` for `é`. Bytes that are UTF-8 are
/// joined.
#[must_use]
pub fn decode(text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(position) = rest.find('&') {
        let (before, entity) = rest.split_at(position);
        out.push_str(before);
        rest = if let Some((text, after)) = utf8(entity) {
            out.push_str(&text);
            after
        } else if let Some((char, after)) = char(entity) {
            out.push(char);
            after
        } else {
            out.push('&');
            entity.get(1..).unwrap_or_default()
        };
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// The char of the entity at the start of `text`, and the text after it.
fn char(text: &str) -> Option<(char, &str)> {
    let (name, after) = text.strip_prefix('&')?.split_once(';')?;
    let char = match name {
        "lt" => '<',
        "gt" => '>',
        "amp" => '&',
        "quot" => '"',
        "apos" => '\'',
        _ => {
            let number = name.strip_prefix('#')?;
            let number = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16),
                None => number.parse(),
            };
            char::from_u32(number.ok()?)?
        }
    };
    Some((char, after))
}

/// The numbers from 128 to 255 at the start of `text`, if they are the bytes of UTF-8.
fn utf8(mut text: &str) -> Option<(String, &str)> {
    let mut bytes = Vec::new();
    while let Some((char @ '\u{80}'..='\u{ff}', after)) = char(text) {
        bytes.push(u8::try_from(char).ok()?);
        text = after;
    }
    match String::from_utf8(bytes) {
        Ok(string) if !string.is_empty() => Some((string, text)),
        _ => None,
    }
}

/// Appends `text` with `&`, `<` and `>` as entities.
pub fn encode(text: &str, out: &mut String) {
    for char in text.chars() {
        match char {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            char => out.push(char),
        }
    }
}

/// Appends `text` as hkxcmd writes it: XML files have the encoding `ascii`. See [`decode`].
pub fn encode_ascii(text: &str, out: &mut String) {
    for byte in text.bytes() {
        match byte {
            b'&' => out.push_str("&amp;"),
            b'<' => out.push_str("&lt;"),
            b'>' => out.push_str("&gt;"),
            b'"' => out.push_str("&quot;"),
            b'\'' => out.push_str("&apos;"),
            0x15..0x7f => out.push(char::from(byte)),
            _ => {
                let _ = write!(out, "&#{byte};"); // Writing to a `String` cannot fail.
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_entities_are_decoded() {
        for (text, expected) in [
            ("a", "a"),
            ("&lt;a&gt; &quot;&apos;", "<a> \"'"),
            ("&#9216;&#x2400;&#X41;", "\u{2400}\u{2400}A"),
            ("&amp;lt;", "&lt;"),
            // The bytes of UTF-8, or else chars
            ("a&#195;&#169;&lt;", "aé<"),
            ("&#233;t&#233;", "été"),
            // Not entities
            ("a & b; c&", "a & b; c&"),
            ("&&lt;", "&<"),
            ("&nbsp;&#xD800;&#;&;", "&nbsp;&#xD800;&#;&;"),
        ] {
            assert_eq!(decode(text), expected, "{text}");
        }
    }

    #[test]
    fn encoded_text_is_the_same_after_decoding() {
        type Encoder = fn(&str, &mut String);

        let text = "<é & \"b'\">\t日本";
        let encoders: [(Encoder, _); 2] = [
            (encode, "&lt;é &amp; \"b'\"&gt;\t日本"),
            (
                encode_ascii,
                "&lt;&#195;&#169; &amp; &quot;b&apos;&quot;&gt;&#9;&#230;&#151;&#165;&#230;&#156;&#172;",
            ),
        ];
        for (encode, expected) in encoders {
            let mut out = String::new();
            encode(text, &mut out);
            assert_eq!(out, expected);
            assert_eq!(decode(&out), text);
        }
    }
}
