//! Splits XML text into tags and words.
use super::entity::decode;
use crate::place::Place;
use std::borrow::Cow;

/// An error on its way out. Each level adds its step to `place`.
#[derive(Debug)]
pub struct Failure {
    pub message: String,
    pub position: usize,
    pub place: Option<Place>,
}

pub type Result<T> = std::result::Result<T, Failure>;

/// Position in an XML text.
#[derive(Debug)]
pub struct Scanner<'a> {
    text: &'a str,
    position: usize,
}

/// A start tag. e.g. `<hkparam name="key">`
#[derive(Debug, PartialEq, Eq)]
pub struct Tag<'a> {
    pub position: usize,
    /// Name, value and position of the value.
    attributes: Vec<(&'a str, Cow<'a, str>, usize)>,
    /// `<tag/>`
    pub is_empty: bool,
}

impl<'a> Tag<'a> {
    pub fn attribute(&self, name: &str) -> Option<(Cow<'a, str>, usize)> {
        let (_, value, position) = self.attributes.iter().find(|(key, ..)| *key == name)?;
        Some((value.clone(), *position))
    }

    /// The value of an attribute, and its position.
    ///
    /// # Errors
    /// There is no such attribute.
    pub fn required(&self, name: &str) -> Result<(Cow<'a, str>, usize)> {
        match self.attribute(name) {
            Some(attribute) => Ok(attribute),
            None => error_at(self.position, format!("the attribute `{name}` is missing")),
        }
    }
}

/// An error at `position`.
///
/// # Errors
/// Always.
pub fn error_at<T>(position: usize, message: impl Into<String>) -> Result<T> {
    Err(Failure {
        message: message.into(),
        position,
        place: None,
    })
}

const fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n')
}

impl<'a> Scanner<'a> {
    pub const fn new(text: &'a str) -> Self {
        Self { text, position: 0 }
    }

    pub const fn position(&self) -> usize {
        self.position
    }

