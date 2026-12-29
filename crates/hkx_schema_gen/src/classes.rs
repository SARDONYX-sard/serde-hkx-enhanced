//! The class json files. See `docs/specification/class_json.md`
use crate::Result;
use serde::Deserialize;
use std::{collections::BTreeMap, fs, path::Path};

/// All classes of one Havok version, by name.
pub type Classes = BTreeMap<String, Class>;

/// C++ class
#[derive(Debug, Deserialize)]
pub struct Class {
    pub name: String,
    /// Tag files have it.
    pub version: u32,
    /// e.g. `0x13a39ba7`
    pub signature: String,
    pub size_x86: u32,
    pub size_x86_64: u32,
    pub parent: Option<String>,
    #[serde(default)]
    pub enums: Vec<Enum>,
    /// Without those of the parent.
    pub members: Vec<Member>,
}

#[derive(Debug, Deserialize)]
pub struct Enum {
    pub name: String,
    pub enum_item: Vec<EnumItem>,
}

#[derive(Debug, Deserialize)]
pub struct EnumItem {
    pub name: String,
    /// Larger than `i64`, because the json has both signed and unsigned values.
    pub value: i128,
}

#[derive(Debug, Deserialize)]
pub struct Member {
    pub name: String,
    pub class_ref: Option<String>,
    pub enum_ref: Option<String>,
    pub vtype: Type,
    /// The elements of an array, the integer of an enum, or the target of a pointer.
    pub vsubtype: Type,
    pub offset_x86: u32,
    pub offset_x86_64: u32,
    /// Length of a C array, or 0.
    pub arrsize: u32,
    /// Joined with `|`. e.g. `ALIGN_16|SERIALIZE_IGNORED`
    flags: String,
}

impl Member {
    pub fn is_ignored(&self) -> bool {
        self.flags
            .split('|')
            .any(|flag| flag == "SERIALIZE_IGNORED")
    }
}

/// See `docs/specification/hkx_types.md`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum Type {
    #[serde(rename = "TYPE_VOID")]
    Void,
    #[serde(rename = "TYPE_BOOL")]
    Bool,
    #[serde(rename = "TYPE_CHAR")]
    Char,
    #[serde(rename = "TYPE_INT8")]
    I8,
    #[serde(rename = "TYPE_UINT8")]
    U8,
    #[serde(rename = "TYPE_INT16")]
    I16,
    #[serde(rename = "TYPE_UINT16")]
    U16,
    #[serde(rename = "TYPE_INT32")]
    I32,
    #[serde(rename = "TYPE_UINT32")]
    U32,
    #[serde(rename = "TYPE_INT64")]
    I64,
    #[serde(rename = "TYPE_UINT64")]
    U64,
    #[serde(rename = "TYPE_REAL")]
    Real,
    #[serde(rename = "TYPE_VECTOR4")]
    Vector4,
    #[serde(rename = "TYPE_QUATERNION")]
    Quaternion,
    #[serde(rename = "TYPE_MATRIX3")]
    Matrix3,
    #[serde(rename = "TYPE_ROTATION")]
    Rotation,
    #[serde(rename = "TYPE_QSTRANSFORM")]
    QsTransform,
    #[serde(rename = "TYPE_MATRIX4")]
    Matrix4,
    #[serde(rename = "TYPE_TRANSFORM")]
    Transform,
    #[serde(rename = "TYPE_POINTER")]
    Pointer,
    #[serde(rename = "TYPE_FNPTR")]
    FnPtr,
    #[serde(rename = "TYPE_ARRAY")]
    Array,
    #[serde(rename = "TYPE_ENUM")]
    Enum,
    #[serde(rename = "TYPE_STRUCT")]
    Struct,
    #[serde(rename = "TYPE_SIMPLEARRAY")]
    SimpleArray,
    #[serde(rename = "TYPE_VARIANT")]
    Variant,
    #[serde(rename = "TYPE_CSTRING")]
    CString,
    #[serde(rename = "TYPE_ULONG")]
    Ulong,
    #[serde(rename = "TYPE_FLAGS")]
    Flags,
    #[serde(rename = "TYPE_HALF")]
    Half,
    #[serde(rename = "TYPE_STRINGPTR")]
    StringPtr,
    #[serde(rename = "TYPE_RELARRAY")]
    RelArray,
}

/// Reads all class json files of a directory.
///
/// # Errors
/// A file cannot be read or parsed.
pub fn read(dir: &Path) -> Result<Classes> {
    let mut classes = Classes::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_none_or(|extension| extension != "json") {
            continue;
        }
        let class: Class = match serde_json::from_str(&fs::read_to_string(&path)?) {
            Ok(class) => class,
            Err(error) => return Err(format!("{}: {error}", path.display()).into()),
        };
        // The dump of hk2014 has more versions of some classes, with wrong offsets.
        // e.g. `hkClass_5B0A250.json` with the name `hkClass`
        if path
            .file_stem()
            .is_some_and(|stem| stem == class.name.as_str())
        {
            classes.insert(class.name.clone(), class);
        }
    }
    Ok(classes)
}

/// The class and all its parents. The root is the first.
pub fn with_parents<'c>(classes: &'c Classes, name: &str) -> Vec<&'c Class> {
    let mut found = Vec::new();
    let mut next = classes.get(name);
    while let Some(class) = next {
        found.push(class);
        next = match &class.parent {
            Some(parent) => classes.get(parent),
            None => None,
        };
    }
    found.reverse();
    found
}
