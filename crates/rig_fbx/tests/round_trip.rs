#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "This is a test"
)]
use rig::{
    Animation, Bone, Cluster, Mat4, Mesh, Skeleton, Texture, TextureSlot, Transform, dot,
    quat_from_euler_xyz,
};
use rig_fbx::{Error, Format, read_fbx, write_fbx};

fn skeleton() -> Skeleton {
    let bone = |name: &str, parent| Bone {
        name: name.to_owned(),
        parent,
        rest: Transform {
            position: [1.0, 2.0, 3.0],
            ..Transform::IDENTITY
        },
    };
    Skeleton {
        bones: vec![bone("Root [Root]", None), bone("Tail \"1\"", Some(0))],
    }
}

fn animation() -> Animation {
    let at = |bone: u8, frame: u8| {
        let n = f32::from(frame);
        Transform {
            position: [n, f32::from(bone), -n],
            // More than half a turn
            rotation: quat_from_euler_xyz([0.3, 0.1, n]),
            scale: [1.0, 1.0 + n / 4.0, 1.0],
        }
    };
    let keys = [0, 1].into_iter();
    let keys = keys.flat_map(|bone| (0..5).map(move |frame| at(bone, frame)));
    Animation::new(4.0 / 30.0, 5, keys.collect(), Vec::new()).unwrap()
}

fn mesh() -> Mesh {
    Mesh {
        name: "Tail \"1\"".to_owned(), // Same as the bone
        world: Mat4::IDENTITY,
        vertices: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        uvs: vec![[0.5; 2]; 3],
        triangles: vec![[0, 1, 2]],
        clusters: ["ROOT [ROOT]", "missing"]
            .map(|bone| Cluster {
                bone: bone.to_owned(),
                bind: Mat4::IDENTITY,
                weights: vec![(0, 1.0), (2, 0.5)],
            })
            .to_vec(),
        textures: vec![Texture {
            slot: TextureSlot::Diffuse,
            path: "textures/a.dds".to_owned(),
            content: Some([1, 2, 3, 4].into()),
        }],
    }
}

fn assert_near(a: &Animation, b: &Animation) {
    assert_eq!(a.frame_count(), b.frame_count());
    assert!((a.duration - b.duration).abs() < 1.0e-6);
    for (a, b) in a.tracks().flatten().zip(b.tracks().flatten()) {
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1.0e-5);
        assert!(near(a.position, b.position), "{a:?} != {b:?}");
        assert!(near(a.scale, b.scale), "{a:?} != {b:?}");
        assert!(dot(a.rotation, b.rotation).abs() > 1.0 - 1.0e-6);
    }
}

#[test]
fn round_trip() {
    let (skeleton, animation) = (skeleton(), animation());
    for format in [Format::Binary, Format::Text] {
        for meshes in [vec![], vec![mesh(), mesh()]] {
            let bytes = write_fbx(&animation, &skeleton, &meshes, "Take", format).unwrap();
            let back = read_fbx(&bytes, &skeleton, 30.0, None).unwrap();
            assert_near(&animation, &back);

            // Between keys
            let twice = read_fbx(&bytes, &skeleton, 60.0, Some("Take")).unwrap();
            assert_eq!(twice.frame_count(), 9);
            let positions: Vec<f32> = twice.frame(1).map(|bone| bone.position[0]).collect();
            assert_eq!(positions, [0.5, 0.5]);
        }
    }
}

