#![allow(clippy::unwrap_used, clippy::panic, reason = "This is a test")]
use hkx::{
    Document, Header, IdMaps, Value, from_bytes,
    schema::{HK2010, PointerSize},
    to_bytes,
};
use rig::{Animation, Annotation, Bone, Skeleton, Transform, dot, quat_from_euler_xyz};
use rig_hkx::{WriteError, read_animations, write_animation};

fn skeleton() -> Skeleton {
    let bone = |name: &str, parent, x| Bone {
        name: name.to_owned(),
        parent,
        rest: Transform {
            position: [x, 0.0, 1.0],
            rotation: quat_from_euler_xyz([0.0, x / 10.0, 0.0]),
            ..Transform::IDENTITY
        },
    };
    Skeleton {
        bones: vec![bone("Root", None, 0.0), bone("Spine", Some(0), 5.0)],
    }
}

/// More frames than one block has.
fn animation() -> Animation {
    animation_of(300)
}

fn animation_of(frames: u16) -> Animation {
    let keys = (0..2u8).flat_map(|bone| {
        (0..frames).map(move |frame| {
            let x = f32::from(frame) / 50.0;
            Transform {
                position: [x * f32::from(bone), 2.0, x.sin()],
                rotation: quat_from_euler_xyz([x, 0.0, f32::from(bone)]),
                ..Transform::IDENTITY
            }
        })
    });
    let annotation = Annotation {
        time: 0.5,
        text: "HitFrame".to_owned(),
        track: 0,
    };
    let duration = (f32::from(frames) - 1.0) / 30.0;
    Animation::new(duration, frames.into(), keys.collect(), vec![annotation]).unwrap()
}

#[test]
fn normal_and_additive() {
    let skeleton = skeleton();
    let mut animation = animation();
    for is_additive in [false, true] {
        animation.is_additive = is_additive;
        let document = write_animation(&animation, &skeleton, &HK2010).unwrap();
        let bytes = to_bytes(
            &document,
            &Header::for_document(&document, PointerSize::Eight),
            &IdMaps::of(&document),
        )
        .unwrap();
        let document = from_bytes(&bytes).unwrap();

        let mut read = read_animations(&document, &skeleton).unwrap();
        let read = read.pop().unwrap();
        assert_eq!(read.is_additive, is_additive);
        assert_eq!(read.annotations, animation.annotations);
        assert_eq!(read.frame_count(), 300);
        for (a, b) in animation.tracks().flatten().zip(read.tracks().flatten()) {
            let is_near = a
                .position
                .iter()
                .zip(b.position)
                .all(|(a, b)| (a - b).abs() < 1.0e-3);
            assert!(is_near, "{a:?} != {b:?}");
            assert!(
                dot(a.rotation, b.rotation).abs() > 1.0 - 1.0e-6,
                "{a:?} != {b:?}"
            );
        }
    }
}

#[test]
fn another_skeleton() {
    let mut skeleton = skeleton();
    skeleton.bones.pop();
    assert_eq!(
        write_animation(&animation(), &skeleton, &HK2010).unwrap_err(),
        WriteError::Tracks {
            bones: 1,
            tracks: 2
        }
    );
}

/// The bytes of a field of the animation.
fn bytes_of<'a>(document: &'a Document<'_>, field: &str) -> &'a [u8] {
    let spline = document
        .objects()
        .find(|(_, object)| object.class.name == "hkaSplineCompressedAnimation");
    match spline.unwrap().1.get(field) {
        Some(Value::Pod(bytes)) => bytes,
        other => panic!("{field}: {other:?}"),
    }
}

/// The game reads one for each block, and crashes if there is none.
#[test]
fn float_block_offsets_are_the_ends_of_the_transforms() {
    for (frames, blocks) in [(1, 1), (30, 1), (256, 1), (257, 2), (600, 3)] {
        let document = write_animation(&animation_of(frames), &skeleton(), &HK2010).unwrap();
        let offsets = |field| -> Vec<usize> {
            let (numbers, _) = bytes_of(&document, field).as_chunks::<4>();
            let numbers = numbers.iter().map(|n| u32::from_le_bytes(*n));
            numbers.map(|n| usize::try_from(n).unwrap()).collect()
        };
        let data = bytes_of(&document, "data").len();
        let starts = offsets("blockOffsets");
        let floats = offsets("floatBlockOffsets");
        assert_eq!(starts.len(), blocks, "{frames} frames");
        assert_eq!(floats.len(), blocks, "{frames} frames");

        // Without float tracks, only the padding is between it and the next block.
        let ends = starts.iter().skip(1).copied().chain([data]);
        for ((start, float), end) in starts.iter().zip(floats).zip(ends) {
            assert_ne!(float, 0);
            assert_eq!((start + float).next_multiple_of(16), end, "{frames} frames");
        }
    }
}

/// The game reads the track of each actor of a paired animation alone, and crashes without the offsets.
#[test]
fn paired_animations_have_the_offsets_of_their_tracks() {
    let mut skeleton = skeleton();
    let offsets = |skeleton: &Skeleton, frames, field| -> Vec<u32> {
        let document = write_animation(&animation_of(frames), skeleton, &HK2010).unwrap();
        let (numbers, _) = bytes_of(&document, field).as_chunks::<4>();
        numbers.iter().map(|n| u32::from_le_bytes(*n)).collect()
    };
    assert!(offsets(&skeleton, 300, "transformOffsets").is_empty());

    skeleton.bones[0].name = "PairedRoot".into();
    for (frames, blocks) in [(30, 1), (300, 2)] {
        let tracks = offsets(&skeleton, frames, "transformOffsets");
        let ends = offsets(&skeleton, frames, "floatBlockOffsets");
        assert_eq!(tracks.len(), 2 * blocks);
        for (block, end) in tracks.as_chunks::<2>().0.iter().zip(ends) {
            // After the 4 bytes for the kinds of each track, from the start of the block.
            assert_eq!(block[0], 8);
            assert!(block[0] < block[1] && block[1] < end);
            assert!(block.iter().all(|offset| offset % 4 == 0));
        }
    }
}
