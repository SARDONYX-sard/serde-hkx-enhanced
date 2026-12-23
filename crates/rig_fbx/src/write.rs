//! Skeleton, animation and meshes -> FBX
mod animation;
mod mesh;
mod output;
mod skeleton;

use self::output::{Output, VERSION, Value};
use crate::Error;
use rig::{Animation, Mesh, Skeleton, Transform, euler_near, euler_xyz};
use std::collections::HashSet;
use stdx::num;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// Small and fast. Blender only reads this one.
    Binary,
    Text,
}

/// An FBX file with one key on each frame.
///
/// - `meshes`: follow the bones. Bones that are not in `skeleton` do not move them.
/// - `name`: of the animation. Blender uses it for the action.
///
/// # Errors
/// The file would have more than 4 GiB.
pub fn write_fbx(
    animation: &Animation,
    skeleton: &Skeleton,
    meshes: &[Mesh],
    name: &str,
    format: Format,
) -> Result<Vec<u8>, Error> {
    // Programs blend between keys one angle at a time. This is wrong for large turns, so all keys must be
    // on a frame of the scene.
    let rate = animation.frame_rate();
    let times: Vec<i64> = (0..animation.frame_count())
        .map(|frame| num::round_to_i64(num::to_f64(frame) * crate::TICKS_PER_SECOND / rate))
        .collect();
    let stop = times.last().copied().unwrap_or(0);

    let mut out = Output::new(format);
    // Same order as the SDK of Autodesk
    out.node("FBXHeaderExtension", &[], |out| {
        out.value("FBXHeaderVersion", Value::I32(1003));
        out.value("FBXVersion", Value::I32(VERSION));
        out.value("EncryptionType", Value::I32(0));
        out.value("Creator", Value::Text(CREATOR));
    });
    out.value("FileId", Value::Bytes(&FILE_ID));
    out.value("CreationTime", Value::Text("1970-01-01 10:00:00:000"));
    out.value("Creator", Value::Text(CREATOR));
    write_settings(&mut out, rate, stop);
    write_definitions(&mut out, animation, skeleton, meshes);

    let objects = out.open("Objects", &[]);
    let mut scene = Scene {
        out,
        last_id: 1_000_000,
        connections: Vec::new(),
    };
    let bones = scene.skeleton(skeleton);
    scene.meshes(meshes, skeleton, &bones);
    scene.animation(&bones, animation, &times, name);
    let Scene {
        mut out,
        connections,
        ..
    } = scene;
    out.close(objects);

    out.node("Connections", &[], |out| {
        for (child, parent, property) in connections {
            let ids = [Value::I64(child), Value::I64(parent)];
            let [child, parent] = ids;
            match property {
                None => out.values("C", &[Value::Text("OO"), child, parent]),
                Some(property) => out.values(
                    "C",
                    &[Value::Text("OP"), child, parent, Value::Text(property)],
                ),
            }
        }
    });

    // Old programs read this instead of `AnimationStack`.
    out.node("Takes", &[], |out| {
        out.value("Current", Value::Text(name));
        out.node("Take", &[Value::Text(name)], |out| {
            out.value("FileName", Value::Text(&format!("{name}.tak")));
            out.values("LocalTime", &[Value::I64(0), Value::I64(stop)]);
            out.values("ReferenceTime", &[Value::I64(0), Value::I64(stop)]);
        });
    });
    out.finish().ok_or(Error::TooLarge)
}

const CREATOR: &str = env!("CARGO_PKG_NAME");

/// The one that Blender writes. It must only be there.
const FILE_ID: [u8; 16] = [
    0x28, 0xb3, 0x2a, 0xeb, 0xb6, 0x24, 0xcc, 0xc2, 0xbf, 0xc8, 0xb0, 0x2a, 0xa9, 0x2b, 0xfc, 0xf1,
];

/// The parent of all objects without another one.
const ROOT: i64 = 0;

/// Writes `Objects`, and remembers how they belong together.
struct Scene {
    out: Output,
    last_id: i64,
    /// Child, parent, and the property of the parent
    connections: Vec<(i64, i64, Option<&'static str>)>,
}

impl Scene {
    const fn new_id(&mut self) -> i64 {
        self.last_id = self.last_id.saturating_add(1);
        self.last_id
    }

    fn connect(&mut self, child: i64, parent: i64) {
        self.connections.push((child, parent, None));
    }

    fn connect_to(&mut self, child: i64, parent: i64, property: &'static str) {
        self.connections.push((child, parent, Some(property)));
    }

