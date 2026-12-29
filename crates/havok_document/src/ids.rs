//! Event and variable names of a behavior.
use crate::{
    document::{Document, Object},
    error::ValueError,
    value::Value,
};
use hkx_schema::Kind;
use std::collections::HashMap;

/// Indexes that replace `$eventID[name]$` and `$variableID[name]$`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IdMaps {
    pub events: NameIndex,
    pub variables: NameIndex,
}

/// Name -> index. ASCII case is ignored.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NameIndex(HashMap<String, usize>);

impl NameIndex {
    #[must_use]
    pub fn get(&self, name: &str) -> Option<usize> {
        self.0.get(&name.to_ascii_lowercase()).copied()
    }
}

/// The index of a name is its position. If a name comes twice, the last one is used.
impl<'a> FromIterator<&'a str> for NameIndex {
    fn from_iter<T: IntoIterator<Item = &'a str>>(names: T) -> Self {
        Self(
            names
                .into_iter()
                .enumerate()
                .map(|(index, name)| (name.to_ascii_lowercase(), index))
                .collect(),
        )
    }
}

impl IdMaps {
    /// The names of the only `hkbBehaviorGraphData` in the document. Otherwise there are none.
    #[must_use]
    pub fn of(document: &Document<'_>) -> Self {
        match string_data(document) {
            Some(names) => Self {
                events: index(names.get("eventNames")),
                variables: index(names.get("variableNames")),
            },
            None => Self::default(),
        }
    }

    /// The index of a [`Value::EventId`] or [`Value::VariableId`], as the integer `kind`
    ///
    /// # Errors
    /// There is no such name, or its index does not fit.
    pub fn resolve(&self, kind: Kind, value: &Value<'_>) -> Result<Value<'static>, ValueError> {
        let index = match value {
            Value::EventId(name) => {
                self.events
                    .get(name)
                    .ok_or_else(|| ValueError::UnknownEvent {
                        name: name.to_string(),
                    })?
            }
            Value::VariableId(name) => {
                let index = self.variables.get(name);
                index.ok_or_else(|| ValueError::UnknownVariable {
                    name: name.to_string(),
                })?
            }
            _ => {
                return Err(ValueError::WrongType {
                    expected: kind,
                    actual: value.type_name(),
                });
            }
        };
        let bits = u64::try_from(index).unwrap_or(u64::MAX);
        let Some(integer) = Value::from_bits(kind, bits) else {
            return Err(ValueError::WrongType {
                expected: kind,
                actual: value.type_name(),
            });
        };
        // A signed type must not turn it into a negative number.
        let fits = match integer {
            Value::I8(n) => u64::try_from(n) == Ok(bits),
            Value::I16(n) => u64::try_from(n) == Ok(bits),
            Value::I32(n) => u64::try_from(n) == Ok(bits),
            Value::I64(n) => u64::try_from(n) == Ok(bits),
            _ => integer.bits() == Some(bits),
        };
        match fits {
            true => Ok(integer),
            false => Err(ValueError::OutOfRange { index, kind }),
        }
    }
}

fn string_data<'d, 'a>(document: &'d Document<'a>) -> Option<&'d Object<'a>> {
    let mut graphs = document
        .objects()
        .filter(|(_, object)| object.class.name == "hkbBehaviorGraphData");
    let (_, graph) = graphs.next()?;
    if graphs.next().is_some() {
        return None;
    }
    match graph.get("stringData") {
        Some(Value::Pointer(Some(names))) => document.get(*names),
        _ => None,
    }
}

fn index(names: Option<&Value<'_>>) -> NameIndex {
    let Some(Value::Array(names)) = names else {
        return NameIndex::default();
    };
    names
        .iter()
        .map(|name| match name {
            Value::String(Some(name)) => name.as_ref(),
            _ => "",
        })
        .collect()
}
