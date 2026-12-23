//! Animations as JSON, for scripts.
//!
//! ```json
//! {
//!   "duration": 1.5, "num_frames": 46, "num_tracks": 44,
//!   "frames": [{ "transforms": [{
//!     "transition": { "x": 0.0, "y": 0.0, "z": 0.0, "w": 0.0 },
//!     "quaternion": { "x": 0.0, "y": 0.0, "z": 0.0, "scaler": 1.0 },
//!     "scale": { "x": 1.0, "y": 1.0, "z": 1.0, "w": 0.0 }
//!   }] }],
//!   "annotations": [{ "track_index": 0, "time": 0.5, "text": "HitFrame" }]
//! }
//! ```
mod value;

use crate::{
    animation::{Animation, Annotation, Skeleton},
    math::Transform,
};
use core::fmt::{self, Display, Write as _};
use value::{Value, parse};

/// Why this is not the JSON of an animation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The text is not JSON.
    Syntax {
        offset: usize,
        expected: &'static str,
    },
    /// A member that is missing or has another type.
    Member {
        name: &'static str,
        expected: &'static str,
    },
    /// Not all frames have the same number of transforms, or there are none.
    Frames,
}

impl Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax { offset, expected } => {
                write!(f, "expected {expected} at byte {offset} of the JSON")
            }
            Self::Member { name, expected } => {
                write!(f, "expected `{name}` with {expected} in the JSON")
            }
            Self::Frames => f.write_str(
                "there are no `frames`, or they do not have the same number of `transforms`",
            ),
        }
    }
}

impl std::error::Error for Error {}

#[must_use]
pub fn write_animation(animation: &Animation) -> String {
    let (duration, frames) = (animation.duration, animation.frame_count());
    let mut out = String::from("{\n");
    // Writing to a `String` cannot fail.
    let _ = writeln!(out, "  \"duration\": {},", Number(duration));
    let _ = writeln!(out, "  \"num_frames\": {frames},");
    let _ = writeln!(out, "  \"num_tracks\": {},", animation.tracks().len());
    if animation.is_additive {
        out.push_str("  \"is_additive\": true,\n");
    }
    out.push_str("  \"frames\": ");
    push_list(&mut out, 0..frames, |out, frame| {
        out.push_str("{ \"transforms\": ");
        push_list(out, animation.frame(frame), push_transform);
        out.push_str(" }");
    });
    out.push_str(",\n  \"annotations\": ");
    push_annotations(&mut out, &animation.annotations);
    out.push_str("\n}\n");
    out
}

#[must_use]
pub fn write_annotations(annotations: &[Annotation]) -> String {
    let mut out = String::new();
    push_annotations(&mut out, annotations);
    out.push('\n');
    out
}

#[must_use]
pub fn write_skeleton(skeleton: &Skeleton) -> String {
    let mut out = String::from("{ \"bones\": ");
    push_list(&mut out, &skeleton.bones, |out, bone| {
        out.push_str("{ \"name\": ");
        push_text(out, &bone.name);
        let _ = match bone.parent {
            Some(parent) => write!(out, ", \"parent_index\": {parent}"),
            None => write!(out, ", \"parent_index\": -1"),
        };
        out.push_str(", \"reference_pose\": ");
        push_transform(out, &bone.rest);
        out.push_str(" }");
    });
    out.push_str(" }\n");
    out
}

/// Text of the numbers that JSON has.
struct Number(f32);

impl Display for Number {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0.is_finite() {
            true => write!(f, "{:?}", self.0),
            false => f.write_str("null"),
        }
    }
}

fn push_list<T>(
    out: &mut String,
    items: impl IntoIterator<Item = T>,
    push: impl Fn(&mut String, T),
) {
    out.push('[');
    for (index, item) in items.into_iter().enumerate() {
        out.push_str(if index == 0 { "\n" } else { ",\n" });
        push(out, item);
    }
    out.push(']');
}

fn push_transform(out: &mut String, transform: &Transform) {
    let [x, y, z] = transform.position.map(Number);
    let _ = write!(
        out,
        r#"{{ "transition": {{ "x": {x}, "y": {y}, "z": {z}, "w": 0.0 }}, "#
    );
    let [x, y, z, w] = transform.rotation.map(Number);
    let _ = write!(
        out,
        r#""quaternion": {{ "x": {x}, "y": {y}, "z": {z}, "scaler": {w} }}, "#
    );
    let [x, y, z] = transform.scale.map(Number);
    let _ = write!(
        out,
        r#""scale": {{ "x": {x}, "y": {y}, "z": {z}, "w": 0.0 }} }}"#
    );
}

