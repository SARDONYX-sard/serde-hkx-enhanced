//! Finds the first difference of two documents.
use crate::{
    document::{Document, ObjId},
    place::Place,
    value::{Value, pod},
    xml::{half_to_f32, math_rows, write::element_text},
};
use core::fmt;
use hkx_schema::{Class, Field, Kind, Shape};
use std::{borrow::Cow, collections::HashMap};

/// Which differences count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Precision {
    /// Every bit.
    Exact,
    /// Only what XML can hold: it has 6 decimal places, no `SERIALIZE_IGNORED` fields, and not the fourth
    /// number of the rows of some math types.
    Xml,
}

/// The first value that is not the same.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Difference {
    /// In the left document. `None`: the documents do not have the same number of objects.
    pub place: Option<Place>,
    pub left: String,
    pub right: String,
}

impl fmt::Display for Difference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(place) = &self.place {
            writeln!(f, "{place}:")?;
        }
        write!(f, "  - {}\n  + {}", self.left, self.right)
    }
}

/// Compares the objects in document order. Their names can be different.
///
/// `None`: the documents are the same.
#[must_use]
pub fn compare(
    left: &Document<'_>,
    right: &Document<'_>,
    precision: Precision,
) -> Option<Difference> {
    let mut comparer = Comparer {
        left: Side::new(left),
        right: Side::new(right),
        precision,
        place: Place::default(),
    };
    match comparer.documents() {
        Ok(()) => None,
        Err(difference) => Some(*difference),
    }
}

type Result = core::result::Result<(), Box<Difference>>;

struct Side<'d, 'a> {
    document: &'d Document<'a>,
    /// Object -> position in document order
    positions: HashMap<ObjId, usize>,
}

impl<'d, 'a> Side<'d, 'a> {
    fn new(document: &'d Document<'a>) -> Self {
        let positions = document
            .objects()
            .enumerate()
            .map(|(position, (id, _))| (id, position))
            .collect();
        Self {
            document,
            positions,
        }
    }

    fn name(&self, id: Option<ObjId>) -> String {
        match id {
            Some(id) => self.document.name(id).to_string(),
            None => "null".to_owned(),
        }
    }
}

struct Comparer<'d, 'a> {
    left: Side<'d, 'a>,
    right: Side<'d, 'a>,
    precision: Precision,
    /// Steps from the outside to the inside.
    place: Place,
}

impl Comparer<'_, '_> {
    fn documents(&mut self) -> Result {
        let (left, right) = (self.left.document, self.right.document);
        for ((id, left), (_, right)) in left.objects().zip(right.objects()) {
            self.place.object = self.left.document.name(id).to_string();
            self.place.class = left.class.name;
            if left.class != right.class {
                return self.differ(left.class.name, right.class.name);
            }
            self.fields(left.class, &left.fields, &right.fields)?;
        }
        let (left, right) = (self.left.positions.len(), self.right.positions.len());
        match left == right {
            true => Ok(()),
            false => Err(Box::new(Difference {
                place: None,
                left: format!("{left} objects"),
                right: format!("{right} objects"),
            })),
        }
    }

    #[cold]
    fn differ(&self, left: impl fmt::Display, right: impl fmt::Display) -> Result {
        Err(Box::new(Difference {
            place: Some(self.place.clone().reversed()),
            left: left.to_string(),
            right: right.to_string(),
        }))
    }

    fn fields(&mut self, class: &'static Class, left: &[Value<'_>], right: &[Value<'_>]) -> Result {
        for (field, (left, right)) in class.fields.iter().zip(left.iter().zip(right)) {
            if field.ignored && self.precision == Precision::Xml {
                continue;
            }
            self.place.enter_field(field.name);
            match field.shape {
                Shape::One => self.element(field, left, right)?,
                _ => self.array(field, left, right)?,
            }
            self.place.leave();
        }
        Ok(())
    }

