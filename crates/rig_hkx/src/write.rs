use crate::{
    WriteError,
    read::PAIRED,
    spline::{Encoded, MAX_FRAMES, encode},
};
use hkx::{
    Document, Header, Name, ObjId, Object, Value,
    schema::{HK2010, Schema},
};
use rig::{Animation, Skeleton, Transform};
use std::borrow::Cow;
use stdx::num;

/// An animation file for the game.
///
/// ```text
/// #0001 hkRootLevelContainer
///   #0002 hkaAnimationContainer
///     #0003 hkaSplineCompressedAnimation
///     #0004 hkaAnimationBinding
///   #0005 hkMemoryResourceContainer
/// ```
///
/// Write it with [`Document::header_for`].
///
/// # Errors
/// - The animation does not fit to the skeleton
/// - A number is not finite
pub fn write_animation(
    animation: &Animation,
    skeleton: &Skeleton,
    schema: &'static Schema,
) -> Result<Document<'static>, WriteError> {
    let tracks = animation.tracks();
    if tracks.len() != skeleton.bones.len() {
        return Err(WriteError::Tracks {
            bones: skeleton.bones.len(),
            tracks: tracks.len(),
        });
    }
    for (bone, track) in skeleton.bones.iter().zip(tracks) {
        if !track.iter().all(Transform::is_finite) {
            return Err(WriteError::NotFinite {
                bone: bone.name.clone(),
            });
        }
    }

    let mut document = Document::new(schema, Header::skyrim_se());
    let [root, container, spline, binding, resources] =
        [1, 2, 3, 4, 5].map(|number| document.reserve(Name::Text(format!("#{number:04}").into())));
    let object = |class, fields| build(schema, class, fields);

    let variant = |name: &'static str, class: &'static str, id| {
        Value::Struct([text(name), text(class), Value::Pointer(Some(id))].into())
    };
    let pointers = |id: ObjId| Value::Array(vec![Value::Pointer(Some(id))]);
    let root_object = object(
        "hkRootLevelContainer",
        vec![(
            "namedVariants",
            Value::Array(vec![
                variant(
                    "Merged Animation Container",
                    "hkaAnimationContainer",
                    container,
                ),
                variant("Resource Data", "hkMemoryResourceContainer", resources),
            ]),
        )],
    )?;
    document.define(root, root_object);
    document.define(
        container,
        object(
            "hkaAnimationContainer",
            vec![
                ("animations", pointers(spline)),
                ("bindings", pointers(binding)),
            ],
        )?,
    );
    let changes = animation.is_additive.then(|| changes(animation, skeleton));
    let tracks = match &changes {
        Some(changes) => changes.chunks_exact(animation.frame_count()),
        None => animation.tracks(),
    };
    let skeleton_name = match skeleton.bones.first() {
        Some(bone) => bone.name.clone(),
        None => String::new(),
    };
    let is_paired = skeleton_name == PAIRED;
    document.define(spline, spline_object(animation, tracks, is_paired, schema)?);
    document.define(
        binding,
        object(
            "hkaAnimationBinding",
            vec![
                ("originalSkeletonName", text(skeleton_name)),
                ("animation", Value::Pointer(Some(spline))),
                ("blendHint", blend_hint(animation, schema)),
            ],
        )?,
    );
    document.define(
        resources,
        object("hkMemoryResourceContainer", vec![("name", text(""))])?,
    );
    document.header = document.header_for(document.header.pointer_size);
    document.sort_for_bytes();
    Ok(document)
}

/// What an additive animation changes in the pose without an animation.
fn changes(animation: &Animation, skeleton: &Skeleton) -> Vec<Transform> {
    let bones = skeleton.bones.iter().zip(animation.tracks());
    bones
        .flat_map(|(bone, track)| track.iter().map(|key| bone.rest.difference(key)))
        .collect()
}

fn blend_hint(animation: &Animation, schema: &Schema) -> Value<'static> {
    Value::I8(match (animation.is_additive, schema.file_version) {
        (false, _) => 0,
        // `ADDITIVE`. It is 2 in newer versions, where 1 is `ADDITIVE_DEPRECATED`.
        (true, version) if version == HK2010.file_version => 1,
        (true, _) => 2,
    })
}

