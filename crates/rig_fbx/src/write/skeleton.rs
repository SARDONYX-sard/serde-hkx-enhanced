use super::{ROOT, Scene, output::Value, trs};
use rig::Skeleton;

impl Scene {
    /// Returns the id of each bone.
    pub(super) fn skeleton(&mut self, skeleton: &Skeleton) -> Vec<i64> {
        let mut ids = Vec::with_capacity(skeleton.bones.len());
        for bone in &skeleton.bones {
            let id = self.new_id();
            let attribute = self.new_id();
            let values = [
                Value::I64(attribute),
                Value::Name(&bone.name, "NodeAttribute"),
                Value::Text("LimbNode"),
            ];
            self.out.node("NodeAttribute", &values, |out| {
                out.value("TypeFlags", Value::Text("Skeleton"));
            });
            self.model(id, &bone.name, "LimbNode", trs(&bone.rest, None));

            self.connect(attribute, id);
            // Parents come first.
            let parent = bone.parent.and_then(|parent| ids.get(parent).copied());
            self.connect(id, parent.unwrap_or(ROOT));
            ids.push(id);
        }
        ids
    }
}
