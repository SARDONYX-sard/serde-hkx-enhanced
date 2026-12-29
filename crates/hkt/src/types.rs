//! Classes and members, as a tag file describes them.
use havok_document::schema::{Class, Field, HK2010, Kind, Shape};
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

/// Type of a member. There are fewer than [`Kind`]s: e.g. all integers but those of one byte are `Int`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagKind {
    /// It has no value in the file.
    Void,
    Byte,
    Int,
    Real,
    Vec4,
    Vec8,
    Vec12,
    Vec16,
    /// Number of an object
    Ref,
    Struct,
    String,
}

impl TagKind {
    /// The number of each is its position.
    const ALL: [(Self, &'static str); 11] = [
        (Self::Void, "void"),
        (Self::Byte, "byte"),
        (Self::Int, "int"),
        (Self::Real, "real"),
        (Self::Vec4, "vec4"),
        (Self::Vec8, "vec8"),
        (Self::Vec12, "vec12"),
        (Self::Vec16, "vec16"),
        (Self::Ref, "ref"),
        (Self::Struct, "struct"),
        (Self::String, "string"),
    ];

    /// The name in XML
    pub fn name(self) -> &'static str {
        let found = Self::ALL.iter().find(|(kind, _)| *kind == self);
        found.map_or("", |(_, name)| *name)
    }

    pub fn of_name(name: &str) -> Option<Self> {
        let found = Self::ALL.iter().find(|(_, other)| *other == name);
        found.map(|(kind, _)| *kind)
    }

    pub fn number(self) -> usize {
        let found = Self::ALL.iter().position(|(kind, _)| *kind == self);
        found.unwrap_or_default()
    }

    pub fn of_number(number: usize) -> Option<Self> {
        Self::ALL.get(number).map(|(kind, _)| *kind)
    }

    /// How many reals it has. `None`: it is no vector.
    pub const fn reals(self) -> Option<usize> {
        Some(match self {
            Self::Vec4 => 4,
            Self::Vec8 => 8,
            Self::Vec12 => 12,
            Self::Vec16 => 16,
            _ => return None,
        })
    }