    fn array(&mut self, field: &'static Field, left: &Value<'_>, right: &Value<'_>) -> Result {
        if let (Value::Pod(left), Value::Pod(right)) = (left, right)
            && left == right
        {
            return Ok(());
        }
        let (left, right) = (elements(field.kind, left), elements(field.kind, right));
        for (index, (left, right)) in left.iter().zip(&right).enumerate() {
            self.place.enter_index(index);
            self.element(field, left, right)?;
            self.place.leave();
        }
        match left.len() == right.len() {
            true => Ok(()),
            false => self.differ(
                format_args!("{} elements", left.len()),
                format_args!("{} elements", right.len()),
            ),
        }
    }

    fn element(&mut self, field: &'static Field, left: &Value<'_>, right: &Value<'_>) -> Result {
        let is_same = match (left, right) {
            (Value::Struct(left), Value::Struct(right)) => {
                return match field.class {
                    Some(class) => self.fields(class, left, right),
                    None => Ok(()),
                };
            }
            (Value::Pointer(left), Value::Pointer(right)) => return self.pointer(*left, *right),
            (
                Value::Variant { object, class },
                Value::Variant {
                    object: right_object,
                    class: right_class,
                },
            ) => {
                self.pointer(*object, *right_object)?;
                return self.pointer(*class, *right_class);
            }
            (Value::F32(left), Value::F32(right)) => self.is_same_real(*left, *right, f32::EPSILON),
            (Value::Half(left), Value::Half(right)) => {
                // 7 bits after the point
                let (left, right) = (half_to_f32(*left), half_to_f32(*right));
                self.is_same_real(left, right, 1.0 / 128.0)
            }
            (Value::Pod(left), Value::Pod(right)) => {
                left == right || self.is_same_math(field.kind, left, right)
            }
            (left, right) => left == right,
        };
        match is_same {
            true => Ok(()),
            false => self.differ(show(field, left), show(field, right)),
        }
    }

    fn pointer(&self, left: Option<ObjId>, right: Option<ObjId>) -> Result {
        let position = |side: &Side<'_, '_>, id| side.positions.get(&id).copied();
        let (left_name, right_name) = (self.left.name(left), self.right.name(right));
        let is_same = match (left, right) {
            (None, None) => true,
            (Some(left), Some(right)) => {
                match (position(&self.left, left), position(&self.right, right)) {
                    (Some(left), Some(right)) => left == right,
                    (None, None) => left_name == right_name,
                    _ => false,
                }
            }
            _ => false,
        };
        match is_same {
            true => Ok(()),
            false => self.differ(left_name, right_name),
        }
    }

    fn is_same_math(&self, kind: Kind, left: &[u8], right: &[u8]) -> bool {
        let Some(rows) = math_rows(kind) else {
            return false;
        };
        if self.precision == Precision::Exact || left.len() != right.len() {
            return false;
        }
        rows.iter()
            .zip(
                left.as_chunks::<16>()
                    .0
                    .iter()
                    .zip(right.as_chunks::<16>().0),
            )
            .all(|(columns, (left, right))| {
                reals(left)
                    .zip(reals(right))
                    .take(*columns)
                    .all(|(left, right)| self.is_same_real(left, right, f32::EPSILON))
            })
    }

    /// `precision`: of the type, relative to the number.
    fn is_same_real(&self, left: f32, right: f32, precision: f32) -> bool {
        /// Half of the last place in XML, and the error of reading it.
        const XML: f32 = 0.000_001;

        left.to_bits() == right.to_bits()
            || self.precision == Precision::Xml
                && (left.is_nan() && right.is_nan()
                    || (left - right).abs() <= XML.max(left.abs() * precision))
    }
}

fn reals(bytes: &[u8]) -> impl Iterator<Item = f32> {
    let (numbers, _) = bytes.as_chunks();
    numbers.iter().map(|number| f32::from_le_bytes(*number))
}

fn elements<'v, 'a>(kind: Kind, array: &'v Value<'a>) -> Vec<Cow<'v, Value<'a>>> {
    match (array, pod(kind)) {
        (Value::Array(values), _) => values.iter().map(Cow::Borrowed).collect(),
        (Value::Pod(bytes), Some(pod)) => bytes
            .chunks_exact(pod.size)
            .map(|element| Cow::Owned(Value::from_pod(kind, element).into_owned()))
            .collect(),
        _ => Vec::new(),
    }
}