    pub fn rest(&self) -> &'a str {
        self.text.get(self.position..).unwrap_or_default()
    }

    /// An error at the current position.
    ///
    /// # Errors
    /// Always.
    pub fn error<T>(&self, message: impl Into<String>) -> Result<T> {
        error_at(self.position, message)
    }

    pub fn advance(&mut self, len: usize) {
        self.position = self.position.saturating_add(len).min(self.text.len());
    }

    /// Goes to the next `pattern`. `false`: there is none, and nothing changed.
    pub fn seek(&mut self, pattern: &str) -> bool {
        match self.rest().find(pattern) {
            Some(distance) => {
                self.advance(distance);
                true
            }
            None => false,
        }
    }

    pub fn eat(&mut self, pattern: &str) -> bool {
        let found = self.rest().starts_with(pattern);
        if found {
            self.advance(pattern.len());
        }
        found
    }

    /// Skips whitespace, but not comments.
    pub fn skip_space_only(&mut self) {
        let rest = self.rest().as_bytes();
        let spaces = match rest.iter().position(|byte| !is_space(*byte)) {
            Some(len) => len,
            None => rest.len(),
        };
        self.advance(spaces);
    }

    /// Skips whitespace and comments.
    ///
    /// # Errors
    /// A comment has no end.
    pub fn skip_space(&mut self) -> Result<()> {
        loop {
            self.skip_space_only();
            if !self.rest().starts_with("<!--") {
                return Ok(());
            }
            let start = self.position;
            if !self.seek("-->") {
                return error_at(start, "the comment has no `-->`");
            }
            self.advance(3);
        }
    }

    /// Is `<name ...` next?
    pub fn is_start(&self, name: &str) -> bool {
        let Some(rest) = self.rest().strip_prefix('<') else {
            return false;
        };
        let Some(rest) = rest.strip_prefix(name) else {
            return false;
        };
        matches!(
            rest.as_bytes().first(),
            Some(b'>' | b'/' | b' ' | b'\t' | b'\r' | b'\n')
        )
    }

    /// Reads `<name key="value" ...>`.
    ///
    /// # Errors
    /// Something else is next, or the tag is broken.
    pub fn start(&mut self, name: &str) -> Result<Tag<'a>> {
        self.skip_space()?;
        let position = self.position;
        if !self.is_start(name) {
            return self.error(format!("expected `<{name}>`"));
        }
        self.advance(name.len().saturating_add(1));

        let mut attributes = Vec::new();
        loop {
            self.skip_space()?;
            if self.eat(">") {
                return Ok(Tag {
                    position,
                    attributes,
                    is_empty: false,
                });
            }
            if self.eat("/>") {
                return Ok(Tag {
                    position,
                    attributes,
                    is_empty: true,
                });
            }
            let key = self.word(b"=/>");
            self.skip_space()?;
            if key.is_empty() || !self.eat("=") {
                return self.error(format!(
                    "expected an attribute (e.g. `name=\"value\"`) or `>` of `<{name}>`"
                ));
            }
            self.skip_space()?;
            let quote = match self.rest().as_bytes().first() {
                Some(b'"') => "\"",
                Some(b'\'') => "'",
                _ => return self.error(format!("expected `\"` before the value of `{key}`")),
            };
            self.advance(1);
            let start = self.position;
            if !self.seek(quote) {
                return error_at(start, format!("the value of `{key}` has no closing quote"));
            }
            let value = self.text.get(start..self.position).unwrap_or_default();
            self.advance(1);
            attributes.push((key, decode(value), start));
        }
    }

    /// Is `</name>` next?
    pub fn is_end(&self, name: &str) -> bool {
        let Some(rest) = self.rest().strip_prefix("</") else {
            return false;
        };
        let Some(rest) = rest.strip_prefix(name) else {
            return false;
        };
        rest.trim_ascii_start().starts_with('>')
    }

    /// Reads `</name>`.
    ///
    /// # Errors
    /// Something else is next.
    pub fn end(&mut self, name: &str) -> Result<()> {
        self.skip_space()?;
        if !self.is_end(name) {
            return self.error(format!("expected `</{name}>`"));
        }
        self.seek(">");
        self.advance(1);
        Ok(())
    }

    /// Reads up to the next space, `<` or byte in `ends`. It can be empty.
    pub fn word(&mut self, ends: &[u8]) -> &'a str {
        let rest = self.rest();
        let len = rest
            .bytes()
            .position(|byte| is_space(byte) || byte == b'<' || ends.contains(&byte));
        let word = match len {
            Some(len) => rest.get(..len).unwrap_or_default(),
            None => rest,
        };
        self.advance(word.len());
        word
    }

    /// Reads up to the next `</`, with spaces. Entities like `&lt;` are decoded.
    ///
    /// # Errors
    /// There is no `</`.
    pub fn string(&mut self) -> Result<Cow<'a, str>> {
        let start = self.position;
        if !self.seek("</") {
            return self.error("the text has no end tag");
        }
        let text = self.text.get(start..self.position).unwrap_or_default();
        Ok(decode(text))
    }

    /// Skips the content of an element, and its end tag. The start tag must have been read.
    ///
    /// # Errors
    /// There is no end tag.
    pub fn skip_content(&mut self, name: &str) -> Result<()> {
        let start = self.position;
        let mut depth = 1_usize;
        while self.seek("<") {
            self.skip_space()?; // a comment can have tags in it
            if self.is_end(name) {
                self.end(name)?;
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Ok(());
                }
            } else if self.is_start(name) {
                if !self.start(name)?.is_empty {
                    depth = depth.saturating_add(1);
                }
            } else {
                self.eat("<");
            }
        }
        error_at(start, format!("there is no `</{name}>`"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_tags() {
        let mut scanner = Scanner::new("<!-- c --> <a x='1' y = \"&lt;\" ><a/>");
        let tag = scanner.start("a").unwrap();
        assert_eq!(tag.attribute("x"), Some(("1".into(), 17)));
        assert_eq!(tag.attribute("y").unwrap().0, "<");
        assert!(tag.required("z").is_err());
        assert!(scanner.start("a").unwrap().is_empty);
        assert!(!Scanner::new("<ab>").is_start("a"));
    }

    #[test]
    fn content_with_the_same_tag_inside_is_skipped() {
        let mut scanner = Scanner::new("1<p>2</p><p/><!-- </p> --><q></q>3</p>end");
        scanner.skip_content("p").unwrap();
        assert_eq!(scanner.rest(), "end");
    }

    #[test]
    fn broken_tags() {
        for text in [
            "", "<a", "<a x", "<a x=", "<a x='", "<a x=1>", "<b>", "<!--",
        ] {
            assert!(Scanner::new(text).start("a").is_err(), "{text}");
        }
        assert!(Scanner::new("<p></q>").skip_content("p").is_err());
    }
}
