// SPDX-License-Identifier: GPL-3.0-or-later
//! IDs for [`hkx::Document`].
#![cfg_attr(test, allow(clippy::indexing_slicing))]
use core::{fmt, num::NonZeroU32, ops::Range};
use hkx::{
    Document, Name, ObjId,
    schema::{Class, EnumRef},
};
use std::collections::HashSet;

/// Why objects cannot be numbered. The document is unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum IdError {
    /// There is no `hkRootLevelContainer`.
    MissingRoot,
    /// `from` points to an object that does not exist.
    MissingObject {
        from: String,
        target: String,
    },
    /// The root does not reach this object.
    Unreachable {
        name: String,
    },
    TooManyObjects,
}

impl fmt::Display for IdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingRoot => f.write_str("there is no hkRootLevelContainer"),
            Self::MissingObject { from, target } => {
                write!(f, "{from} points to {target}, which does not exist")
            }
            Self::Unreachable { name } => write!(f, "the root does not reach {name}"),
            Self::TooManyObjects => f.write_str("too many objects"),
        }
    }
}

impl std::error::Error for IdError {}

/// Gives all objects the names that hkxcmd gives them in XML, and puts them in its XML order.
///
/// hkx files have no names, so this is how a patch for `#0106` finds its object.
///
/// # Errors
/// See [`IdError`].
pub fn assign_ids(document: &mut Document<'_>) -> Result<(), IdError> {
    let mut walk = Walk::new(document)?;
    walk.run()?;

    let is_reached = |id: ObjId| {
        walk.nodes
            .get(id.index())
            .is_some_and(|n| n.number.is_some())
    };
    if let Some((id, _)) = document.objects().find(|(id, _)| !is_reached(*id)) {
        let name = document.name(id).to_string();
        return Err(IdError::Unreachable { name });
    }
    for id in &walk.order {
        if let Some(number) = walk.nodes.get(id.index()).and_then(|node| node.number) {
            document.rename(*id, Name::Number(number.get()));
        }
    }
    document.set_order(walk.order);
    Ok(())
}

/// The first ID. hkxcmd numbers the used classes and enums before the objects.
fn first_id(document: &Document<'_>) -> Result<NonZeroU32, IdError> {
    let mut pending: Vec<&'static Class> = document.objects().map(|(_, o)| o.class).collect();
    // Thousands of objects have the same few classes. This is faster than a hash for each.
    pending.sort_unstable_by_key(|class| core::ptr::from_ref(*class));
    pending.dedup_by_key(|class| core::ptr::from_ref(*class));
    let mut classes = HashSet::new();
    let mut enums = HashSet::new();
    while let Some(class) = pending.pop() {
        if !classes.insert(class.name) {
            continue;
        }
        pending.extend(class.parent);
        for field in class.fields {
            pending.extend(field.class);
            if let Some(EnumRef::Enum(names) | EnumRef::Flags(names)) = field.names {
                enums.insert(core::ptr::from_ref(names)); // two classes can have enums of one name
            }
        }
    }
    let count = classes.len().checked_add(enums.len());
    match count.and_then(|count| NonZeroU32::MIN.checked_add(u32::try_from(count).ok()?)) {
        Some(first) => Ok(first),
        None => Err(IdError::TooManyObjects),
    }
}

/// Entry of a table that has [`ObjId::index`] as its index.
#[derive(Clone, Default)]
struct Node {
    /// Range of [`Walk::targets`]. `None`: there is no such object.
    targets: Option<Range<usize>>,
    /// Pointers to this object that the walk has not passed.
    incoming: usize,
    visited: bool,
    number: Option<NonZeroU32>,
}

/// An object that the walk is in, with the range of its targets that are left.
struct Step {
    id: ObjId,
    /// - `false`: goes into targets that only have pointers from objects before them.
    /// - `true`: goes into the rest. The object has its number now.
    is_shared: bool,
    left: Range<usize>,
}

struct Walk {
    root: ObjId,
    nodes: Vec<Node>,
    /// The targets of all objects. Those of one object are together, last field first.
    targets: Vec<ObjId>,
    next_number: NonZeroU32,
    order: Vec<ObjId>,
}

impl Walk {
    fn new(document: &Document<'_>) -> Result<Self, IdError> {
        let mut root = None;
        let mut nodes = vec![Node::default(); document.slot_count()];
        let mut targets = Vec::new();
        for (id, object) in document.objects() {
            if root.is_none() && object.class.name == "hkRootLevelContainer" {
                root = Some(id);
            }
            let start = targets.len();
            object.push_targets(&mut targets);
            if let Some(own) = targets.get_mut(start..) {
                own.reverse();
            }
            if let Some(node) = nodes.get_mut(id.index()) {
                node.targets = Some(start..targets.len());
            }
        }
        let Some(root) = root else {
            return Err(IdError::MissingRoot);
        };
        for target in &targets {
            match nodes.get_mut(target.index()) {
                Some(node) if node.targets.is_some() => {
                    node.incoming = node.incoming.saturating_add(1);
                }
                _ => return Err(missing_object(document, *target)),
            }
        }
        Ok(Self {
            root,
            nodes,
            targets,
            next_number: first_id(document)?,
            order: Vec::new(),
        })
    }

