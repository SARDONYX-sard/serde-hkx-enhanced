//! Order of the objects in a file.
use crate::{
    document::{Document, ObjId, Object},
    value::Value,
};

impl Object<'_> {
    /// All non-null pointers in field order, also those in structs and arrays.
    #[must_use]
    pub fn targets(&self) -> Vec<ObjId> {
        let mut targets = Vec::new();
        self.push_targets(&mut targets);
        targets
    }

    /// Same as [`Object::targets`], but appends to a buffer.
    pub fn push_targets(&self, targets: &mut Vec<ObjId>) {
        push_targets(&self.fields, targets);
    }
}

impl Document<'_> {
    /// Puts each object before the objects it points to, as in hkx files of the game.
    ///
    /// The game needs this order. (Otherwise characters are in T/A pose.)
    /// Objects that the root does not reach are removed from the file.
    pub fn sort_for_bytes(&mut self) {
        let Some(root) = self.root() else { return };
        let mut visited = vec![false; self.slot_count()];
        let mut order = Vec::new();
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            if !visit(&mut visited, id) {
                continue;
            }
            let Some(object) = self.get(id) else { continue };
            order.push(id);
            let first_target = stack.len();
            push_targets(&object.fields, &mut stack);
            if let Some(targets) = stack.get_mut(first_target..) {
                targets.reverse(); // the first target is popped first
            }
        }
        self.set_order(order);
    }

    /// Puts each object after the objects it points to, as in XML files of the original SDK.
    ///
    /// Objects that the root does not reach are removed from the file.
    pub fn sort_for_xml(&mut self) {
        let Some(root) = self.root() else { return };
        let mut visited = vec![false; self.slot_count()];
        let mut order = Vec::new();
        // An object with the targets that are not visited yet. The last one is next.
        let mut stack = Vec::new();
        self.enter(root, &mut visited, &mut stack);
        while let Some((id, targets)) = stack.last_mut() {
            match targets.pop() {
                Some(target) => self.enter(target, &mut visited, &mut stack),
                None => {
                    order.push(*id);
                    stack.pop();
                }
            }
        }
        self.set_order(order);
    }

    fn enter(&self, id: ObjId, visited: &mut [bool], stack: &mut Vec<(ObjId, Vec<ObjId>)>) {
        if let Some(object) = self.get(id)
            && visit(visited, id)
        {
            let mut targets = object.targets();
            targets.reverse();
            stack.push((id, targets));
        }
    }
}

/// Returns `true` on the first visit.
fn visit(visited: &mut [bool], id: ObjId) -> bool {
    match visited.get_mut(id.index()) {
        Some(visited) => !std::mem::replace(visited, true),
        None => false,
    }
}

fn push_targets(values: &[Value<'_>], targets: &mut Vec<ObjId>) {
    for value in values {
        match value {
            Value::Pointer(Some(id)) => targets.push(*id),
            Value::Variant { object, class } => {
                targets.extend(object);
                targets.extend(class);
            }
            Value::Struct(values) => push_targets(values, targets),
            Value::Array(values) => push_targets(values, targets),
            _ => {}
        }
    }
}
