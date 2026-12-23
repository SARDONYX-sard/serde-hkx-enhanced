//! FBX -> animation
mod binary;
mod model;
mod node;
mod text;

use self::{
    model::{Curves, Model},
    node::{Node, Value},
};
use crate::{Error, TICKS_PER_SECOND};
use rig::{Animation, Skeleton, frame_count};
use std::{borrow::Cow, collections::HashMap};
use stdx::num;

/// The bones of `skeleton` in an animation of the file, about `frame_rate` times in each second.
///
/// - Each bone is relative to its parent bone, so it does not matter where the skeleton is in the scene,
///   nor how large it is there.
/// - `name`: of the animation. `None` is the first one that is not empty.
/// - All keys are connected with straight lines, because Blender writes one key for each frame.
/// - There are no annotations, because FBX has no place for them.
///
/// # Errors
/// - The file is no FBX file, or broken
/// - A bone of the skeleton is not in the file
/// - There is no animation, or none with this name
pub fn read_fbx(
    bytes: &[u8],
    skeleton: &Skeleton,
    frame_rate: f64,
    name: Option<&str>,
) -> Result<Animation, Error> {
    let mut text = Cow::default();
    let root = node::read(bytes, &mut text)?;
    let scene = Scene::new(&root)?;
    let stack = scene.stack(name)?;
    let bones = scene.bones(skeleton)?;

    let mut curves = Vec::with_capacity(bones.len());
    for bone in &bones {
        curves.push(scene.curves(*bone, stack)?);
    }
    let range = |node: &Node<'_>| {
        let time = |name| node.property(name)?.first()?.real();
        Some((time("LocalStart")?, time("LocalStop")?))
    };
    // Programs do not always set the range of the animation, or set the one of the whole scene.
    let (start, stop) = curves
        .iter()
        .filter_map(Curves::range)
        .reduce(|(a, b), (start, stop)| (a.min(start), b.max(stop)))
        .or_else(|| range(stack.node))
        .unwrap_or_default();

    let duration = (stop - start) / TICKS_PER_SECOND;
    let frames = frame_count(duration, frame_rate).ok_or(Error::Range)?;
    let last = num::to_f64(frames.saturating_sub(1)).max(1.0);
    let times: Vec<f64> = (0..frames)
        .map(|frame| start + (stop - start) * num::to_f64(frame) / last)
        .collect();

    let template = root
        .child("Definitions")
        .into_iter()
        .flat_map(|definitions| definitions.children("ObjectType"))
        .find(|object| object.text(0) == "Model")
        .and_then(|object| object.child("PropertyTemplate"));
    let mut keys = Vec::with_capacity(frames.saturating_mul(bones.len()));
    for (bone, curves) in bones.iter().zip(curves) {
        let node = scene.objects.get(bone).copied();
        let model = Model::new([node, template]);
        curves.sample(&model, &times, &mut keys);
    }
    Animation::new(num::narrow(duration), frames, keys, Vec::new())
        .map_err(|_| Error::Missing("bones"))
}

/// Id of an object
type Id = i64;

struct Scene<'n> {
    objects: HashMap<Id, &'n Node<'n>>,
    stacks: Vec<Stack<'n>>,
    /// Curve nodes of each model, and the property that they move
    properties: HashMap<Id, Vec<(&'n str, Id)>>,
    /// Curves of each curve node, and the axis that they move (`d|X`)
    axes: HashMap<Id, Vec<(&'n str, Id)>>,
    /// Layer of each curve node
    layers: HashMap<Id, Id>,
}

/// An animation
struct Stack<'n> {
    id: Id,
    node: &'n Node<'n>,
    layers: Vec<Id>,
}