    const fn of(kind: Kind) -> Self {
        match kind {
            Kind::Void => Self::Void,
            Kind::Bool | Kind::Char | Kind::U8 => Self::Byte,
            Kind::I8
            | Kind::I16
            | Kind::U16
            | Kind::I32
            | Kind::U32
            | Kind::I64
            | Kind::U64
            | Kind::Ulong => Self::Int,
            Kind::F32 | Kind::Half => Self::Real,
            Kind::Vector4 | Kind::Quaternion => Self::Vec4,
            Kind::Matrix3 | Kind::Rotation | Kind::QsTransform => Self::Vec12,
            Kind::Matrix4 | Kind::Transform => Self::Vec16,
            Kind::Pointer | Kind::Variant => Self::Ref,
            Kind::Struct => Self::Struct,
            Kind::String => Self::String,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagShape {
    One,
    Array,
    /// An array with a fixed length
    Tuple(u32),
}

/// A member of a class in a tag file
#[derive(Debug, Clone, Copy)]
pub struct Member {
    /// Position in [`Class::fields`]
    pub index: usize,
    pub field: &'static Field,
    pub kind: TagKind,
    pub shape: TagShape,
    /// Name of the class of a [`TagKind::Ref`] or [`TagKind::Struct`]
    pub class: Option<&'static str>,
}

/// Arrays of structs that are arrays of pointers in a tag file: each element is an object.
const STRUCTS_AS_OBJECTS: [(&str, &str); 8] = [
    ("hkClass", "declaredEnums"),
    ("hkIndexedTransformSet", "indexMappings"),
    ("hkaAnimation", "annotationTracks"),
    ("hkaMeshBinding", "mappings"),
    ("hkpCompressedMeshShape", "chunks"),
    ("hkpCompressedMeshShape", "convexPieces"),
    ("hkpExtendedMeshShape", "shapesSubparts"),
    ("hkxAttributeHolder", "attributeGroups"),
];

impl Member {
    /// `owner`: the class that declares the field
    fn new(owner: &'static Class, index: usize, field: &'static Field, with_ignored: bool) -> Self {
        let are_objects =
            field.kind == Kind::Struct && STRUCTS_AS_OBJECTS.contains(&(owner.name, field.name));
        let is_void = field.ignored && !with_ignored;
        let kind = match (is_void, are_objects) {
            (true, _) => TagKind::Void,
            (false, true) => TagKind::Ref,
            (false, false) => TagKind::of(field.kind),
        };
        let shape = match field.shape {
            _ if is_void => TagShape::One,
            Shape::One => TagShape::One,
            Shape::Fixed(len) => TagShape::Tuple(len),
            Shape::Array | Shape::SimpleArray | Shape::RelArray => TagShape::Array,
        };
        let class = match kind {
            TagKind::Ref | TagKind::Struct => field.class.map(|class| match class.name {
                // `hkpEntity.motion`. The size is the only difference.
                "hkpMaxSizeMotion" => "hkpMotion",
                name => name,
            }),
            _ => None,
        };
        Self {
            index,
            field,
            kind,
            shape,
            class,
        }
    }
}

/// Members that the class itself declares
///
/// `with_ignored`: `SERIALIZE_IGNORED` fields have their type, and not `void`.
pub fn own_members(
    class: &'static Class,
    with_ignored: bool,
) -> impl DoubleEndedIterator<Item = Member> {
    let inherited = class.parent.map_or(0, |parent| parent.fields.len());
    let fields = class.fields.iter().enumerate().skip(inherited);
    fields.map(move |(index, field)| Member::new(class, index, field, with_ignored))
}

/// All members, those of the first parent first
pub fn members(class: &'static Class, with_ignored: bool) -> Vec<Member> {
    let mut members = Vec::with_capacity(class.fields.len());
    let mut classes = vec![class];
    let mut next = class.parent;
    while let Some(parent) = next {
        classes.push(parent);
        next = parent.parent;
    }
    for class in classes.into_iter().rev() {
        members.extend(own_members(class, with_ignored));
    }
    members
}

/// A class in a file that is read
#[derive(Debug)]
pub struct FileType {
    pub class: &'static Class,
    /// With those of the parents
    pub members: Vec<Member>,
}

/// The classes of a file that is read, in their order
#[derive(Debug, Default)]
pub struct FileTypes {
    types: Vec<Rc<FileType>>,
    by_name: HashMap<&'static str, usize>,
}

impl FileTypes {
    pub fn get(&self, index: usize) -> Option<&Rc<FileType>> {
        self.types.get(index)
    }

    pub fn find(&self, name: &str) -> Option<&Rc<FileType>> {
        self.get(*self.by_name.get(name)?)
    }

    /// Adds a class after its members.
    ///
    /// hkxcmd defines some classes twice. They are the same, because both are those of the class table.
    pub fn push(&mut self, new: FileType) {
        self.by_name.insert(new.class.name, self.types.len());
        self.types.push(Rc::new(new));
    }

    /// A class with the members of its parent, and without its own.
    pub fn new_type(
        &self,
        name: &str,
        version: i64,
        parent: Option<&str>,
    ) -> Result<FileType, String> {
        let Some(class) = HK2010.find(name) else {
            return Err(format!("unknown class `{name}`"));
        };
        let expected = class.version;
        if version != i64::from(expected) {
            return Err(format!(
                "`{name}` has version {version}, but only that of {} is supported: {expected}",
                HK2010.name
            ));
        }
        if parent != class.parent.map(|parent| parent.name) {
            let parent = parent.unwrap_or("no class");
            return Err(format!("`{name}` cannot inherit from {parent}"));
        }
        let members = match parent {
            Some(parent) => match self.find(parent) {
                Some(parent) => parent.members.clone(),
                None => return Err(format!("the parent `{parent}` must be before `{name}`")),
            },
            None => Vec::new(),
        };
        Ok(FileType { class, members })
    }
}

impl FileType {
    /// Adds a member that the class itself declares.
    pub fn add(
        &mut self,
        name: &str,
        kind: TagKind,
        shape: TagShape,
        class: Option<&str>,
    ) -> Result<(), String> {
        let owner = self.class.name;
        let mut candidates = own_members(self.class, false)
            .chain(own_members(self.class, true))
            .filter(|member| member.field.name == name)
            .peekable();
        let Some(index) = candidates.peek().map(|member| member.index) else {
            return Err(format!("`{owner}` has no member `{name}`"));
        };
        if self.members.iter().any(|other| other.index == index) {
            return Err(format!("the member `{owner}.{name}` comes twice"));
        }
        // The class of a pointer does not matter: `hkxc check` finds wrong ones.
        let member = candidates.find(|member| {
            member.kind == kind
                && member.shape == shape
                && (kind != TagKind::Struct || member.class == class)
        });
        match member {
            Some(member) => {
                self.members.push(member);
                Ok(())
            }
            None => Err(format!(
                "`{owner}.{name}` cannot be of the type `{}`",
                kind.name()
            )),
        }
    }
}

/// The classes that a file with these objects defines, in their order. Parents are before their children.
pub fn classes_to_define(
    objects: impl Iterator<Item = &'static Class>,
    with_ignored: bool,
) -> Vec<&'static Class> {
    // Not recursive: chains of pointers between classes can be long.
    enum Step {
        Class(&'static Class),
        /// The class itself, without its parent
        Own(&'static Class),
    }

    let mut defined = Vec::new();
    let mut is_defined = HashSet::new();
    let mut steps = Vec::new();
    for class in objects {
        steps.push(Step::Class(class));
        while let Some(step) = steps.pop() {
            match step {
                Step::Class(class) => {
                    if is_defined.contains(&class) {
                        continue;
                    }
                    steps.push(Step::Own(class));
                    if let Some(parent) = class.parent {
                        steps.push(Step::Class(parent));
                    }
                }
                Step::Own(class) => {
                    if !is_defined.insert(class) {
                        continue;
                    }
                    defined.push(class);
                    let targets = own_members(class, with_ignored)
                        .filter_map(|member| HK2010.find(member.class?));
                    steps.extend(targets.rev().map(Step::Class));
                }
            }
        }
    }
    defined
}
