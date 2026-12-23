// SPDX-FileCopyrightText: 2011 figment
// SPDX-FileCopyrightText: SARDONYX
// SPDX-License-Identifier: BSD-3-Clause AND GPL-3.0-only
//
// Reference:
// - https://github.com/jgernandt/hkxcmd/tree/51260f796d1d19255936b2e35f33fa752391083a/Addins/ExportKF.cpp
use super::{LINEAR, QUADRATIC};
use rig::{Animation, Skeleton, Transform};
use std::collections::HashMap;
use stdx::num;

/// A KF file with one key on each frame, as hkxcmd writes it.
///
/// It has one scale for all axes, so only `x` is used.
///
/// Bones without a track are left out.
#[must_use]
pub fn write_kf(animation: &Animation, skeleton: &Skeleton) -> Vec<u8> {
    let bones = skeleton.bones.iter().zip(animation.tracks());
    let bone_count = bones.len();
    let has_text = !animation.annotations.is_empty();

    let mut strings = Strings::default();
    let sequence = sequence(&mut strings, animation, skeleton, bone_count, has_text);
    let text_keys = text_keys(&mut strings, animation);
    let data_size = sizes::data(animation.frame_count());

    let mut types = vec![
        "NiControllerSequence",
        "NiTransformInterpolator",
        "NiTransformData",
    ];
    let block_count = bone_count
        .saturating_mul(2)
        .saturating_add(1)
        .saturating_add(usize::from(has_text));
    if has_text {
        types.push("NiTextKeyExtraData");
    }

    let mut out = Vec::with_capacity(
        bone_count
            .saturating_mul(
                sizes::INTERPOLATOR
                    .saturating_add(data_size)
                    .saturating_add(64),
            )
            .saturating_add(sequence.len())
            .saturating_add(text_keys.len())
            .saturating_add(1024),
    );
    out.extend_from_slice(b"Gamebryo File Format, Version 20.2.0.7\n");
    out.extend_from_slice(&0x1402_0007u32.to_le_bytes());
    out.push(1); // little endian
    out.extend_from_slice(&11u32.to_le_bytes()); // user version
    push_len(&mut out, block_count);
    out.extend_from_slice(&83u32.to_le_bytes()); // Bethesda version
    out.extend_from_slice(&[1, 0].repeat(3)); // author, process script, export script

    let type_count = u16::try_from(types.len()).unwrap_or(u16::MAX);
    out.extend_from_slice(&type_count.to_le_bytes());
    for name in types {
        push_text(&mut out, name);
    }
    out.extend_from_slice(&0u16.to_le_bytes());
    for _ in 0..bone_count {
        out.extend_from_slice(&[1, 0, 2, 0]);
    }
    if has_text {
        out.extend_from_slice(&3u16.to_le_bytes());
    }
    push_len(&mut out, sequence.len());
    for _ in 0..bone_count {
        push_len(&mut out, sizes::INTERPOLATOR);
        push_len(&mut out, data_size);
    }
    if has_text {
        push_len(&mut out, text_keys.len());
    }

    push_len(&mut out, strings.list.len());
    let longest = strings.list.iter().map(|text| text.len()).max();
    push_len(&mut out, longest.unwrap_or_default());
    for text in strings.list {
        push_text(&mut out, text);
    }
    push_len(&mut out, 0); // groups

    out.extend_from_slice(&sequence);
    for (index, (bone, track)) in bones.enumerate() {
        push_floats(&mut out, bone.rest.position);
        push_floats(&mut out, wxyz(&bone.rest));
        push_scale(&mut out, &bone.rest);
        push_len(&mut out, interpolator_index(index).saturating_add(1));
        push_keys(&mut out, track, animation.duration);
    }
    if has_text {
        out.extend_from_slice(&text_keys);
    }
    push_len(&mut out, 1); // roots
    push_len(&mut out, 0);
    out
}

/// Bytes of blocks
mod sizes {
    pub const INTERPOLATOR: usize = 36;

    pub const fn data(frames: usize) -> usize {
        // Time and values of a rotation, a translation and a scale
        let frame = (4 + 16) + (4 + 12) + (4 + 4);
        // Number and type of the keys
        let heads = 3 * 8;
        frames.saturating_mul(frame).saturating_add(heads)
    }
}

const fn interpolator_index(bone: usize) -> usize {
    bone.saturating_mul(2).saturating_add(1)
}

/// See the reader for the layout.
fn sequence<'s>(
    strings: &mut Strings<'s>,
    animation: &'s Animation,
    skeleton: &'s Skeleton,
    bone_count: usize,
    has_text: bool,
) -> Vec<u8> {
    let mut out = Vec::new();
    strings.push(&mut out, "animation");
    push_len(&mut out, bone_count);
    push_len(&mut out, 0);
    for (index, bone) in skeleton.bones.iter().take(bone_count).enumerate() {
        push_len(&mut out, interpolator_index(index));
        out.extend_from_slice(&NONE); // controller
        out.push(0); // priority
        strings.push(&mut out, &bone.name);
        out.extend_from_slice(&NONE.repeat(4));
    }
    push_floats(&mut out, [1.0]); // weight
    match has_text {
        true => push_len(&mut out, interpolator_index(bone_count)),
        false => out.extend_from_slice(&NONE),
    }
    out.extend_from_slice(&2u32.to_le_bytes()); // stop at the end
    push_floats(&mut out, [1.0, 0.0, animation.duration]); // speed, start, stop
    out.extend_from_slice(&NONE.repeat(2)); // manager, root of the movement
    out.extend_from_slice(&[0; 2]);
    out
}

