//! The tree of a file. Nothing is copied, and arrays are only read when they are used.
use super::{binary, text};
use crate::{Error, MAGIC};
use std::borrow::Cow;
use stdx::num;

pub type Result<T> = std::result::Result<T, Error>;

/// Prevents that a broken file uses all of the stack. Real files have less than 10.
pub const MAX_DEPTH: usize = 64;

#[derive(Debug, Default)]
pub struct Node<'a> {
    pub name: Cow<'a, str>,
    pub values: Vec<Value<'a>>,
    pub children: Vec<Self>,
}

#[derive(Debug, Clone)]
pub enum Value<'a> {
    Int(i64),
    Real(f64),
    Text(Cow<'a, str>),
    Array(Array<'a>),
    /// e.g. embedded files. They are not used.
    Bytes,
}

#[derive(Debug, Clone, Copy)]
pub enum Array<'a> {
    Binary(binary::Array<'a>),
    /// `1,2.5,3`
    Text(&'a str),
}

impl Array<'_> {
    /// Integers are exact up to 2^53, which are 54 hours for a time.
    pub fn numbers(&self) -> Result<Vec<f64>> {
        match self {
            Self::Binary(array) => array.numbers(),
            Self::Text(text) => Ok(text::numbers(text)),
        }
    }
}

impl Value<'_> {
    pub fn int(&self) -> Option<i64> {
        match self {
            Self::Int(value) => Some(*value),
            Self::Real(value) => Some(num::round_to_i64(*value)),
            _ => None,
        }
    }

    pub fn real(&self) -> Option<f64> {
        match self {
            Self::Int(value) => Some(num::int_to_f64(*value)),
            Self::Real(value) => Some(*value),
            _ => None,
        }
    }

    pub fn text(&self) -> &str {
        match self {
            Self::Text(text) => text,
            _ => "",
        }
    }
}

impl<'a> Node<'a> {
    pub fn child(&self, name: &str) -> Option<&Self> {
        self.children.iter().find(|child| child.name == name)
    }

    pub fn children<'s>(&'s self, name: &'s str) -> impl Iterator<Item = &'s Self> {
        self.children.iter().filter(move |child| child.name == name)
    }

    /// Empty if there is no such text.
    pub fn text(&self, index: usize) -> &str {
        self.values.get(index).map_or("", Value::text)
    }

    pub fn int(&self, index: usize) -> Option<i64> {
        self.values.get(index)?.int()
    }

    /// Values of a property in `Properties70`.
    pub fn property(&self, name: &str) -> Option<&[Value<'a>]> {
        let mut properties = self.child("Properties70")?.children("P");
        let property = properties.find(|property| property.text(0) == name)?;
        property.values.get(4..) // name, type, label, flags
    }

    /// The numbers of the array that is the value of a child.
    pub fn numbers(&self, name: &str) -> Result<Vec<f64>> {
        match self.child(name).and_then(|child| child.values.first()) {
            Some(Value::Array(array)) => array.numbers(),
            _ => Ok(Vec::new()),
        }
    }
}

/// `text`: is only filled for the text form, and keeps what the nodes borrow.
///
/// The names of all nodes are children of the result.
pub fn read<'a>(bytes: &'a [u8], text: &'a mut Cow<'a, str>) -> Result<Node<'a>> {
    if bytes.starts_with(MAGIC) {
        return binary::read(bytes);
    }
    *text = String::from_utf8_lossy(bytes);
    text::read(text)
}