#[test]
fn the_numbers_of_objects_are_right() {
    let bytes = write_fbx(
        &animation(),
        &skeleton(),
        &[mesh(), mesh()],
        "",
        Format::Text,
    )
    .unwrap();
    let text = String::from_utf8(bytes).unwrap();
    let (definitions, rest) = text.split_once("\nObjects: ").unwrap();
    let (objects, _) = rest.split_once("\nConnections: ").unwrap();
    let mut types = 0;
    for part in definitions.split("ObjectType: \"").skip(2) {
        let (name, count) = part.split_once('"').unwrap();
        let (_, count) = count.split_once("Count: ").unwrap();
        let count: usize = count.lines().next().unwrap().parse().unwrap();
        assert_eq!(
            objects.matches(&format!("\n\t{name}: ")).count(),
            count,
            "{name}"
        );
        types += count;
    }
    // Nothing without a definition
    let all = objects
        .lines()
        .filter(|line| line.starts_with('\t') && !line.starts_with("\t\t"));
    assert_eq!(all.filter(|line| line.contains(": ")).count(), types);
}

/// As Maya writes it
#[test]
fn rotations_of_joints() {
    let text = r#"
Definitions: {
    ObjectType: "Model" {
        PropertyTemplate: "FbxNode" { Properties70: { P: "Lcl Scaling", "Lcl Scaling", "", "A", 2,2,2 } }
    }
}
Objects: {
    Model: 1, "Model::bone", "LimbNode" {
        Properties70: {
            P: "PreRotation", "Vector3D", "Vector", "",0,0,90
            P: "RotationPivot", "Vector3D", "Vector", "",1,0,0
        }
    }
    AnimationStack: 2, "AnimStack::empty", "" { }
    AnimationStack: 3, "AnimStack::walk", "" {
        Properties70: { P: "LocalStart", "KTime", "Time", "",0
            P: "LocalStop", "KTime", "Time", "",46186158000 }
    }
}
Connections: { }
"#;
    let bone = Bone {
        name: "bone".to_owned(),
        parent: None,
        rest: Transform::IDENTITY,
    };
    let skeleton = Skeleton { bones: vec![bone] };
    let animation = read_fbx(text.as_bytes(), &skeleton, 30.0, None).unwrap();
    assert_eq!(animation.frame_count(), 31);
    let expected = Transform {
        position: [1.0, -1.0, 0.0],
        rotation: quat_from_euler_xyz([0.0, 0.0, std::f32::consts::FRAC_PI_2]),
        scale: [2.0; 3],
    };
    let expected = Animation::new(1.0, 31, vec![expected; 31], Vec::new()).unwrap();
    assert_near(&animation, &expected);

    let error = read_fbx(text.as_bytes(), &skeleton, 30.0, Some("run")).unwrap_err();
    assert_eq!(
        error.to_string(),
        "the FBX file has no animation `run`, but `empty`, `walk`"
    );
}

#[test]
fn errors() {
    let bytes = write_fbx(&animation(), &skeleton(), &[mesh()], "a", Format::Binary).unwrap();
    let mut other = skeleton();
    other.bones[1].name = "Head".to_owned();
    assert_eq!(
        read_fbx(&bytes, &other, 30.0, None),
        Err(Error::MissingBones(vec!["Head".to_owned()]))
    );
    assert_eq!(read_fbx(&bytes, &skeleton(), 0.0, None), Err(Error::Range));
    assert!(matches!(
        read_fbx(b"hkx", &skeleton(), 30.0, None),
        Err(Error::Text { line: 1, .. })
    ));
}

/// Nothing may panic.
#[test]
fn broken_files() {
    let mut skeleton = skeleton();
    skeleton.bones.truncate(1);
    let animation = Animation::new(0.0, 1, vec![Transform::IDENTITY], Vec::new()).unwrap();
    let mut bytes = write_fbx(&animation, &skeleton, &[], "a", Format::Binary).unwrap();
    let read = |bytes: &[u8]| read_fbx(bytes, &skeleton, 30.0, None);
    for at in 0..bytes.len() {
        // Only what is not used can be missing.
        let part = read(&bytes[..at]);
        assert!(part.is_err() || part.as_ref() == Ok(&animation), "{at}");

        bytes[at] ^= 0x81;
        let _ = read(&bytes);
        bytes[at] ^= 0x81;
    }
}