fn text_keys<'s>(strings: &mut Strings<'s>, animation: &'s Animation) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&NONE); // name
    push_len(&mut out, animation.annotations.len());
    for annotation in &animation.annotations {
        push_floats(&mut out, [annotation.time]);
        strings.push(&mut out, &annotation.text);
    }
    out
}

fn push_keys(out: &mut Vec<u8>, track: &[Transform], duration: f32) {
    let last = num::to_f64(track.len().saturating_sub(1)).max(1.0);
    let time = |frame| num::narrow(f64::from(duration) * num::to_f64(frame) / last);

    let push_head = |out: &mut Vec<u8>, kind: u32| {
        push_len(out, track.len());
        out.extend_from_slice(&kind.to_le_bytes());
    };
    push_head(out, QUADRATIC);
    for (frame, key) in track.iter().enumerate() {
        let [w, x, y, z] = wxyz(key);
        push_floats(out, [time(frame), w, x, y, z]);
    }
    push_head(out, LINEAR);
    for (frame, key) in track.iter().enumerate() {
        let [x, y, z] = key.position;
        push_floats(out, [time(frame), x, y, z]);
    }
    push_head(out, LINEAR);
    for (frame, key) in track.iter().enumerate() {
        push_floats(out, [time(frame)]);
        push_scale(out, key);
    }
}

/// A reference to nothing.
const NONE: [u8; 4] = [0xff; 4];

const fn wxyz(key: &Transform) -> [f32; 4] {
    let [x, y, z, w] = key.rotation;
    [w, x, y, z]
}

fn push_scale(out: &mut Vec<u8>, key: &Transform) {
    let [x, _, _] = key.scale;
    push_floats(out, [x]);
}

fn push_floats<const N: usize>(out: &mut Vec<u8>, floats: [f32; N]) {
    for float in floats {
        out.extend_from_slice(&float.to_le_bytes());
    }
}

fn push_len(out: &mut Vec<u8>, len: usize) {
    let len = u32::try_from(len).unwrap_or(u32::MAX);
    out.extend_from_slice(&len.to_le_bytes());
}

fn push_text(out: &mut Vec<u8>, text: &str) {
    push_len(out, text.len());
    out.extend_from_slice(text.as_bytes());
}

/// Each text is only once in the header.
#[derive(Default)]
struct Strings<'s> {
    list: Vec<&'s str>,
    indices: HashMap<&'s str, usize>,
}

impl<'s> Strings<'s> {
    /// Writes the number of the text.
    fn push(&mut self, out: &mut Vec<u8>, text: &'s str) {
        if text.is_empty() {
            out.extend_from_slice(&NONE);
            return;
        }
        let index = *self.indices.entry(text).or_insert_with(|| {
            self.list.push(text);
            self.list.len().saturating_sub(1)
        });
        push_len(out, index);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ErrorKind, read_kf};
    use rig::{Annotation, Bone};

    fn sample() -> (Animation, Skeleton) {
        let bone = |name: &str, parent| Bone {
            name: name.to_owned(),
            parent,
            rest: Transform::IDENTITY,
        };
        let skeleton = Skeleton {
            bones: vec![bone("Root", None), bone("Head", Some(0))],
        };
        let at = |x: f32| Transform {
            position: [x, 1.0, 2.0],
            rotation: [0.6, 0.0, 0.8, 0.0],
            scale: [2.0; 3],
        };
        let keys = [0.0, 1.0, 2.0, 5.0, 6.0, 7.0].map(at).to_vec();
        let hit = Annotation {
            time: 0.05,
            text: "HitFrame".to_owned(),
            track: 0,
        };
        let animation = Animation::new(2.0 / 30.0, 3, keys, vec![hit]).unwrap();
        (animation, skeleton)
    }

    #[test]
    fn round_trip() {
        let (animation, skeleton) = sample();
        let bytes = write_kf(&animation, &skeleton);
        assert_eq!(read_kf(&bytes, &skeleton, 30.0).unwrap(), animation);

        for end in 0..bytes.len() - 8 {
            assert!(read_kf(&bytes[..end], &skeleton, 30.0).is_err());
        }
    }

    #[test]
    fn errors() {
        let (animation, mut skeleton) = sample();
        let bytes = write_kf(&animation, &skeleton);
        for bone in &mut skeleton.bones {
            bone.name.push('2');
        }
        let error = read_kf(&bytes, &skeleton, 30.0).unwrap_err();
        assert_eq!(
            error.to_string(),
            "block 0 (`NiControllerSequence`): the animation is for another skeleton. \
             This one has no bone `Root`"
        );
        let error = read_kf(b"BSA", &skeleton, 30.0).unwrap_err();
        assert_eq!(error.kind, ErrorKind::NotNif);
    }
}
