#![allow(clippy::unwrap_used, clippy::panic, reason = "This is a test")]
use hkx::{IdMaps, read_bytes, schema::HK2010, write_bytes};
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
    let keys = (0..2u8).flat_map(|bone| {
        (0..300u16).map(move |frame| {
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
    Animation::new(299.0 / 30.0, 300, keys.collect(), vec![annotation]).unwrap()
}

#[test]
fn normal_and_additive() {
    let skeleton = skeleton();
    let mut animation = animation();
    for is_additive in [false, true] {
        animation.is_additive = is_additive;
        let document = write_animation(&animation, &skeleton, &HK2010).unwrap();
        let bytes = write_bytes(&document, &document.header, &IdMaps::of(&document)).unwrap();
        let document = read_bytes(&bytes).unwrap();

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
