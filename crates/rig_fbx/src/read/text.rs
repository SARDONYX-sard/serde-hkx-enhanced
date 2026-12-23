//! Text form.
//!
//! ```text
//! ; comment
//! Name: 1, "text", T {
//!     Child: 2.5
//!     Array: *3 { a: 1,2,3 }
//! }
//! ```
use super::node::{Array, MAX_DEPTH, Node, Result, Value};
use crate::Error;
use std::borrow::Cow;

pub fn read(text: &str) -> Result<Node<'_>> {
    let mut file = File { rest: text };
    let mut children = Vec::new();
    let result = loop {
        match file.node(MAX_DEPTH) {
            Ok(Some(node)) => children.push(node),
            Ok(None) if file.rest.is_empty() => break Ok(()),
            Ok(None) => break Err("there is a `}` without a `{`"),
            Err(message) => break Err(message),
        }
    };
    match result {
        Ok(()) => Ok(Node {
            children,
            ..Node::default()
        }),
        Err(message) => {
            let read = text.len().saturating_sub(file.rest.len());
            let read = text.as_bytes().get(..read).unwrap_or_default();
            let lines = read.split(|byte| *byte == b'\n').count();
            Err(Error::Text {
                line: lines,
                message,
            })
        }
    }
}

/// Numbers with `,` and spaces between them. Those that are not valid are `0`.
pub fn numbers(text: &str) -> Vec<f64> {
    text.split(',')
        .map(|number| number.trim().parse().unwrap_or(0.0))
        .collect()
}

struct File<'a> {
    rest: &'a str,
}

type Part<T> = std::result::Result<T, &'static str>;

impl<'a> File<'a> {
    /// The next byte after spaces and comments
    fn peek(&mut self) -> Option<u8> {
        loop {
            self.rest = self.rest.trim_start();
            match self.rest.as_bytes().first() {
                Some(b';') => self.rest = self.rest.split_once('\n').map_or("", |(_, rest)| rest),
                byte => return byte.copied(),
            }
        }
    }

    /// `true`: the next byte is `byte`, which is skipped.
    fn skip(&mut self, byte: char) -> bool {
        self.peek();
        let rest = self.rest.strip_prefix(byte);
        self.rest = rest.unwrap_or(self.rest);
        rest.is_some()
    }

    fn word(&mut self) -> &'a str {
        self.peek();
        let is_end = |c: char| c.is_whitespace() || matches!(c, ',' | ':' | '{' | '}' | '"' | ';');
        let end = self.rest.find(is_end).unwrap_or(self.rest.len());
        let (word, rest) = self.rest.split_at_checked(end).unwrap_or_default();
        self.rest = rest;
        word
    }

    /// `None`: `}` or the end of the file is next.
    fn node(&mut self, depth: usize) -> Part<Option<Node<'a>>> {
        if matches!(self.peek(), None | Some(b'}')) {
            return Ok(None);
        }
        let depth = depth.checked_sub(1).ok_or("there are too many levels")?;
        let name = self.word();
        if name.is_empty() || !self.skip(':') {
            return Err("expected the name of a node and `:`");
        }
        let mut node = Node {
            name: Cow::Borrowed(name),
            ..Node::default()
        };
        self.skip(','); // Embedded files can start with it.
        while let Some(value) = self.value()? {
            node.values.push(value);
            if !self.skip(',') {
                break;
            }
        }
        if self.skip('{') {
            while let Some(child) = self.node(depth)? {
                node.children.push(child);
            }
            if !self.skip('}') {
                return Err("expected `}`");
            }
        }
        Ok(Some(node))
    }

    /// `None`: there are no values.
    fn value(&mut self) -> Part<Option<Value<'a>>> {
        /// Without values, the next node follows. Its name must stay.
        fn is_name(rest: &str) -> bool {
            let end = rest.find([':', ',', '\n', '"', '{', '}', '*']);
            end.is_some_and(|end| rest.as_bytes().get(end) == Some(&b':'))
        }
        match self.peek() {
            None | Some(b'{' | b'}') => return Ok(None),
            Some(b'"') => {
                let text = self.rest.get(1..).unwrap_or_default();
                let (text, rest) = text.split_once('"').ok_or("the text has no end")?;
                self.rest = rest;
                return Ok(Some(Value::Text(match text.contains("&quot;") {
                    true => Cow::Owned(text.replace("&quot;", "\"")),
                    false => Cow::Borrowed(text),
                })));
            }
            Some(b'*') => {
                let array = self.rest.split_once('{').and_then(|(_, rest)| {
                    let (numbers, rest) = rest.split_once('}')?;
                    let (_, numbers) = numbers.split_once(':')?;
                    Some((numbers, rest))
                });
                let (numbers, rest) = array.ok_or("expected `*count { a: numbers }`")?;
                self.rest = rest;
                return Ok(Some(Value::Array(Array::Text(numbers))));
            }
            Some(_) if is_name(self.rest) => return Ok(None),
            Some(_) => {}
        }
        let word = self.word();
        Ok(Some(match (word, word.parse(), word.parse()) {
            ("", ..) => return Err("expected a value"),
            ("T" | "Y", ..) => Value::Int(1),
            ("F" | "N", ..) => Value::Int(0),
            (_, Ok(int), _) => Value::Int(int),
            (_, _, Ok(real)) => Value::Real(real),
            _ => Value::Text(Cow::Borrowed(word)),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nodes() {
        let text = "; comment: {\nA:  {\n B: 1, \"C::a&quot;b\", -2.5 {\n  D: T ; no value\n  E:\n  F: *2 {\n a: 0,\n1.5 }\n }\n}\nG: , \"abc\"";
        let root = read(text).unwrap();
        let b = root.child("A").unwrap().child("B").unwrap();
        assert_eq!(b.int(0), Some(1));
        assert_eq!(b.text(1), "C::a\"b");
        assert_eq!(b.values[2].real(), Some(-2.5));
        assert_eq!(b.child("D").unwrap().int(0), Some(1));
        assert!(b.child("E").unwrap().values.is_empty());
        assert_eq!(b.numbers("F").unwrap(), [0.0, 1.5]);
        assert_eq!(root.child("G").unwrap().text(0), "abc");
    }

    #[test]
    fn errors() {
        for (text, line) in [
            ("A: 1\n}", 2),
            ("A: {\n\nB: 1", 3),
            ("\nA", 2),
            ("A: \"b", 1),
            ("A: 1, }", 1),
            ("A: *3", 1),
        ] {
            let error = read(text).unwrap_err();
            assert!(
                matches!(error, Error::Text { line: at, .. } if at == line),
                "{text}: {error}"
            );
        }
        assert!(read(&"A: {".repeat(100_000)).is_err());
    }
}
