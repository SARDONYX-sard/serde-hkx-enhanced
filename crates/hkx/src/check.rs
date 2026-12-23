//! Finds pointers that would crash the game.
use crate::{
    document::{Document, ObjId},
    place::Place,
    value::Value,
};
use core::fmt;
use hkx_schema::{Class, Field, Schema};

/// A pointer that is wrong, or that cannot be checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// The field with the pointer.
    pub place: Place,
    /// Name of the object it points to. e.g. `#0042`
    pub target: String,
    pub kind: ProblemKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProblemKind {
    /// The target is not an `expected` and does not inherit from it.
    WrongClass {
        expected: &'static Class,
        /// Classes that inherit from `expected`, sorted by name.
        others: Vec<&'static Class>,
        actual: &'static Class,
    },
    /// The file has no such object.
    Missing,
    /// `void*`: the class tables do not know what it should point to.
    Untyped { actual: &'static Class },
}

impl Problem {
    /// `false`: only a note.
    #[must_use]
    pub const fn is_error(&self) -> bool {
        !matches!(self.kind, ProblemKind::Untyped { .. })
    }
}

impl fmt::Display for Problem {
    /// e.g. `#0010 hkbStateMachineStateInfo.generator -> #0042: expected hkbGenerator,
    /// [hkbClipGenerator, ... 24 more], but got hkbTimerModifier`
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        /// The full list of `hkReferencedObject` has hundreds of classes.
        const SHOWN: usize = 3;

        write!(f, "{} -> {}: ", self.place, self.target)?;
        match &self.kind {
            ProblemKind::WrongClass {
                expected,
                others,
                actual,
            } => {
                write!(f, "expected {}", expected.name)?;
                if !others.is_empty() {
                    let shown: Vec<_> = others.iter().take(SHOWN).map(|c| c.name).collect();
                    write!(f, ", [{}", shown.join(", "))?;
                    match others.len().saturating_sub(SHOWN) {
                        0 => f.write_str("]")?,
                        more => write!(f, ", ... {more} more]")?,
                    }
                }
                write!(f, ", but got {}", actual.name)
            }
            ProblemKind::Missing => f.write_str("the object does not exist"),
            ProblemKind::Untyped { actual } => {
                write!(f, "void* to {}, the type is not known", actual.name)
            }
        }
    }
}

impl Document<'_> {
    /// Checks the targets of all pointers.
    #[must_use]
    pub fn check(&self) -> Vec<Problem> {
        let mut problems = Vec::new();
        for (id, object) in self.objects() {
            let mut walk = Walk {
                document: self,
                object: id,
                class: object.class,
                place: Place::default(),
                problems: &mut problems,
            };
            walk.fields(object.class, &object.fields);
        }
        problems
    }
}

struct Walk<'d, 'a, 'p> {
    document: &'d Document<'a>,
    object: ObjId,
    class: &'static Class,
    /// Steps from the outside to the inside.
    place: Place,
    problems: &'p mut Vec<Problem>,
}

impl Walk<'_, '_, '_> {
    fn fields(&mut self, class: &'static Class, values: &[Value<'_>]) {
        for (field, value) in class.fields.iter().zip(values) {
            self.place.enter_field(field.name);
            self.value(field, value);
            self.place.leave();
        }
    }

    fn value(&mut self, field: &'static Field, value: &Value<'_>) {
        match value {
            Value::Pointer(Some(target)) => self.pointer(field.class, *target),
            Value::Variant { object, class } => {
                for target in [object, class].into_iter().flatten() {
                    if self.document.get(*target).is_none() {
                        self.report(*target, ProblemKind::Missing);
                    }
                }
            }
            Value::Struct(values) => {
                if let Some(class) = field.class {
                    self.fields(class, values);
                }
            }
            Value::Array(values) => {
                for (index, value) in values.iter().enumerate() {
                    self.place.enter_index(index);
                    self.value(field, value);
                    self.place.leave();
                }
            }
            _ => {}
        }
    }

    fn pointer(&mut self, expected: Option<&'static Class>, target: ObjId) {
        let Some(object) = self.document.get(target) else {
            self.report(target, ProblemKind::Missing);
            return;
        };
        let actual = object.class;
        match expected {
            Some(expected) if actual.is_a(expected) => {}
            Some(expected) => {
                let kind = wrong_class(self.document.schema, expected, actual);
                self.report(target, kind);
            }
            None => self.report(target, ProblemKind::Untyped { actual }),
        }
    }

    fn report(&mut self, target: ObjId, kind: ProblemKind) {
        let mut place = self.place.clone().reversed();
        place.object = self.document.name(self.object).to_string();
        place.class = self.class.name;
        self.problems.push(Problem {
            place,
            target: self.document.name(target).to_string(),
            kind,
        });
    }
}

