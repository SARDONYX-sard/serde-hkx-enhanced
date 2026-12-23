use super::{PROPERTIES, Scene, output::Value, trs};
use rig::Animation;
use stdx::num;

/// Straight lines between keys
const LINEAR: i32 = 1 << 2;
/// Slopes of the lines. This is what the SDK of Autodesk writes if they are not used.
const NO_SLOPES: [f32; 4] = [0.0, 0.0, f32::from_bits(218_434_821), 0.0];

const AXES: [&str; 3] = ["d|X", "d|Y", "d|Z"];

impl Scene {
    /// ```text
    /// AnimationStack                                      an animation
    /// └─ AnimationLayer
    ///    └─ AnimationCurveNode "T", "R", "S" ── Model     a property of a bone
    ///       └─ AnimationCurve ("d|X", "d|Y", "d|Z")       one axis
    /// ```
    pub(super) fn animation(
        &mut self,
        bones: &[i64],
        animation: &Animation,
        times: &[i64],
        name: &str,
    ) {
        let stack = self.new_id();
        let values = [
            Value::I64(stack),
            Value::Name(name, "AnimStack"),
            Value::Text(""),
        ];
        self.out.node("AnimationStack", &values, |out| {
            out.node("Properties70", &[], |out| {
                let stop = times.last().copied().unwrap_or(0);
                for (name, time) in [
                    ("LocalStart", 0),
                    ("LocalStop", stop),
                    ("ReferenceStart", 0),
                    ("ReferenceStop", stop),
                ] {
                    out.property([name, "KTime", "Time", ""], &[Value::I64(time)]);
                }
            });
        });
        let layer = self.new_id();
        let values = [
            Value::I64(layer),
            Value::Name("BaseLayer", "AnimLayer"),
            Value::Text(""),
        ];
        self.out.values("AnimationLayer", &values);
        self.connect(layer, stack);

        // Of each axis of the position, the rotation and the scale
        let mut keys: [[Vec<f32>; 3]; 3] = Default::default();
        for (bone, track) in bones.iter().zip(animation.tracks()) {
            keys.iter_mut().flatten().for_each(Vec::clear);
            let mut previous = None;
            for transform in track {
                let trs = trs(transform, previous);
                let [_, rotation, _] = trs;
                previous = Some(rotation);
                for (keys, value) in keys.iter_mut().flatten().zip(trs.iter().flatten()) {
                    keys.push(num::narrow(*value));
                }
            }

            for ((name, property), keys) in ["T", "R", "S"].into_iter().zip(PROPERTIES).zip(&keys) {
                let first = |keys: &Vec<f32>| keys.first().copied().map_or(0.0, f64::from);
                let node = self.new_id();
                let values = [
                    Value::I64(node),
                    Value::Name(name, "AnimCurveNode"),
                    Value::Text(""),
                ];
                self.out.node("AnimationCurveNode", &values, |out| {
                    out.node("Properties70", &[], |out| {
                        for (axis, keys) in AXES.iter().zip(keys) {
                            out.property([axis, "Number", "", "A"], &[Value::F64(first(keys))]);
                        }
                    });
                });
                self.connect(node, layer);
                self.connect_to(node, *bone, property);

                for (axis, keys) in AXES.into_iter().zip(keys) {
                    let curve = self.new_id();
                    self.curve(curve, first(keys), times, keys);
                    self.connect_to(curve, node, axis);
                }
            }
        }
    }

    /// `keys`: value at each of `times`
    fn curve(&mut self, id: i64, first: f64, times: &[i64], keys: &[f32]) {
        let count = i32::try_from(keys.len()).unwrap_or(i32::MAX);
        let values = [
            Value::I64(id),
            Value::Name("", "AnimCurve"),
            Value::Text(""),
        ];
        self.out.node("AnimationCurve", &values, |out| {
            out.value("Default", Value::F64(first));
            out.value("KeyVer", Value::I32(4009));
            out.value("KeyTime", Value::I64s(times));
            out.value("KeyValueFloat", Value::F32s(keys));
            // The next `KeyAttrRefCount` keys have these settings.
            out.value("KeyAttrFlags", Value::I32s(&[LINEAR]));
            out.value("KeyAttrDataFloat", Value::F32s(&NO_SLOPES));
            out.value("KeyAttrRefCount", Value::I32s(&[count]));
        });
    }
}