    /// A bone or a mesh, relative to its parent.
    ///
    /// The transform is `T * R * S`, because all other properties for it have their defaults.
    fn model(&mut self, id: i64, name: &str, kind: &str, [t, r, s]: Trs) {
        let values = [
            Value::I64(id),
            Value::Name(name, "Model"),
            Value::Text(kind),
        ];
        self.out.node("Model", &values, |out| {
            out.value("Version", Value::I32(232));
            out.node("Properties70", &[], |out| {
                // X, then Y, then Z
                out.property(["RotationOrder", "enum", "", ""], &[Value::I32(0)]);
                // The scale of the parent also moves this.
                out.property(["InheritType", "enum", "", ""], &[Value::I32(1)]);
                // The first `NodeAttribute`
                let index = ["DefaultAttributeIndex", "int", "Integer", ""];
                out.property(index, &[Value::I32(0)]);
                for (name, value) in PROPERTIES.iter().zip([t, r, s]) {
                    out.property([name, name, "", "A"], &value.map(Value::F64));
                }
            });
            out.value("Shading", Value::Bool(true));
            out.value("Culling", Value::Text("CullingOff"));
        });
    }
}

/// Position, rotation (degrees, X first) and scale
type Trs = [[f64; 3]; 3];
/// Properties of a `Model` for each part of [`Trs`]
const PROPERTIES: [&str; 3] = ["Lcl Translation", "Lcl Rotation", "Lcl Scaling"];

/// `previous`: rotation of the frame before.
fn trs(transform: &Transform, previous: Option<[f64; 3]>) -> Trs {
    let rotation = euler_xyz(transform.rotation);
    [
        transform.position.map(f64::from),
        match previous {
            Some(previous) => euler_near(rotation, previous),
            None => rotation,
        },
        transform.scale.map(f64::from),
    ]
}

/// Axes, unit and time. Blender and Skyrim have the same axes.
fn write_settings(out: &mut Output, rate: f64, stop: i64) {
    /// Frame rates with a number of their own. `14` is any other one, which is in `CustomFrameRate`.
    const TIME_MODES: [(i64, i32); 11] = [
        (120, 1),
        (100, 2),
        (60, 3),
        (50, 4),
        (48, 5),
        (30, 6),
        (25, 10),
        (24, 11),
        (1000, 12),
        (96, 15),
        (72, 16),
    ];
    let mode = TIME_MODES
        .iter()
        .find(|(mode, _)| (num::int_to_f64(*mode) - rate).abs() < 1.0e-6);
    let mode = mode.map_or(14, |(_, number)| *number);

    out.node("GlobalSettings", &[], |out| {
        out.value("Version", Value::I32(1000));
        out.node("Properties70", &[], |out| {
            for (name, value) in [
                ("UpAxis", 2), // Z
                ("UpAxisSign", 1),
                ("FrontAxis", 1), // -Y
                ("FrontAxisSign", -1),
                ("CoordAxis", 0), // X is to the right
                ("CoordAxisSign", 1),
                ("OriginalUpAxis", 2),
                ("OriginalUpAxisSign", 1),
            ] {
                out.property([name, "int", "Integer", ""], &[Value::I32(value)]);
            }
            // 1 unit = 10 cm, as nif_tool does it.
            for name in ["UnitScaleFactor", "OriginalUnitScaleFactor"] {
                out.property([name, "double", "Number", ""], &[Value::F64(10.0)]);
            }
            for (name, value) in [("TimeMode", mode), ("TimeProtocol", 2)] {
                out.property([name, "enum", "", ""], &[Value::I32(value)]);
            }
            for (name, value) in [("TimeSpanStart", 0), ("TimeSpanStop", stop)] {
                out.property([name, "KTime", "Time", ""], &[Value::I64(value)]);
            }
            let name = "CustomFrameRate";
            out.property([name, "double", "Number", ""], &[Value::F64(rate)]);
        });
    });
}

/// How many objects of each type there are.
fn write_definitions(
    out: &mut Output,
    animation: &Animation,
    skeleton: &Skeleton,
    meshes: &[Mesh],
) {
    let bones = skeleton.bones.len();
    let names = mesh::bone_names(skeleton);
    let clusters = |mesh: &Mesh| mesh::clusters(mesh, &names).count();
    let sum = |count: &dyn Fn(&Mesh) -> usize| {
        let counts = meshes.iter().map(count);
        counts.fold(0, usize::saturating_add)
    };
    let images: HashSet<&str> = meshes
        .iter()
        .flat_map(|mesh| &mesh.textures)
        .map(|texture| texture.path.as_str())
        .collect();
    let tracks = animation.tracks().len().min(bones);
    let types = [
        ("GlobalSettings", 1),
        ("Model", bones.saturating_add(meshes.len())),
        ("NodeAttribute", bones),
        ("Geometry", meshes.len()),
        (
            "Deformer",
            sum(&|mesh| match clusters(mesh) {
                0 => 0,
                clusters => clusters.saturating_add(1),
            }),
        ),
        ("Pose", meshes.len().min(1)),
        ("Material", sum(&|mesh| mesh.textures.len().min(1))),
        ("Texture", sum(&|mesh| mesh.textures.len())),
        ("Video", images.len()),
        ("AnimationStack", 1),
        ("AnimationLayer", 1),
        ("AnimationCurveNode", tracks.saturating_mul(3)),
        ("AnimationCurve", tracks.saturating_mul(9)),
    ];
    let count = |n: usize| Value::I32(i32::try_from(n).unwrap_or(i32::MAX));
    let total = types
        .iter()
        .fold(0usize, |sum, (_, n)| sum.saturating_add(*n));
    out.node("Definitions", &[], |out| {
        out.value("Version", Value::I32(100));
        out.value("Count", count(total));
        for (name, n) in types.into_iter().filter(|(_, n)| *n > 0) {
            out.node("ObjectType", &[Value::Text(name)], |out| {
                out.value("Count", count(n));
            });
        }
    });
}
