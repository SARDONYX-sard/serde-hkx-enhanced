use crate::{ReadError, fields::Fields, spline::Block};
use havok_document::{Document, Value};
use rig::{Animation, Annotation, Skeleton, Transform};
use std::{borrow::Cow, collections::HashMap};
use stdx::num;

/// The first track of an animation for two actors.
pub(crate) const PAIRED: &str = "PairedRoot";
/// The names of all tracks of the second actor start with this.
///
/// The track with only this name places the actor in the scene.
const SECOND: &str = "2_";
/// Places the first actor in the scene.
const FIRST: &str = "NPC";

/// The animation of the bones of `skeleton`. Never empty.
///
/// There are two for a killmove, if both actors have this skeleton.
///
/// # Errors
/// - The document has no animation of a known kind
/// - The data is broken
/// - The animation is for two actors with other skeletons
pub fn read_animations(
    document: &Document<'_>,
    skeleton: &Skeleton,
) -> Result<Vec<Animation>, ReadError> {
    let find = |name| {
        document
            .objects()
            .map(|(_, object)| object)
            .find(|object| object.class.name == name)
            .map(Fields)
    };
    let (object, mut tracks) = if let Some(object) = find("hkaSplineCompressedAnimation") {
        (object, splines(object)?)
    } else if let Some(object) = find("hkaInterleavedUncompressedAnimation") {
        (object, uncompressed(object)?)
    } else {
        let mut classes = document.objects().map(|(_, object)| object.class);
        let base = document.schema.find("hkaAnimation");
        return Err(ReadError::NoAnimation {
            found: classes
                .find(|class| base.is_some_and(|base| class.is_a(base)))
                .map(|class| class.name),
        });
    };
    let Labels { names, annotations } = Labels::read(object)?;
    let duration = object.f32("duration")?.max(0.0);

    let actors = if names.first().is_some_and(|name| *name == PAIRED) {
        actors(&names, skeleton)?
    } else {
        // The names of the tracks are those of the exporter. The game goes by the numbers.
        let binding = find("hkaAnimationBinding");
        let mut bones = match binding {
            Some(binding) => binding.indices("transformTrackToBoneIndices")?,
            None => Vec::new(),
        };
        if bones.is_empty() {
            bones = (0..tracks.count).map(Some).collect();
        }
        let is_additive = binding
            .and_then(|binding| binding.0.get("blendHint"))
            .is_some_and(|hint| hint.bits() != Some(0));
        vec![Actor {
            bones,
            place: None,
            is_additive,
        }]
    };

    let in_order = match actors.as_slice() {
        [actor] => actor.is_in_order(&tracks, skeleton),
        _ => false,
    };
    let frames = tracks.frames;
    // The tracks are the bones for almost all animations, so there is no need for a copy.
    let mut own = in_order.then(|| std::mem::take(&mut tracks.keys));
    actors
        .iter()
        .map(|actor| {
            let keys = match own.take() {
                Some(mut keys) => {
                    let bones = keys.chunks_exact_mut(frames).zip(&skeleton.bones);
                    for (keys, bone) in bones {
                        for key in keys.iter_mut().filter(|key| !key.is_finite()) {
                            *key = bone.rest;
                        }
                    }
                    keys
                }
                None => actor.keys(&tracks, skeleton),
            };
            let mut animation = Animation::new(duration, frames, keys, annotations.clone())
                .map_err(|_| object.error("numberOfTransformTracks"))?;
            animation.is_additive = actor.is_additive;
            Ok(animation)
        })
        .collect()
}

/// All frames of the first track, then all of the second one, ...
struct Tracks {
    count: usize,
    /// Never 0
    frames: usize,
    keys: Vec<Transform>,
}

impl Tracks {
    fn get(&self, track: usize) -> Option<&[Transform]> {
        self.keys.chunks_exact(self.frames).nth(track)
    }
}

/// A wrong number in the file must not take all memory.
const MAX_KEYS: usize = 1 << 26;

fn splines(object: Fields<'_, '_>) -> Result<Tracks, ReadError> {
    let count = object.count("numberOfTransformTracks")?;
    let float_tracks = object.count("numberOfFloatTracks")?;
    let data = object.bytes("data")?;
    let (offsets, _) = object.bytes("blockOffsets")?.as_chunks();
    let last_block = offsets
        .len()
        .checked_sub(1)
        .ok_or_else(|| object.error("blockOffsets"))?;
    let frames = object.count("numFrames")?;
    let keys = count.saturating_mul(frames);
    if frames == 0 || keys > MAX_KEYS {
        return Err(object.error("numFrames"));
    }
    // The last frame of a block is also the first one of the next block.
    let stride = object
        .count("maxFramesPerBlock")?
        .checked_sub(1)
        .filter(|stride| *stride > 0)
        .ok_or_else(|| object.error("maxFramesPerBlock"))?;

    let mut keys = vec![Transform::IDENTITY; keys];
    for (block, offset) in offsets.iter().enumerate() {
        let error = |track, reason| ReadError::Spline {
            block,
            track,
            reason,
        };
        let offset = num::to_usize(u32::from_le_bytes(*offset));
        let data = data
            .get(offset..)
            .ok_or_else(|| object.error("blockOffsets"))?;
        let mut input = Block::new(data, count, float_tracks).map_err(|reason| error(0, reason))?;

        let start = block.saturating_mul(stride);
        let end = match block == last_block {
            true => frames,
            false => start.saturating_add(stride).min(frames),
        };
        for (track, keys) in keys.chunks_exact_mut(frames).enumerate() {
            let keys = keys.get_mut(start..end).unwrap_or_default();
            input
                .next_track(keys)
                .map_err(|reason| error(track, reason))?;
        }
    }
    Ok(Tracks {
        count,
        frames,
        keys,
    })
}

