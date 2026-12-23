// SPDX-FileCopyrightText: 2011 figment
// SPDX-FileCopyrightText: SARDONYX
// SPDX-License-Identifier: BSD-3-Clause AND GPL-3.0-only
//
// Reference:
// - https://github.com/jgernandt/hkxcmd/tree/51260f796d1d19255936b2e35f33fa752391083a/Addins/ConvertKF.cpp
// - https://github.com/niftools/nifxml/blob/develop/nif.xml (`NiControllerSequence` and its blocks)
use super::{CONSTANT, EULER, LINEAR, QUADRATIC, TENSION};
use crate::{
    error::{Error, ErrorKind},
    input::{Block, File, ReadNif, Result},
};
use rig::{
    Animation, Annotation, Quat, Skeleton, Transform, lerp, nlerp, normalize, quat_from_euler_xyz,
};
use std::collections::HashMap;
use stdx::{Reader, num};

/// The bones of `skeleton` in the animation, about `frame_rate` times in each second.
///
/// Bones that are not in the file keep their rest pose. All keys are connected with straight lines.
///
/// # Errors
/// - The file is no KF file of Skyrim, or broken
/// - It has no bone of the skeleton
pub fn read_kf(
    bytes: &[u8],
    skeleton: &Skeleton,
    frame_rate: f64,
) -> std::result::Result<Animation, Error> {
    let file = File::read(bytes)?;
    let mut sequences = file
        .blocks()
        .filter(|block| block.name == "NiControllerSequence");
    let block = sequences
        .next()
        .ok_or(ErrorKind::Missing("`NiControllerSequence`"))?;
    if sequences.next().is_some() {
        return Err(ErrorKind::Invalid("there are two animations in the file").into());
    }
    let sequence = Sequence::read(block.reader()).map_err(|kind| block.error(kind))?;

    let [start, stop] = [sequence.start, sequence.stop].map(f64::from);
    let duration = stop - start;
    let frames = rig::frame_count(duration, frame_rate)
        .ok_or_else(|| block.error(ErrorKind::Invalid("the time range is not valid")))?;
    let last = num::to_f64(frames.saturating_sub(1)).max(1.0);
    let times: Vec<f32> = (0..frames)
        .map(|frame| num::narrow(start + duration * num::to_f64(frame) / last))
        .collect();

    let bones: HashMap<&str, usize> = skeleton
        .bones
        .iter()
        .enumerate()
        .map(|(index, bone)| (bone.name.as_str(), index))
        .collect();
    let mut keys: Vec<Transform> = skeleton
        .bones
        .iter()
        .flat_map(|bone| std::iter::repeat_n(bone.rest, frames))
        .collect();
    let mut is_known = false;
    for link in &sequence.links {
        let Some(bone) = bones.get(file.string(link.bone)) else {
            continue;
        };
        is_known = true;
        let Some(interpolator) = file.block(link.interpolator) else {
            continue;
        };
        if interpolator.name == "NiTransformInterpolator"
            && let Some(track) = keys.chunks_exact_mut(frames).nth(*bone)
        {
            read_track(&file, interpolator, &times, track)?;
        }
    }
    if !is_known {
        let bone = sequence.links.first().map(|link| file.string(link.bone));
        let bone = bone.unwrap_or_default().to_owned();
        return Err(block.error(ErrorKind::OtherSkeleton { bone }));
    }

    let annotations = match file.block(sequence.text_keys) {
        Some(block) => read_annotations(&file, block.reader(), sequence.start)
            .map_err(|kind| block.error(kind))?,
        None => Vec::new(),
    };
    Animation::new(num::narrow(duration), frames, keys, annotations)
        .map_err(|_| ErrorKind::Invalid("the skeleton has no bones").into())
}

/// ```text
/// i32 string   name
/// u32 number of links, u32 unused
/// for each link:
///   i32 ref    interpolator, controller
///   u8         priority
///   i32 string bone, type of property, type of controller, id of controller, id of interpolator
/// f32          weight
/// i32 ref      text keys
/// u32          what happens at the end
/// f32          speed, start, stop
/// ...
/// ```
struct Sequence {
    links: Vec<Link>,
    text_keys: Option<usize>,
    start: f32,
    stop: f32,
}

struct Link {
    interpolator: Option<usize>,
    bone: Option<usize>,
}

impl Sequence {
    fn read(mut input: Reader<'_>) -> Result<Self> {
        const LINK: usize = 29;
        input.index()?;
        let count = input.count()?;
        input.skip(4)?;
        let mut links = Vec::new();
        for link in input.arrays::<LINK>(count)? {
            let mut link = Reader::new(link);
            let interpolator = link.index()?;
            link.skip(5)?; // controller, priority
            links.push(Link {
                interpolator,
                bone: link.index()?,
            });
        }
        input.skip(4)?; // weight
        let text_keys = input.index()?;
        input.skip(8)?; // end, speed
        let [start, stop] = input.floats()?;
        Ok(Self {
            links,
            text_keys,
            start,
            stop,
        })
    }
}

/// `i32 string name, u32 number of keys, for each key: f32 time, i32 string text`
fn read_annotations(file: &File<'_>, mut input: Reader<'_>, start: f32) -> Result<Vec<Annotation>> {
    input.index()?;
    let count = input.count()?;
    let mut keys = Reader::new(input.take_items(count, 8)?);
    (0..count)
        .map(|_| {
            let [time] = keys.floats()?;
            Ok(Annotation {
                time: time - start,
                text: file.string(keys.index()?).to_owned(),
                track: 0,
            })
        })
        .collect()
}

