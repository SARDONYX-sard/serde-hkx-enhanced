// SPDX-FileCopyrightText: 2021 kreny (64bit offsets from HKX2Library)
// SPDX-FileCopyrightText: SARDONYX
// SPDX-License-Identifier: GPL-3.0-or-later AND MIT
//! Havok class tables. See `docs/specification/class_json.md` for their origin.
//!
//! Everything here is `static` data that `hkx_schema_gen` writes from the class json files, plus lookups.
//! Classes refer to each other by `&'static Class`, so following a parent or a pointer target cannot fail.

use core::{
    cmp::Ordering,
    fmt,
    hash::{Hash, Hasher},
};

#[rustfmt::skip]
#[allow(non_upper_case_globals, clippy::unreadable_literal, reason = "Generated: names are the C++ ones")]
mod hk2010;

#[cfg(feature = "hk2014")]
#[rustfmt::skip]
#[allow(non_upper_case_globals, clippy::unreadable_literal, reason = "Generated: names are the C++ ones")]
mod hk2014;

/// All classes of one Havok version.
pub struct Schema {
    /// e.g. `hk2010`
    pub name: &'static str,
    /// `classversion` in XML, `file_version` in the hkx header.
    pub file_version: i32,
    /// `false`: there are only x64 files, so the x86 number of each [`Layout`] is 0.
    pub has_x86: bool,
    /// Sorted by name.
    classes: &'static [&'static Class],
}

/// Havok `hk_2010.2.0-r1`: Skyrim LE (x86) and SE (x64).
pub static HK2010: Schema = Schema {
    name: "hk2010",
    file_version: 8,
    has_x86: true,
    classes: hk2010::CLASSES,
};

/// Havok `hk_2014.1.0-r1`: Fallout 4 (x64).
#[cfg(feature = "hk2014")]
pub static HK2014: Schema = Schema {
    name: "hk2014",
    file_version: 11,
    has_x86: false,
    classes: hk2014::CLASSES,
};

/// All Havok versions of this build.
pub static SCHEMAS: &[&Schema] = &[
    &HK2010,
    #[cfg(feature = "hk2014")]
    &HK2014,
];

/// Not the classes: there are hundreds.
impl fmt::Debug for Schema {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Schema")
            .field("name", &self.name)
            .field("file_version", &self.file_version)
            .finish_non_exhaustive()
    }
}

impl Schema {
    /// `None`: this build does not have the version.
    #[must_use]
    pub fn of_file_version(file_version: i32) -> Option<&'static Self> {
        SCHEMAS
            .iter()
            .copied()
            .find(|schema| schema.file_version == file_version)
    }

    /// Finds a class by its C++ name. (case-sensitive)
    #[must_use]
    pub fn find(&self, name: &str) -> Option<&'static Class> {
        match self.classes.binary_search_by(|class| class.name.cmp(name)) {
            Ok(index) => self.classes.get(index).copied(),
            Err(_) => None,
        }
    }

    /// All classes, sorted by name.
    #[must_use]
    pub const fn classes(&self) -> &'static [&'static Class] {
        self.classes
    }

    /// Classes that inherit from `base`, directly or not. `base` itself is not included.
    pub fn subclasses(&self, base: &'static Class) -> impl Iterator<Item = &'static Class> {
        self.classes
            .iter()
            .copied()
            .filter(move |class| *class != base && class.is_a(base))
    }
}

/// A Havok class.
pub struct Class {
    pub name: &'static str,
    pub signature: u32,
    /// It tells apart classes of the same name with other members. Only tag files have it.
    pub version: u32,
    pub parent: Option<&'static Self>,
    pub size: Layout,
    /// Inherited fields first, in memory order.
    pub fields: &'static [Field],
}

impl Class {
    /// Is this `base`, or does it inherit from `base`?
    #[must_use]
    pub fn is_a(&'static self, base: &'static Self) -> bool {
        let mut current = Some(self);
        while let Some(class) = current {
            if class == base {
                return true;
            }
            current = class.parent;
        }
        false
    }

    /// Position in [`Class::fields`] and the field.
    #[must_use]
    pub fn field(&self, name: &str) -> Option<(usize, &'static Field)> {
        self.fields
            .iter()
            .enumerate()
            .find(|(_, field)| field.name == name)
    }
}

/// Each class is one `static`, so the address is its identity.
impl PartialEq for Class {
    fn eq(&self, other: &Self) -> bool {
        core::ptr::eq(self, other)
    }
}

impl Eq for Class {}

impl Hash for Class {
    fn hash<H: Hasher>(&self, state: &mut H) {
        core::ptr::from_ref(self).hash(state);
    }
}

/// By name.
impl Ord for Class {
    fn cmp(&self, other: &Self) -> Ordering {
        self.name.cmp(other.name)
    }
}

impl PartialOrd for Class {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Only the name: classes refer to each other in cycles.
impl fmt::Debug for Class {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Class").field(&self.name).finish()
    }
}

/// A member of a [`Class`].
#[derive(Debug)]
pub struct Field {
    pub name: &'static str,
    /// The stored type. For an array the type of its elements, for an enum its integer type.
    pub kind: Kind,
    pub shape: Shape,
    /// Position from the start of the object.
    pub offset: Layout,
    /// Size of one element.
    pub size: Layout,
    /// The class of a [`Kind::Struct`], or the one a [`Kind::Pointer`] must point to.
    ///
    /// `None` for a pointer: `void*`, the target can be anything.
    pub class: Option<&'static Class>,
    /// Names of the values, if the field is an enum or flags.
    pub names: Option<EnumRef>,
    /// `SERIALIZE_IGNORED`: in the binary, but only a comment in XML.
    pub ignored: bool,
}