impl<'n> Scene<'n> {
    fn new(root: &'n Node<'n>) -> Result<Self, Error> {
        let objects = root.child("Objects").ok_or(Error::Missing("`Objects`"))?;
        let connections = root
            .child("Connections")
            .ok_or(Error::Missing("`Connections`"))?;

        let mut scene = Self {
            objects: HashMap::with_capacity(objects.children.len()),
            stacks: Vec::new(),
            properties: HashMap::new(),
            axes: HashMap::new(),
            layers: HashMap::new(),
        };
        for node in &objects.children {
            let Some(id) = node.int(0) else { continue };
            scene.objects.insert(id, node);
            if node.name == "AnimationStack" {
                scene.stacks.push(Stack {
                    id,
                    node,
                    layers: Vec::new(),
                });
            }
        }
        for connection in connections.children("C") {
            let (Some(child), Some(parent)) = (connection.int(1), connection.int(2)) else {
                continue;
            };
            let kind = |id| scene.objects.get(&id).map_or("", |node| &*node.name);
            match (connection.text(0), kind(child), kind(parent)) {
                ("OP", "AnimationCurve", "AnimationCurveNode") => {
                    let axes = scene.axes.entry(parent).or_default();
                    axes.push((connection.text(3), child));
                }
                ("OP", "AnimationCurveNode", "Model") => {
                    let properties = scene.properties.entry(parent).or_default();
                    properties.push((connection.text(3), child));
                }
                ("OO", "AnimationCurveNode", "AnimationLayer") => {
                    scene.layers.insert(child, parent);
                }
                ("OO", "AnimationLayer", "AnimationStack") => {
                    let stack = scene.stacks.iter_mut().find(|stack| stack.id == parent);
                    if let Some(stack) = stack {
                        stack.layers.push(child);
                    }
                }
                _ => {}
            }
        }
        Ok(scene)
    }

    fn stack(&self, name: Option<&str>) -> Result<&Stack<'n>, Error> {
        let name_of = |stack: &Stack<'n>| object_name(stack.node.text(1));
        let first = self.stacks.first().ok_or(Error::Missing("animation"))?;
        let Some(name) = name else {
            let has_time = |stack: &&Stack<'_>| {
                let time = |name| stack.node.property(name)?.first()?.real();
                time("LocalStart") < time("LocalStop")
            };
            return Ok(self.stacks.iter().find(has_time).unwrap_or(first));
        };
        let stack = self.stacks.iter().find(|stack| name_of(stack) == name);
        stack.ok_or_else(|| Error::OtherAnimations {
            name: name.to_owned(),
            names: self.stacks.iter().map(|s| name_of(s).to_owned()).collect(),
        })
    }

    /// The model of each bone.
    fn bones(&self, skeleton: &Skeleton) -> Result<Vec<Id>, Error> {
        let mut models: HashMap<&str, Vec<(Id, bool)>> = HashMap::new();
        for (id, node) in &self.objects {
            if node.name == "Model" {
                let models = models.entry(object_name(node.text(1))).or_default();
                models.push((*id, node.text(2) == "LimbNode"));
            }
        }
        let mut missing = Vec::new();
        let mut bones = Vec::with_capacity(skeleton.bones.len());
        for bone in &skeleton.bones {
            // A mesh can have the same name as a bone.
            let models = models.get(&*bone.name).map_or(&[][..], |models| models);
            let mut limbs = models.iter().filter(|(_, is_limb)| *is_limb);
            match (models, limbs.next(), limbs.next()) {
                ([], ..) => missing.push(bone.name.clone()),
                ([(id, _)], ..) | (_, Some((id, _)), None) => bones.push(*id),
                _ => return Err(Error::SameBone(bone.name.clone())),
            }
        }
        match missing.is_empty() {
            true => Ok(bones),
            false => Err(Error::MissingBones(missing)),
        }
    }

    /// The curves of a model in one animation.
    fn curves(&self, model: Id, stack: &Stack<'_>) -> Result<Curves, Error> {
        let mut curves = Curves::default();
        for (property, node) in self.properties.get(&model).into_iter().flatten() {
            let layer = self.layers.get(node);
            if layer.is_some_and(|layer| !stack.layers.contains(layer)) {
                continue;
            }
            let Some(part) = curves.part(property) else {
                continue;
            };
            let defaults = self.objects.get(node);
            for (axis, curve) in ["d|X", "d|Y", "d|Z"].iter().zip(part) {
                let default = defaults.and_then(|node| node.property(axis)?.first()?.real());
                curve.default = default.or(curve.default);
                let axes = self.axes.get(node).into_iter().flatten();
                for (_, id) in axes.filter(|(name, _)| name == axis) {
                    if let Some(node) = self.objects.get(id) {
                        curve.times = node.numbers("KeyTime")?;
                        curve.values = node.numbers("KeyValueFloat")?;
                    }
                }
            }
        }
        Ok(curves)
    }
}

/// `name\0\x01class` in binary files, `class::name` in text
fn object_name(name: &str) -> &str {
    match name.split_once("\0\x01") {
        Some((name, _)) => name,
        None => name.split_once("::").map_or(name, |(_, name)| name),
    }
}

/// The first 3 numbers.
fn vec3(values: &[Value<'_>]) -> Option<[f64; 3]> {
    match values {
        [x, y, z, ..] => Some([x.real()?, y.real()?, z.real()?]),
        _ => None,
    }
}