fn uncompressed(object: Fields<'_, '_>) -> Result<Tracks, ReadError> {
    let count = object.count("numberOfTransformTracks")?;
    // All tracks of the first frame, then all of the second one, ...
    let rows: Vec<Transform> = object.transforms("transforms")?.collect();
    let frames = match rows.len().checked_div(count) {
        Some(frames) if frames > 0 => frames,
        _ => return Err(object.error("transforms")),
    };
    let mut keys = Vec::with_capacity(rows.len());
    for track in 0..count {
        keys.extend(rows.iter().skip(track).step_by(count).take(frames));
    }
    Ok(Tracks {
        count,
        frames,
        keys,
    })
}

/// Text for each track.
struct Labels<'a> {
    names: Vec<Cow<'a, str>>,
    annotations: Vec<Annotation>,
}

impl<'a> Labels<'a> {
    fn read(object: Fields<'_, 'a>) -> Result<Self, ReadError> {
        const FIELD: &str = "annotationTracks";
        let tracks = object.structs(FIELD)?;
        let mut names = Vec::with_capacity(tracks.len());
        let mut annotations = Vec::new();
        for (index, track) in (0..).zip(tracks) {
            let [Value::String(name), Value::Array(items)] = track else {
                return Err(object.error(FIELD));
            };
            names.push(name.clone().unwrap_or_default());
            for item in items {
                let Value::Struct(item) = item else {
                    return Err(object.error(FIELD));
                };
                let [Value::F32(time), Value::String(text)] = &**item else {
                    return Err(object.error(FIELD));
                };
                if let Some(text) = text {
                    annotations.push(Annotation {
                        time: *time,
                        text: text.clone().into_owned(),
                        track: index,
                    });
                }
            }
        }
        Ok(Self { names, annotations })
    }
}

/// Which tracks move the bones.
struct Actor {
    /// The bone of each track
    bones: Vec<Option<usize>>,
    /// The track that places the actor in the scene
    place: Option<usize>,
    /// The tracks change the pose instead of replacing it.
    is_additive: bool,
}

impl Actor {
    /// Is each track the movement of the bone with the same number?
    fn is_in_order(&self, tracks: &Tracks, skeleton: &Skeleton) -> bool {
        let is_same = tracks.count == skeleton.bones.len() && !self.is_additive;
        is_same
            && self.place.is_none()
            && self.bones.iter().copied().eq((0..tracks.count).map(Some))
    }

    /// Bones without a track rest.
    fn keys(&self, tracks: &Tracks, skeleton: &Skeleton) -> Vec<Transform> {
        let mut keys: Vec<Transform> = skeleton
            .bones
            .iter()
            .flat_map(|bone| std::iter::repeat_n(bone.rest, tracks.frames))
            .collect();
        for (bone, track) in self
            .bones
            .iter()
            .zip(tracks.keys.chunks_exact(tracks.frames))
        {
            let bone = bone.and_then(|bone| keys.chunks_exact_mut(tracks.frames).nth(bone));
            for (key, to) in bone.into_iter().flatten().zip(track) {
                // The game's own files have NaN for bones that are hidden, e.g. `AnimObjectR`.
                if to.is_finite() {
                    *key = match self.is_additive {
                        true => key.then(to),
                        false => *to,
                    };
                }
            }
        }
        if let Some(place) = self.place.and_then(|place| tracks.get(place)) {
            for (root, place) in keys.iter_mut().zip(place) {
                *root = place.then(root);
            }
        }
        keys
    }
}

/// Of a killmove. The names of its tracks tell the bones.
fn actors(names: &[Cow<'_, str>], skeleton: &Skeleton) -> Result<Vec<Actor>, ReadError> {
    let bones: HashMap<&str, usize> = skeleton
        .bones
        .iter()
        .enumerate()
        .map(|(index, bone)| (bone.name.as_str(), index))
        .collect();

    let mut actors = Vec::with_capacity(2);
    let mut missing = None;
    for (is_second, place) in [(false, FIRST), (true, SECOND)] {
        let mut own = 0usize;
        let mut found = 0usize;
        let mut actor = Actor {
            bones: Vec::with_capacity(names.len()),
            place: names.iter().position(|name| *name == place),
            is_additive: false,
        };
        for name in names {
            let bone_name = match (name.strip_prefix(SECOND), is_second) {
                (Some(name), true) => name,
                (None, false) => name,
                _ => {
                    actor.bones.push(None);
                    continue;
                }
            };
            let bone = bones.get(bone_name).copied();
            own = own.saturating_add(1);
            match bone {
                Some(_) => found = found.saturating_add(1),
                None if bone_name != PAIRED && *name != place && missing.is_none() => {
                    missing = Some(bone_name);
                }
                None => {}
            }
            actor.bones.push(bone);
        }
        // The other one may be a creature with another skeleton that shares a few names.
        if found > 0 && found >= own.div_ceil(2) {
            actors.push(actor);
        }
    }
    if actors.is_empty() {
        return Err(ReadError::OtherSkeleton {
            bone: missing.unwrap_or(FIRST).to_owned(),
        });
    }
    Ok(actors)
}