/// How often a [`Field`] holds its [`Kind`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    One,
    /// C array inside the object. e.g. `hkBool[3]`
    Fixed(u32),
    /// `hkArray<T>`: pointer, size, capacity and flags.
    Array,
    /// `hkSimpleArray<T>`: pointer, size.
    SimpleArray,
    /// `hkRelArray<T>` (hk2014): `u16` size, `u16` offset from the field.
    RelArray,
}

/// Type of a value. See `docs/specification/hkx_types.md`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Unknown type. Only as element of ignored arrays (`hkArray<void>`).
    Void,
    Bool,
    Char,
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
    /// 4 bytes on x86, 8 bytes on x64.
    Ulong,
    F32,
    /// 16 bit float.
    Half,
    Vector4,
    Quaternion,
    Matrix3,
    Rotation,
    QsTransform,
    Matrix4,
    Transform,
    Pointer,
    /// `hkStringPtr` and `char*`
    String,
    Struct,
    /// `{ object, class }` pointers.
    Variant,
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Void => "void",
            Self::Bool => "hkBool",
            Self::Char => "hkChar",
            Self::I8 => "hkInt8",
            Self::U8 => "hkUint8",
            Self::I16 => "hkInt16",
            Self::U16 => "hkUint16",
            Self::I32 => "hkInt32",
            Self::U32 => "hkUint32",
            Self::I64 => "hkInt64",
            Self::U64 => "hkUint64",
            Self::Ulong => "hkUlong",
            Self::F32 => "hkReal",
            Self::Half => "hkHalf",
            Self::Vector4 => "hkVector4",
            Self::Quaternion => "hkQuaternion",
            Self::Matrix3 => "hkMatrix3",
            Self::Rotation => "hkRotation",
            Self::QsTransform => "hkQsTransform",
            Self::Matrix4 => "hkMatrix4",
            Self::Transform => "hkTransform",
            Self::Pointer => "pointer",
            Self::String => "hkStringPtr",
            Self::Struct => "struct",
            Self::Variant => "hkVariant",
        })
    }
}

/// Names of an integer field.
#[derive(Debug, Clone, Copy)]
pub enum EnumRef {
    /// One of the values.
    Enum(&'static Enum),
    /// Any combination of the values, and other bits.
    Flags(&'static Enum),
}

/// C++ enum.
#[derive(Debug)]
pub struct Enum {
    pub name: &'static str,
    pub items: &'static [(&'static str, i64)],
}

/// A number that depends on the pointer size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub x86: u32,
    pub x64: u32,
}

impl Layout {
    #[must_use]
    pub const fn get(self, pointer: PointerSize) -> u32 {
        match pointer {
            PointerSize::Four => self.x86,
            PointerSize::Eight => self.x64,
        }
    }
}

/// Bytes of a pointer in the hkx file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PointerSize {
    /// x86. e.g. Skyrim LE
    Four,
    /// x64. e.g. Skyrim SE
    Eight,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_are_sorted_and_found() {
        for schema in SCHEMAS {
            assert!(schema.classes.is_sorted_by(|a, b| a.name < b.name));
            for class in schema.classes {
                assert_eq!(schema.find(class.name), Some(*class));
            }
        }
        assert_eq!(HK2010.find("hkbnode"), None);
    }

    #[test]
    fn inheritance() {
        let find = |name| HK2010.find(name).unwrap();
        let generator = find("hkbGenerator");
        assert!(find("hkbClipGenerator").is_a(generator));
        assert!(generator.is_a(generator));
        assert!(!find("hkbModifier").is_a(generator));

        let subclasses: Vec<_> = HK2010.subclasses(generator).collect();
        assert!(subclasses.contains(&find("hkbStateMachine")));
        assert!(!subclasses.contains(&generator));
    }

    /// Fields must not overlap and must end inside the class.
    #[test]
    fn fields_fit_in_their_class() {
        let classes = SCHEMAS
            .iter()
            .flat_map(|schema| schema.classes.iter().map(|class| (schema.has_x86, class)));
        for (has_x86, class) in classes {
            for pointer in [PointerSize::Four, PointerSize::Eight] {
                if pointer == PointerSize::Four && !has_x86 {
                    assert_eq!(class.size.x86, 0);
                    continue;
                }
                let mut free_from = 0_u32;
                for field in class.fields {
                    let ptr = match pointer {
                        PointerSize::Four => 4,
                        PointerSize::Eight => 8,
                    };
                    let count = match field.shape {
                        Shape::One => 1,
                        Shape::Fixed(count) => count,
                        Shape::Array | Shape::SimpleArray | Shape::RelArray => 0,
                    };
                    let size = match field.shape {
                        Shape::One | Shape::Fixed(_) => {
                            field.size.get(pointer).checked_mul(count).unwrap()
                        }
                        Shape::Array => ptr + 8,
                        Shape::SimpleArray => ptr + 4,
                        Shape::RelArray => 4,
                    };
                    let offset = field.offset.get(pointer);
                    let name = (class.name, field.name, pointer);
                    assert!(offset >= free_from, "{name:?} overlaps the field before it");
                    free_from = offset.checked_add(size).unwrap();
                    assert!(free_from <= class.size.get(pointer), "{name:?} is too long");
                }
            }
        }
    }

    #[test]
    fn structs_have_a_class() {
        for class in SCHEMAS.iter().flat_map(|schema| schema.classes) {
            for field in class.fields {
                if field.kind == Kind::Struct {
                    let target = field.class.unwrap();
                    assert_eq!(field.size, target.size, "{}.{}", class.name, field.name);
                }
            }
        }
    }
}