/// `NiTransformInterpolator`: translation, rotation (`w, x, y, z`), scale, i32 ref keys
fn read_track(
    file: &File<'_>,
    block: Block<'_, '_>,
    times: &[f32],
    track: &mut [Transform],
) -> std::result::Result<(), Error> {
    let read = |mut input: Reader<'_>| {
        let position = input.floats::<3>()?;
        let [w, x, y, z] = input.floats()?;
        let [scale] = input.floats()?;
        Ok((position, [x, y, z, w], scale, input.index()?))
    };
    let (position, rotation, scale, data) =
        read(block.reader()).map_err(|kind| block.error(kind))?;
    // Parts of the pose that are not set are the lowest number.
    let is_set = |numbers: &[f32]| numbers.iter().all(|n| *n > f32::MIN && n.is_finite());
    if is_set(&position) {
        for frame in &mut *track {
            frame.position = position;
        }
    }
    if is_set(&rotation) {
        let rotation = normalize(rotation);
        for frame in &mut *track {
            frame.rotation = rotation;
        }
    }
    if is_set(&[scale]) {
        for frame in &mut *track {
            frame.scale = [scale; 3];
        }
    }

    match file.block(data) {
        Some(data) if matches!(data.name, "NiTransformData" | "NiKeyframeData") => {
            read_keys(data.reader(), times, track).map_err(|kind| data.error(kind))
        }
        _ => Ok(()),
    }
}

/// ```text
/// u32 number of rotations, u32 type if there are any, rotations
/// group of translations
/// group of scales
/// ```
fn read_keys(mut input: Reader<'_>, times: &[f32], track: &mut [Transform]) -> Result<()> {
    let count = input.count()?;
    if count > 0 {
        let kind = input.u32()?;
        if kind == EULER {
            let angles = [
                Group::<1>::read(&mut input)?,
                Group::read(&mut input)?,
                Group::read(&mut input)?,
            ];
            if angles.iter().any(|group| !group.keys.is_empty()) {
                for (frame, time) in track.iter_mut().zip(times) {
                    let angles = angles.each_ref().map(|group| {
                        let [angle] = group.sample(*time, lerp).unwrap_or_default();
                        angle
                    });
                    frame.rotation = quat_from_euler_xyz(angles);
                }
            }
        } else {
            let group = Group::<4>::read_keys(&mut input, kind, count, false)?;
            let nlerp = |a: Quat, b: Quat, part| nlerp(xyzw(a), xyzw(b), part);
            for (frame, time) in track.iter_mut().zip(times) {
                if let Some(rotation) = group.sample(*time, nlerp) {
                    frame.rotation = rotation;
                }
            }
        }
    }

    let positions = Group::<3>::read(&mut input)?;
    let scales = Group::<1>::read(&mut input)?;
    for (frame, time) in track.iter_mut().zip(times) {
        if let Some(position) = positions.sample(*time, lerp) {
            frame.position = position;
        }
        if let Some([scale]) = scales.sample(*time, lerp) {
            frame.scale = [scale; 3];
        }
    }
    Ok(())
}

/// The file has `w` first.
const fn xyzw([w, x, y, z]: Quat) -> Quat {
    [x, y, z, w]
}

/// Values at some times, sorted by time.
struct Group<const N: usize> {
    kind: u32,
    keys: Vec<(f32, [f32; N])>,
}

impl<const N: usize> Group<N> {
    /// `u32 number of keys, u32 type if there are any, keys`
    fn read(input: &mut Reader<'_>) -> Result<Self> {
        let count = input.count()?;
        let kind = if count > 0 { input.u32()? } else { LINEAR };
        Self::read_keys(input, kind, count, true)
    }

    /// `f32 time, value`, and some more numbers that are not used
    fn read_keys(
        input: &mut Reader<'_>,
        kind: u32,
        count: usize,
        has_tangents: bool,
    ) -> Result<Self> {
        let numbers = match kind {
            QUADRATIC if has_tangents => N.saturating_mul(3),
            LINEAR | QUADRATIC | CONSTANT => N,
            TENSION => N.saturating_add(3),
            _ => return Err(ErrorKind::Invalid("the type of the keys is not known")),
        };
        let size = numbers.saturating_add(1).saturating_mul(4);
        let keys = input.take_items(count, size)?.chunks_exact(size);
        let keys: Result<Vec<_>> = keys
            .map(|key| {
                let mut key = Reader::new(key);
                let [time] = key.floats()?;
                Ok((time, key.floats()?))
            })
            .collect();
        Ok(Self { kind, keys: keys? })
    }

    /// `None` without keys.
    fn sample(
        &self,
        time: f32,
        blend: impl Fn([f32; N], [f32; N], f32) -> [f32; N],
    ) -> Option<[f32; N]> {
        let next = self.keys.partition_point(|(key, _)| *key <= time);
        let (before, after) = self.keys.split_at_checked(next)?;
        let ((start, from), (end, to)) = match (before.last(), after.first()) {
            (Some(from), Some(to)) => (from, to),
            (Some(key), None) | (None, Some(key)) => (key, key),
            (None, None) => return None,
        };
        // Always blend, because it also makes the length of rotations 1.
        let part = (time - start) / (end - start);
        let part = match self.kind != CONSTANT && part.is_finite() {
            true => part.clamp(0.0, 1.0),
            false => 0.0,
        };
        Some(blend(*from, *to, part))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn between_keys() {
        let mut group = Group {
            kind: LINEAR,
            keys: vec![(0.0, [0.0]), (1.0, [10.0])],
        };
        for (time, value) in [(-1.0, 0.0), (0.25, 2.5), (1.0, 10.0), (2.0, 10.0)] {
            assert_eq!(group.sample(time, lerp), Some([value]));
        }
        group.kind = CONSTANT;
        assert_eq!(group.sample(0.75, lerp), Some([0.0]));
        group.keys.clear();
        assert_eq!(group.sample(0.5, lerp), None);
    }
}
