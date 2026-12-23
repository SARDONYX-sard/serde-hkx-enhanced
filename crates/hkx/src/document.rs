//! All objects of one file.
use crate::{bytes::header::Header, value::Value};
use core::fmt;
use hkx_schema::{Class, PointerSize, Schema};
use std::{borrow::Cow, collections::HashMap};

/// A Havok object: one `<hkobject name="...">` in XML.
#[derive(Debug, Clone, PartialEq)]
pub struct Object<'a> {
    pub class: &'static Class,
    /// Same order and length as [`Class::fields`].
    pub fields: Box<[Value<'a>]>,
}

impl<'a> Object<'a> {
    /// All fields have the value they have when they are missing in XML.
    #[must_use]
    pub fn new(class: &'static Class) -> Self {
        Self {
            class,
            fields: class.fields.iter().map(Value::default_of).collect(),
        }
    }

    /// Value of a field by its C++ name.
    #[must_use]
    pub fn get(&self, field: &str) -> Option<&Value<'a>> {
        let (index, _) = self.class.field(field)?;
        self.fields.get(index)
    }

    /// Value of a field by its C++ name.
    pub fn get_mut(&mut self, field: &str) -> Option<&mut Value<'a>> {
        let (index, _) = self.class.field(field)?;
        self.fields.get_mut(index)
    }
}

/// Refers to an object of a [`Document`]. It stays valid when the document is sorted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ObjId(u32);

/// All objects of one file.
#[derive(Debug, Clone)]
pub struct Document<'a> {
    pub schema: &'static Schema,
    pub header: Header,
    /// `ObjId` is the index.
    slots: Vec<Slot<'a>>,
    /// The order of the objects in the file.
    order: Vec<ObjId>,
}

#[derive(Debug, Clone)]
struct Slot<'a> {
    name: Name<'a>,
    /// `None`: something points here, but the file has no such object.
    object: Option<Object<'a>>,
}

/// Name of an object. e.g. `#0106`, `#amco$17`
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Name<'a> {
    Text(Cow<'a, str>),
    /// Objects in hkx have no name, so they are numbered.
    Number(u32),
    /// Target of a pointer that is not the start of an object, in bytes from the start of the data.
    Unresolved(u32),
}

impl fmt::Display for Name<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(name) => f.write_str(name),
            Self::Number(number) => write!(f, "#{number:04}"),
            Self::Unresolved(offset) => write!(f, "#unresolved_{offset:x}"),
        }
    }
}

impl<'a> Document<'a> {
    #[must_use]
    pub const fn new(schema: &'static Schema, header: Header) -> Self {
        Self {
            schema,
            header,
            slots: Vec::new(),
            order: Vec::new(),
        }
    }

    /// The header that the game's own files with these objects have. (little endian)
    #[must_use]
    pub fn header_for(&self, pointer_size: PointerSize) -> Header {
        let has_class = |name| self.objects().any(|(_, object)| object.class.name == name);
        let mut header = match self.schema.file_version {
            11 => Header::fallout4(),
            _ => Header::skyrim_se(),
        };
        header.pointer_size = pointer_size;
        // All animations and skeletons of Fallout 4 have these bytes, and no other file.
        if self.schema.file_version == 11 && has_class("hkaAnimationContainer") {
            header.predicates = Some(vec![20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        }
        header
    }

    /// Adds an object at the end.
    ///
    /// # Panics
    /// More than `u32::MAX` objects.
    pub fn push(&mut self, name: impl Into<Cow<'a, str>>, object: Object<'a>) -> ObjId {
        let id = self.reserve(Name::Text(name.into()));
        self.define(id, object);
        id
    }

    /// Adds a name without an object, so that pointers can refer to it before [`Document::define`].
    ///
    /// The caller must not give one name to two objects.
    ///
    /// # Panics
    /// More than `u32::MAX` objects.
    pub fn reserve(&mut self, name: Name<'a>) -> ObjId {
        #[expect(clippy::expect_used, reason = "Would need more than 200 GiB of slots")]
        let id = ObjId(u32::try_from(self.slots.len()).expect("too many objects"));
        self.slots.push(Slot { name, object: None });
        id
    }

    /// Sets the object of a name. If the name already has one, it is replaced.
    pub fn define(&mut self, id: ObjId, object: Object<'a>) {
        if let Some(slot) = self.slots.get_mut(id.index())
            && slot.object.replace(object).is_none()
        {
            self.order.push(id);
        }
    }

    /// Removes an object. Its name stays, because other objects may still point to it.
    pub fn remove(&mut self, id: ObjId) -> Option<Object<'a>> {
        let object = self.slots.get_mut(id.index())?.object.take()?;
        self.order.retain(|other| *other != id);
        Some(object)
    }

    /// `None`: a pointer to an object that the file does not have.
    #[must_use]
    pub fn get(&self, id: ObjId) -> Option<&Object<'a>> {
        self.slots.get(id.index())?.object.as_ref()
    }

    /// `None`: a pointer to an object that the file does not have.
    pub fn get_mut(&mut self, id: ObjId) -> Option<&mut Object<'a>> {
        self.slots.get_mut(id.index())?.object.as_mut()
    }

    /// Name for messages and XML.
    #[must_use]
    pub fn name(&self, id: ObjId) -> &Name<'a> {
        match self.slots.get(id.index()) {
            Some(slot) => &slot.name,
            None => &Name::Unresolved(u32::MAX), // `id` is from another document
        }
    }

    /// Name -> object, e.g. to find the target of a patch for `#0106`.
    #[must_use]
    pub fn ids_by_name(&self) -> HashMap<String, ObjId> {
        self.objects()
            .map(|(id, _)| (self.name(id).to_string(), id))
            .collect()
    }

    /// Objects in file order.
    pub fn objects(&self) -> impl Iterator<Item = (ObjId, &Object<'a>)> {
        self.order
            .iter()
            .filter_map(|id| Some((*id, self.get(*id)?)))
    }

    /// `hkRootLevelContainer`, or the first object if the file has none.
    #[must_use]
    pub fn root(&self) -> Option<ObjId> {
        let root = self
            .objects()
            .find(|(_, object)| object.class.name == "hkRootLevelContainer");
        match root {
            Some((id, _)) => Some(id),
            None => self.order.first().copied(),
        }
    }

    /// Number of names, with those that have no object. [`ObjId::index`] is always less.
    #[must_use]
    pub const fn slot_count(&self) -> usize {
        self.slots.len()
    }

    /// Changes the name of an object. Pointers follow, because they do not use names.
    ///
    /// The caller must not give one name to two objects.
    pub fn rename(&mut self, id: ObjId, name: Name<'a>) {
        if let Some(slot) = self.slots.get_mut(id.index()) {
            slot.name = name;
        }
    }

    /// All objects, also those that [`Self::set_order`] left out.
    pub(crate) fn all_objects_mut(&mut self) -> impl Iterator<Item = &mut Object<'a>> {
        self.slots
            .iter_mut()
            .filter_map(|slot| slot.object.as_mut())
    }

    /// Sets which objects the file has, and in which order.
    pub fn set_order(&mut self, order: Vec<ObjId>) {
        self.order = order;
    }
}

impl ObjId {
    /// For tables with one entry for each object. See [`Document::slot_count`].
    #[must_use]
    pub const fn index(self) -> usize {
        stdx::num::to_usize(self.0)
    }
}
