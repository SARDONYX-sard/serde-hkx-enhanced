//! Any JSON.
use super::Error;
use core::str::FromStr;
use std::borrow::Cow;

#[derive(Debug, Clone, PartialEq)]
pub enum Value<'a> {
    /// `null`, `true` or `false`
    Word(&'static str),
    /// The digits, because the type depends on the member.
    Number(&'a str),
    Text(Cow<'a, str>),
    List(Vec<Self>),
    Members(Vec<(Cow<'a, str>, Self)>),
}

impl<'a> Value<'a> {
    pub fn member(&self, name: &'static str) -> Result<&Self, Error> {
        self.find(name).ok_or(Error::Member {
            name,
            expected: "an object",
        })
    }

    pub fn list(&self, name: &'static str) -> Result<&[Self], Error> {
        match self.find(name) {
            Some(Value::List(list)) => Ok(list),
            _ => Err(Error::Member {
                name,
                expected: "a list",
            }),
        }
    }

    pub fn text(&self, name: &'static str) -> Result<String, Error> {
        match self.find(name) {
            Some(Value::Text(text)) => Ok(text.clone().into_owned()),
            _ => Err(Error::Member {
                name,
                expected: "a text",
            }),
        }
    }

    pub fn f32(&self, name: &'static str) -> Result<f32, Error> {
        self.number(name)
    }

    pub fn number<T: FromStr>(&self, name: &'static str) -> Result<T, Error> {
        if let Some(Value::Number(digits)) = self.find(name)
            && let Ok(number) = digits.parse()
        {
            return Ok(number);
        }
        Err(Error::Member {
            name,
            expected: "a number",
        })
    }

    fn find(&self, name: &str) -> Option<&Self> {
        let Value::Members(members) = self else {
            return None;
        };
        members.iter().find(|(key, _)| key == name).map(|(_, v)| v)
    }
}

pub fn parse(text: &str) -> Result<Value<'_>, Error> {
    let mut parser = Parser { text, rest: text };
    let value = parser.value(0)?;
    parser.space();
    match parser.rest.is_empty() {
        true => Ok(value),
        false => Err(parser.error("the end")),
    }
}

struct Parser<'a> {
    text: &'a str,
    rest: &'a str,
}

impl<'a> Parser<'a> {
    /// Each level needs some stack.
    const MAX_DEPTH: usize = 64;

    const fn error(&self, expected: &'static str) -> Error {
        Error::Syntax {
            offset: self.text.len().saturating_sub(self.rest.len()),
            expected,
        }
    }

    fn space(&mut self) {
        self.rest = self.rest.trim_start_matches([' ', '\t', '\r', '\n']);
    }

    /// Skips `token` and the space before it.
    fn eat(&mut self, token: char) -> bool {
        self.space();
        match self.rest.strip_prefix(token) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    fn value(&mut self, depth: usize) -> Result<Value<'a>, Error> {
        if depth > Self::MAX_DEPTH {
            return Err(self.error("less nesting"));
        }
        let depth = depth.saturating_add(1);
        if self.eat('{') {
            let mut members = Vec::new();
            while !self.eat('}') {
                if !members.is_empty() && !self.eat(',') {
                    return Err(self.error("`,` or `}`"));
                }
                if !self.eat('"') {
                    return Err(self.error("a name"));
                }
                let name = self.text()?;
                if !self.eat(':') {
                    return Err(self.error("`:`"));
                }
                members.push((name, self.value(depth)?));
            }
            return Ok(Value::Members(members));
        }
        if self.eat('[') {
            let mut list = Vec::new();
            while !self.eat(']') {
                if !list.is_empty() && !self.eat(',') {
                    return Err(self.error("`,` or `]`"));
                }
                list.push(self.value(depth)?);
            }
            return Ok(Value::List(list));
        }
        if self.eat('"') {
            return Ok(Value::Text(self.text()?));
        }
        for word in ["null", "true", "false"] {
            if let Some(rest) = self.rest.strip_prefix(word) {
                self.rest = rest;
                return Ok(Value::Word(word));
            }
        }
        let is_number = |c: char| c.is_ascii_digit() || matches!(c, '-' | '+' | '.' | 'e' | 'E');
        let end = self.rest.find(|c| !is_number(c));
        match self.rest.split_at(end.unwrap_or(self.rest.len())) {
            ("", _) => Err(self.error("a value")),
            (digits, rest) => {
                self.rest = rest;
                Ok(Value::Number(digits))
            }
        }
    }

    /// After the first `"`
    fn text(&mut self) -> Result<Cow<'a, str>, Error> {
        let mut text = Cow::Borrowed("");
        loop {
            let Some((part, rest)) = self.rest.find(['"', '\\']).map(|at| self.rest.split_at(at))
            else {
                return Err(self.error("`\"`"));
            };
            match text.is_empty() {
                true => text = Cow::Borrowed(part),
                false => text.to_mut().push_str(part),
            }
            if let Some(rest) = rest.strip_prefix('"') {
                self.rest = rest;
                return Ok(text);
            }
            self.rest = rest.strip_prefix('\\').unwrap_or(rest);
            text.to_mut().push(self.escaped()?);
        }
    }

    /// After a `\`
    fn escaped(&mut self) -> Result<char, Error> {
        let mut chars = self.rest.chars();
        let c = match chars.next() {
            Some(c @ ('"' | '\\' | '/')) => c,
            Some('b') => '\x08',
            Some('f') => '\x0c',
            Some('n') => '\n',
            Some('r') => '\r',
            Some('t') => '\t',
            Some('u') => {
                self.rest = chars.as_str();
                let first = self.hex()?;
                // Other characters than those of the first plane are two halves.
                let second = match self.rest.strip_prefix("\\u") {
                    Some(rest) if (0xd800..0xdc00).contains(&first) => {
                        self.rest = rest;
                        Some(self.hex()?)
                    }
                    _ => None,
                };
                let units = [Some(first), second].into_iter().flatten();
                let c = char::decode_utf16(units).next();
                return Ok(c
                    .and_then(Result::ok)
                    .unwrap_or(char::REPLACEMENT_CHARACTER));
            }
            _ => return Err(self.error("an escaped character")),
        };
        self.rest = chars.as_str();
        Ok(c)
    }

    const fn hex(&mut self) -> Result<u16, Error> {
        if let Some((digits, rest)) = self.rest.split_at_checked(4)
            && let Ok(unit) = u16::from_str_radix(digits, 16)
        {
            self.rest = rest;
            return Ok(unit);
        }
        Err(self.error("4 hexadecimal digits"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values() {
        let text = r#" { "a\u0041\n" : [ 1.5e3, "x", null, {}, [] ], "😀": "\ud83d\ude00" } "#;
        let value = parse(text).unwrap();
        let list = value.list("aA\n").unwrap();
        assert_eq!(list[0], Value::Number("1.5e3"));
        assert_eq!(list[1], Value::Text(Cow::Borrowed("x")));
        assert_eq!(
            list[2..],
            [
                Value::Word("null"),
                Value::Members(vec![]),
                Value::List(vec![])
            ]
        );
        assert_eq!(value.text("😀").unwrap(), "😀");
    }

    #[test]
    fn broken() {
        for text in [
            "",
            "{",
            "[1",
            "[1 2]",
            "{\"a\"}",
            "\"\\u12\"",
            "\"\\",
            "1 1",
            "{ a: 1 }",
        ] {
            assert!(parse(text).is_err(), "{text}");
        }
        assert!(parse(&"[".repeat(1000)).is_err());
    }
}