    /// Fills `number` and `order`. The root gets the first number, but is the last in the order.
    fn run(&mut self) -> Result<(), IdError> {
        self.number(self.root)?;
        let mut stack = Vec::new();
        self.enter(self.root, false, &mut stack)?;
        while let Some(step) = stack.last_mut() {
            let id = step.id;
            let target = step.left.next().and_then(|index| self.targets.get(index));
            match (target.copied(), step.is_shared) {
                (Some(target), true) => self.enter(target, true, &mut stack)?,
                (Some(target), false) => {
                    if let Some(node) = self.nodes.get_mut(target.index()) {
                        node.incoming = node.incoming.saturating_sub(1);
                        if node.incoming == 0 {
                            self.enter(target, false, &mut stack)?;
                        }
                    }
                }
                (None, false) => {
                    step.is_shared = true;
                    step.left = self.targets_of(id);
                    self.number(id)?;
                }
                (None, true) => {
                    self.order.push(id);
                    stack.pop();
                }
            }
        }
        Ok(())
    }

    fn targets_of(&self, id: ObjId) -> Range<usize> {
        match self.nodes.get(id.index()) {
            Some(node) => node.targets.clone().unwrap_or_default(),
            None => 0..0,
        }
    }

    fn enter(&mut self, id: ObjId, shared: bool, stack: &mut Vec<Step>) -> Result<(), IdError> {
        let Some(node) = self.nodes.get_mut(id.index()) else {
            return Ok(());
        };
        if core::mem::replace(&mut node.visited, true) {
            return Ok(());
        }
        if shared {
            self.number(id)?;
        }
        stack.push(Step {
            id,
            is_shared: shared,
            left: self.targets_of(id),
        });
        Ok(())
    }

    fn number(&mut self, id: ObjId) -> Result<(), IdError> {
        if let Some(node) = self.nodes.get_mut(id.index())
            && node.number.is_none()
        {
            node.number = Some(self.next_number);
            match self.next_number.checked_add(1) {
                Some(next) => self.next_number = next,
                None => return Err(IdError::TooManyObjects),
            }
        }
        Ok(())
    }
}

#[cold]
fn missing_object(document: &Document<'_>, target: ObjId) -> IdError {
    let from = document
        .objects()
        .find(|(_, object)| object.targets().contains(&target));
    IdError::MissingObject {
        from: match from {
            Some((from, _)) => document.name(from).to_string(),
            None => String::new(),
        },
        target: document.name(target).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hkx::{read_bytes, read_xml, write_xml};

    #[test]
    fn default_male_is_the_same_as_the_xml_of_hkxcmd() {
        let bytes =
            include_bytes!("../../../docs/handson_hex_dump/defaultmale/defaultmale_x86.hkx");
        let xml = include_str!("../../../docs/handson_hex_dump/defaultmale/defaultmale_x86.xml");
        let mut document = read_bytes(bytes).unwrap();
        assign_ids(&mut document).unwrap();
        assert_eq!(write_xml(&document).unwrap(), xml.replace("\r\n", "\n"));

        let id = document.ids_by_name()["#0010"];
        assert_eq!(document.get(id).unwrap().class.name, "hkbProjectData");
    }

    /// `root -> #a -> #b -> #a`, with `objects` added.
    fn xml(objects: &str) -> String {
        let variant = r##"<hkparam name="namedVariants"><hkobject><hkparam name="variant">#a</hkparam></hkobject></hkparam>"##;
        format!(
            r##"<hkobject name="#r" class="hkRootLevelContainer">{variant}</hkobject>
<hkobject name="#a" class="hkbStateMachine"><hkparam name="states">#b</hkparam></hkobject>
<hkobject name="#b" class="hkbStateMachineStateInfo"><hkparam name="generator">#a</hkparam></hkobject>{objects}"##
        )
    }

    #[test]
    fn cycles_end() {
        let xml = xml("");
        let mut document = read_xml(&xml).unwrap();
        assign_ids(&mut document).unwrap();
        let classes: Vec<_> = document.objects().map(|(_, o)| o.class.name).collect();
        assert_eq!(
            classes,
            [
                "hkbStateMachineStateInfo",
                "hkbStateMachine",
                "hkRootLevelContainer"
            ]
        );
        assert_eq!(document.ids_by_name().len(), 3);
    }

    #[test]
    fn broken_documents_are_not_changed() {
        let missing = r##"<hkobject name="#c" class="hkbStateMachine"><hkparam name="states">#x</hkparam></hkobject>"##;
        let cases = [
            (
                xml(r##"<hkobject name="#c" class="hkbStateMachine"/>"##),
                "the root does not reach #c",
            ),
            (xml(missing), "#c points to #x, which does not exist"),
            (
                xml("").replace("hkRootLevelContainer", "hkbStateMachine"),
                "there is no hkRootLevelContainer",
            ),
        ];
        for (xml, message) in cases {
            let mut document = read_xml(&xml).unwrap();
            let before = write_xml(&document).unwrap();
            assert_eq!(assign_ids(&mut document).unwrap_err().to_string(), message);
            assert_eq!(write_xml(&document).unwrap(), before);
        }
    }
}
