//! Classes of one Havok version -> the classes with the same names of another version.
use crate::{
    document::{Document, Object},
    value::Value,
};
use core::fmt;
use hkx_schema::{Class, EnumRef, Field, PointerSize, Schema, Shape};
use std::collections::BTreeSet;

/// The other version does not have these classes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConvertError {
    /// e.g. `hk2014`
    pub schema: &'static str,
    pub classes: BTreeSet<&'static str>,
}

impl fmt::Display for ConvertError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} does not have the classes of the file:", self.schema)?;
        for class in &self.classes {
            write!(f, " {class}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ConvertError {}

/// A field with a value that the other version cannot hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Lost {
    pub class: &'static str,
    pub field: &'static str,
}

impl fmt::Display for Lost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.class, self.field)
    }
}

impl Document<'_> {
    /// Changes the Havok version, as far as the classes and fields have the same names. e.g. Skyrim -> Fallout 4
    ///
    /// - New fields have their default. See [`Value::default_of`].
    /// - Enums keep the name of their value, not the number.
    /// - Returns the fields that got lost. Fields that XML does not have are not in the list.
    ///
    /// This does not make the file work in the other game: the meaning of a field can be different.
    ///
    /// # Errors
    /// A class does not exist in the other version. The document is unchanged.
    pub fn convert_to(&mut self, schema: &'static Schema) -> Result<BTreeSet<Lost>, ConvertError> {
        let mut lost = BTreeSet::new();
        if self.schema.file_version == schema.file_version {
            return Ok(lost);
        }
        let classes = self.all_objects_mut().map(|object| object.class);
        let classes: BTreeSet<_> = classes
            .filter(|class| schema.find(class.name).is_none())
            .map(|class| class.name)
            .collect();
        if !classes.is_empty() {
            return Err(ConvertError {
                schema: schema.name,
                classes,
            });
        }

        for object in self.all_objects_mut() {
            if let Some(class) = schema.find(object.class.name) {
                let old = std::mem::replace(object, Object::new(class));
                object.fields = fields(old, class, &mut lost);
            }
        }
        self.schema = schema;
        self.header = self.header_for(match schema.has_x86 {
            true => self.header.pointer_size,
            false => PointerSize::Eight,
        });
        Ok(lost)
    }
}

fn fields<'a>(
    old: Object<'a>,
    class: &'static Class,
    lost: &mut BTreeSet<Lost>,
) -> Box<[Value<'a>]> {
    let mut new = Object::new(class);
    for (field, value) in old.class.fields.iter().zip(old.fields) {
        let is_default = field.ignored || value == Value::default_of(field);
        let slot = class.field(field.name).zip(new.get_mut(field.name));
        let is_kept = match slot {
            Some(((_, target), slot)) => match self::value(value, field, target, lost) {
                Some(value) => {
                    *slot = value;
                    true
                }
                None => false,
            },
            None => false,
        };
        if !is_kept && !is_default {
            lost.insert(Lost {
                class: old.class.name,
                field: field.name,
            });
        }
    }
    new.fields
}

/// `None`: the new field has another type, or not this value.
fn value<'a>(
    value: Value<'a>,
    from: &Field,
    to: &Field,
    lost: &mut BTreeSet<Lost>,
) -> Option<Value<'a>> {
    let is_one = |shape| shape == Shape::One;
    let has_same_shape = match (from.shape, to.shape) {
        (Shape::Fixed(from), Shape::Fixed(to)) => from == to,
        (Shape::Fixed(_), _) | (_, Shape::Fixed(_)) => false,
        // The kinds of arrays only differ in the file.
        (from, to) => is_one(from) == is_one(to),
    };
    if !has_same_shape {
        return None;
    }
    match value {
        Value::Array(items) => {
            let items = items.into_iter().map(|item| element(item, from, to, lost));
            items.collect::<Option<_>>().map(Value::Array)
        }
        value => element(value, from, to, lost),
    }
}

fn element<'a>(
    value: Value<'a>,
    from: &Field,
    to: &Field,
    lost: &mut BTreeSet<Lost>,
) -> Option<Value<'a>> {
    if let Value::Struct(old) = value {
        let (from, to) = (from.class?, to.class?);
        let old = Object {
            class: from,
            fields: old,
        };
        return (from.name == to.name).then(|| Value::Struct(fields(old, to, lost)));
    }
    let Some(number) = number(&value) else {
        return (from.kind == to.kind).then_some(value);
    };
    let number = match (from.names, to.names) {
        (Some(EnumRef::Enum(from)), Some(EnumRef::Enum(to))) => {
            match from.items.iter().find(|(_, item)| *item == number) {
                Some((name, _)) => to.items.iter().find(|(item, _)| item == name)?.1,
                None => number,
            }
        }
        _ => number,
    };
    let new = Value::from_bits(to.kind, number.cast_unsigned())?;
    (self::number(&new) == Some(number)).then_some(new)
}

/// `None`: this is no integer.
fn number(value: &Value<'_>) -> Option<i64> {
    Some(match *value {
        Value::I8(n) => n.into(),
        Value::I16(n) => n.into(),
        Value::I32(n) => n.into(),
        _ => value.bits()?.cast_signed(),
    })
}

#[cfg(all(test, feature = "hk2014"))]
mod tests {
    use super::*;
    use crate::{read_xml, write_xml};
    use hkx_schema::{HK2010, HK2014};

    const XML: &str = r##"
<hkobject name="#1" class="hkaSplineCompressedAnimation">
    <hkparam name="type">HK_SPLINE_COMPRESSED_ANIMATION</hkparam>
    <hkparam name="duration">1.5</hkparam>
    <hkparam name="data" numelements="3">1 2 3</hkparam>
</hkobject>
<hkobject name="#2" class="hkaAnimationBinding">
    <hkparam name="animation">#1</hkparam>
    <hkparam name="blendHint">ADDITIVE</hkparam>
</hkobject>"##;

    #[test]
    fn there_and_back() {
        let mut document = read_xml(XML).unwrap();
        let xml = write_xml(&document).unwrap();
        assert_eq!(document.convert_to(&HK2014), Ok(BTreeSet::new()));
        let hint = |document: &Document<'_>| {
            let (_, binding) = document.objects().nth(1).unwrap();
            binding.get("blendHint").unwrap().bits()
        };
        assert_eq!(hint(&document), Some(2));
        let xml_2014 = write_xml(&document).unwrap();
        assert!(xml_2014.contains("classversion=\"11\""));
        assert!(xml_2014.contains("HK_SPLINE_COMPRESSED_ANIMATION"));

        document.convert_to(&HK2010).unwrap();
        assert_eq!(hint(&document), Some(1));
        assert_eq!(write_xml(&document).unwrap(), xml);
    }

    #[test]
    fn missing_classes_and_fields() {
        let is_missing = |class: &&&Class| HK2014.find(class.name).is_none();
        let class = HK2010.classes().iter().find(is_missing).unwrap();
        let mut document = Document::new(&HK2010, crate::Header::skyrim_se());
        document.push("#1", Object::new(class));
        let error = document.convert_to(&HK2014).unwrap_err();
        assert!(error.to_string().ends_with(class.name), "{error}");
        assert_eq!(document.schema.name, "hk2010");
    }
}