fn wrong_class(schema: &Schema, expected: &'static Class, actual: &'static Class) -> ProblemKind {
    ProblemKind::WrongClass {
        expected,
        others: schema.subclasses(expected).collect(),
        actual,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Header, Object};
    use hkx_schema::HK2010;

    fn object(class: &str) -> Object<'static> {
        Object::new(HK2010.find(class).unwrap())
    }

    /// `#0001 hkbStateMachine { states: [#0002] }`, `#0002 hkbStateMachineStateInfo { generator }`
    fn document(generator: &str) -> Document<'static> {
        let mut document = Document::new(&HK2010, Header::skyrim_se());
        let machine = document.push("#0001", object("hkbStateMachine"));
        let state = document.push("#0002", object("hkbStateMachineStateInfo"));
        let generator = document.push("#0003", object(generator));

        let machine = document.get_mut(machine).unwrap();
        *machine.get_mut("states").unwrap() = Value::Array(vec![Value::Pointer(Some(state))]);
        let state = document.get_mut(state).unwrap();
        *state.get_mut("generator").unwrap() = Value::Pointer(Some(generator));
        document
    }

    #[test]
    fn subclasses_are_accepted() {
        assert_eq!(document("hkbGenerator").check(), []);
        assert_eq!(document("hkbClipGenerator").check(), []);
    }

    #[test]
    fn wrong_class_is_an_error() {
        let problems = document("hkbTimerModifier").check();
        let [problem] = problems.as_slice() else {
            panic!("{problems:?}");
        };
        assert!(problem.is_error());
        let message = problem.to_string();
        assert!(
            message.starts_with(
                "#0002 hkbStateMachineStateInfo.generator -> #0003: expected hkbGenerator, [BGSGamebryoSequenceGenerator, "
            ),
            "{message}"
        );
        assert!(
            message.ends_with(" more], but got hkbTimerModifier"),
            "{message}"
        );
    }

    #[test]
    fn missing_object_is_an_error() {
        let mut document = document("hkbClipGenerator");
        let ghost = document.reserve(crate::document::Name::Text("#0099".into()));
        let machine = document.root().unwrap();
        *document
            .get_mut(machine)
            .unwrap()
            .get_mut("states")
            .unwrap() = Value::Array(vec![Value::Pointer(None), Value::Pointer(Some(ghost))]);

        let messages: Vec<_> = document.check().iter().map(ToString::to_string).collect();
        assert_eq!(
            messages,
            ["#0001 hkbStateMachine.states[1] -> #0099: the object does not exist"]
        );
    }

    #[test]
    fn untyped_pointer_is_a_note() {
        let mut document = document("hkbClipGenerator");
        let machine = document.root().unwrap();
        let object = document.get_mut(machine).unwrap();
        let (index, _) = object
            .class
            .fields
            .iter()
            .enumerate()
            .find(|(_, field)| field.kind == hkx_schema::Kind::Pointer && field.class.is_none())
            .unwrap();
        *object.fields.get_mut(index).unwrap() = Value::Pointer(Some(machine));

        let problems = document.check();
        assert_eq!(problems.len(), 1);
        assert!(problems.iter().all(|problem| !problem.is_error()));
    }
}