/// `is_paired`: the game reads where each of the actors stands from its track alone, and crashes without
/// `transformOffsets`. Its other animations do not have them.
fn spline_object<'t>(
    animation: &Animation,
    tracks: impl ExactSizeIterator<Item = &'t [Transform]> + Clone,
    is_paired: bool,
    schema: &'static Schema,
) -> Result<Object<'static>, WriteError> {
    let frames = animation.frame_count();
    let last_frame = frames.saturating_sub(1);
    let stride = MAX_FRAMES.saturating_sub(1);
    let blocks = last_frame.div_ceil(stride).max(1);
    let Encoded {
        data,
        block_offsets,
        float_block_offsets,
        transform_offsets,
    } = encode(tracks.clone(), blocks)?;

    // Exact, so that the last frame is at the end.
    let frame_duration = match last_frame {
        0 => 1.0 / animation.frame_rate(),
        _ => f64::from(animation.duration) / num::to_f64(last_frame),
    };
    let frame_duration = num::narrow(frame_duration);
    if !frame_duration.is_finite() || frame_duration <= 0.0 {
        return Err(WriteError::FrameRate(1.0 / frame_duration));
    }
    let block_duration = num::to_f32(stride) * frame_duration;

    let mut annotations = vec![Vec::new(); tracks.len()];
    for annotation in &animation.annotations {
        let track = match annotations.get(num::to_usize(annotation.track)) {
            Some(_) => num::to_usize(annotation.track),
            None => 0, // The game does not use the number. The event must not be lost.
        };
        if let Some(track) = annotations.get_mut(track) {
            track.push(Value::Struct(
                [Value::F32(annotation.time), text(annotation.text.clone())].into(),
            ));
        }
    }
    let annotations = annotations
        .into_iter()
        .map(|items| Value::Struct([text(""), Value::Array(items)].into()))
        .collect();

    let int = |n: usize| match i32::try_from(n) {
        Ok(n) => Ok(Value::I32(n)),
        Err(_) => Err(WriteError::TooLarge),
    };
    let pod = |offsets: Vec<u32>| {
        let bytes: Vec<u8> = offsets.iter().flat_map(|n| n.to_le_bytes()).collect();
        Value::Pod(bytes.into())
    };
    build(
        schema,
        "hkaSplineCompressedAnimation",
        vec![
            (
                "type",
                // `HK_SPLINE_COMPRESSED_ANIMATION`
                Value::I32(match schema.file_version == HK2010.file_version {
                    true => 5,
                    false => 3,
                }),
            ),
            ("duration", Value::F32(animation.duration)),
            ("numberOfTransformTracks", int(tracks.len())?),
            ("annotationTracks", Value::Array(annotations)),
            ("numFrames", int(frames)?),
            ("numBlocks", int(blocks)?),
            ("maxFramesPerBlock", int(MAX_FRAMES)?),
            (
                "maskAndQuantizationSize",
                int(tracks.len().saturating_mul(4))?,
            ),
            ("blockDuration", Value::F32(block_duration)),
            ("blockInverseDuration", Value::F32(1.0 / block_duration)),
            ("frameDuration", Value::F32(frame_duration)),
            ("blockOffsets", pod(block_offsets)),
            ("floatBlockOffsets", pod(float_block_offsets)),
            (
                "transformOffsets",
                pod(if is_paired {
                    transform_offsets
                } else {
                    Vec::new()
                }),
            ),
            ("data", Value::Pod(data.into())),
        ],
    )
}

fn text(text: impl Into<Cow<'static, str>>) -> Value<'static> {
    Value::String(Some(text.into()))
}

fn build(
    schema: &'static Schema,
    class: &'static str,
    fields: Vec<(&'static str, Value<'static>)>,
) -> Result<Object<'static>, WriteError> {
    let found = schema.find(class).ok_or(WriteError::Class(class))?;
    let mut object = Object::new(found);
    for (name, value) in fields {
        *object.get_mut(name).ok_or(WriteError::Class(class))? = value;
    }
    Ok(object)
}