fn push_annotations(out: &mut String, annotations: &[Annotation]) {
    push_list(out, annotations, |out, annotation| {
        let Annotation { time, text, track } = annotation;
        let time = Number(*time);
        let _ = write!(
            out,
            r#"{{ "track_index": {track}, "time": {time}, "text": "#
        );
        push_text(out, text);
        out.push_str(" }");
    });
}

fn push_text(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            '\0'..='\x1f' => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            _ => out.push(c),
        }
    }
    out.push('"');
}

/// # Errors
/// The text is not JSON, or has no animation.
pub fn read_animation(text: &str) -> Result<Animation, Error> {
    let value = parse(text)?;
    let frames = value.list("frames")?;
    let mut rows = Vec::with_capacity(frames.len());
    for frame in frames {
        rows.push(frame.list("transforms")?);
    }

    let bones = rows.first().map_or(0, |row| row.len());
    if rows.iter().any(|row| row.len() != bones) {
        return Err(Error::Frames);
    }
    let mut keys = Vec::new();
    for bone in 0..bones {
        for transform in rows.iter().filter_map(|row| row.get(bone)) {
            keys.push(read_transform(transform)?);
        }
    }
    let annotations = annotations_of(value.list("annotations")?)?;
    let mut animation = Animation::new(value.f32("duration")?, rows.len(), keys, annotations)
        .map_err(|_| Error::Frames)?;
    animation.is_additive = matches!(value.member("is_additive"), Ok(Value::Word("true")));
    Ok(animation)
}

/// # Errors
/// The text is not JSON, or has no annotations.
pub fn read_annotations(text: &str) -> Result<Vec<Annotation>, Error> {
    match parse(text)? {
        Value::List(list) => annotations_of(&list),
        _ => Err(Error::Syntax {
            offset: 0,
            expected: "a list",
        }),
    }
}

fn annotations_of(list: &[Value<'_>]) -> Result<Vec<Annotation>, Error> {
    let read = |value: &Value<'_>| {
        Ok(Annotation {
            time: value.f32("time")?,
            text: value.text("text")?,
            track: value.number("track_index")?,
        })
    };
    list.iter().map(read).collect()
}

fn read_transform(value: &Value<'_>) -> Result<Transform, Error> {
    let position = value.member("transition")?;
    let rotation = value.member("quaternion")?;
    let scale = value.member("scale")?;
    Ok(Transform {
        position: [position.f32("x")?, position.f32("y")?, position.f32("z")?],
        rotation: [
            rotation.f32("x")?,
            rotation.f32("y")?,
            rotation.f32("z")?,
            rotation.f32("scaler")?,
        ],
        scale: [scale.f32("x")?, scale.f32("y")?, scale.f32("z")?],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let keys = (0..6u8).map(|x| Transform {
            position: [f32::from(x) / 7.0, 1.0e-9, -3.0e20],
            ..Transform::IDENTITY
        });
        let annotation = Annotation {
            time: 0.1,
            text: "a \"b\"\\\n\u{1}日本".into(),
            track: 3,
        };
        let mut animation = Animation::new(0.1, 3, keys.collect(), vec![annotation]).unwrap();
        animation.is_additive = true;
        let text = write_animation(&animation);
        assert_eq!(read_animation(&text).unwrap(), animation, "{text}");

        let annotations = write_annotations(&animation.annotations);
        assert_eq!(
            read_annotations(&annotations).unwrap(),
            animation.annotations
        );
        assert_eq!(read_annotations("[]"), Ok(Vec::new()));
    }

    #[test]
    fn errors() {
        let error = |text| read_animation(text).unwrap_err().to_string();
        assert_eq!(error("{}"), "expected `frames` with a list in the JSON");
        assert_eq!(
            error(r#"{ "frames": 1"#),
            "expected `,` or `}` at byte 13 of the JSON"
        );
        assert!(
            error(r#"{ "frames": [], "annotations": [], "duration": 1 }"#).contains("no `frames`")
        );
        assert_eq!(
            read_annotations("{}").unwrap_err().to_string(),
            "expected a list at byte 0 of the JSON"
        );
    }
}
