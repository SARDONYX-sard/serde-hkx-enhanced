//! Event and variable names of a behavior.
use crate::{
    document::{Document, Object},
    value::Value,
};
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read_xml;

    const GRAPH: &str = r##"
<hkobject name="#1" class="hkbBehaviorGraphData"><hkparam name="stringData">#2</hkparam></hkobject>
<hkobject name="#2" class="hkbBehaviorGraphStringData">
<hkparam name="eventNames" numelements="2"><hkcstring>MoveStart</hkcstring><hkcstring>moveStop</hkcstring></hkparam>
</hkobject>"##;

    #[test]
    fn names_of_the_only_graph() {
        let ids = IdMaps::of(&read_xml(GRAPH).unwrap());
        assert_eq!(ids.events.get("MOVESTOP"), Some(1));
        assert_eq!(ids.variables.get("moveStop"), None);

        let second = r##"<hkobject name="#3" class="hkbBehaviorGraphData"></hkobject>"##;
        let text = format!("{GRAPH}{second}");
        assert_eq!(IdMaps::of(&read_xml(&text).unwrap()), IdMaps::default());
    }
}