/// XML text, or the bits when the text is not exact.
fn show(field: &Field, value: &Value<'_>) -> String {
    let text = element_text(field, value).unwrap_or_default();
    match value {
        Value::F32(real) => format!("{text} ({real:?})"),
        Value::String(Some(string)) => format!("{string:?}"),
        Value::String(None) => "null".to_owned(),
        _ => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{IdMaps, read_bytes, read_xml, write_bytes};

    fn text(name: &str, time: &str, events: &str) -> String {
        format!(
            r##"<hkobject name="{name}" class="hkbStateMachine">
<hkparam name="states">{name}</hkparam>
<hkparam name="wildcardTransitions">null</hkparam>
<hkparam name="eventToSendWhenStateOrTransitionChanges"><hkobject><hkparam name="id">{events}</hkparam></hkobject></hkparam>
</hkobject>
<hkobject name="{name}2" class="hkbClipGenerator"><hkparam name="cropStartAmountLocalTime">{time}</hkparam></hkobject>"##
        )
    }

    fn difference(left: &str, right: &str, precision: Precision) -> Option<String> {
        let (left, right) = (read_xml(left).unwrap(), read_xml(right).unwrap());
        compare(&left, &right, precision).map(|difference| difference.to_string())
    }

    #[test]
    fn names_do_not_count() {
        let (left, right) = (text("#a", "1.5", "3"), text("#b", "1.5", "3"));
        assert_eq!(difference(&left, &right, Precision::Exact), None);
    }

    #[test]
    fn the_place_of_the_difference_is_shown() {
        let (left, right) = (text("#a", "1.5", "3"), text("#a", "1.5", "4"));
        assert_eq!(
            difference(&left, &right, Precision::Xml).unwrap(),
            "#a hkbStateMachine.eventToSendWhenStateOrTransitionChanges.id:\n  - 3\n  + 4"
        );
        let null = left.replace("states\">#a", "states\">null");
        assert_eq!(
            difference(&left, &null, Precision::Xml).unwrap(),
            "#a hkbStateMachine.states[0]:\n  - #a\n  + null"
        );
        let short = left.replace("states\">#a", "states\">");
        assert_eq!(
            difference(&left, &short, Precision::Xml).unwrap(),
            "#a hkbStateMachine.states:\n  - 1 elements\n  + 0 elements"
        );
        let one = &left[..left.find("<hkobject name=\"#a2").unwrap()];
        assert_eq!(
            difference(&left, one, Precision::Xml).unwrap(),
            "  - 2 objects\n  + 1 objects"
        );
    }

    #[test]
    fn xml_has_six_decimal_places() {
        let (left, right) = (text("#a", "0.1234561", "3"), text("#a", "0.123456", "3"));
        assert_eq!(difference(&left, &right, Precision::Xml), None);
        assert!(difference(&left, &right, Precision::Exact).is_some());
        let far = text("#a", "0.12346", "3");
        assert!(difference(&left, &far, Precision::Xml).is_some());
    }

    #[test]
    fn numbers_from_bytes_and_from_xml_are_the_same() {
        let xml = r##"<hkobject name="#a" class="hkaSkeleton">
<hkparam name="parentIndices">-1 0 1</hkparam>
<hkparam name="referencePose">(1.0 2.0 3.0)(0.0 0.0 0.0 1.0)(1.0 1.0 1.0)</hkparam>
</hkobject>"##;
        let left = read_xml(xml).unwrap();
        let bytes = write_bytes(&left, &left.header, &IdMaps::default()).unwrap();
        let right = read_bytes(&bytes).unwrap();
        assert_eq!(compare(&left, &right, Precision::Exact), None);

        let other = xml.replace("0 1<", "0 2<");
        let other = read_xml(&other).unwrap();
        assert_eq!(
            compare(&right, &other, Precision::Exact)
                .unwrap()
                .to_string(),
            "#0001 hkaSkeleton.parentIndices[2]:\n  - 1\n  + 2"
        );
    }
}
