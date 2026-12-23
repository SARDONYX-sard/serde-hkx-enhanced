//! Tree of the objects a document has.
use hkx::{Document, ObjId};
use std::{collections::HashSet, fmt::Write as _};

/// Shows each object below the objects that point to it.
///
/// ```text
/// hkRootLevelContainer(#0001)
/// |-- hkbStateMachine(#0002)
/// |   `-- hkbClipGenerator(#0003)
/// `-- hkbStateMachine(#0002) (already shown)
/// ```
pub fn tree(document: &Document<'_>) -> String {
    enum Step {
        Enter {
            id: ObjId,
            /// Of the lines below this object.
            indent: String,
            branch: &'static str,
        },
        Leave(ObjId),
    }

    let mut out = String::new();
    let mut shown = HashSet::new();
    let mut path = HashSet::new();
    for (root, _) in document.objects() {
        if shown.contains(&root) {
            continue;
        }
        // Not recursive: chains of objects can be long.
        let mut steps = vec![Step::Enter {
            id: root,
            indent: String::new(),
            branch: "",
        }];
        while let Some(step) = steps.pop() {
            let (id, indent, branch) = match step {
                Step::Enter { id, indent, branch } => (id, indent, branch),
                Step::Leave(id) => {
                    path.remove(&id);
                    continue;
                }
            };
            let object = document.get(id);
            let class = object.map_or("missing", |object| object.class.name);
            let note = match (path.contains(&id), shown.insert(id)) {
                (true, _) => " (cycle)",
                (false, false) => " (already shown)",
                (false, true) => "",
            };
            // Writing to a `String` cannot fail.
            let _ = writeln!(out, "{indent}{branch}{class}({}){note}", document.name(id));
            let (Some(object), "") = (object, note) else {
                continue;
            };
            path.insert(id);
            steps.push(Step::Leave(id));
            let indent = match branch {
                "" => indent,
                LAST => format!("{indent}    "),
                _ => format!("{indent}|   "),
            };
            let mut branch = LAST;
            for target in object.targets().into_iter().rev() {
                steps.push(Step::Enter {
                    id: target,
                    indent: indent.clone(),
                    branch,
                });
                branch = "|-- ";
            }
        }
    }
    out
}

const LAST: &str = "`-- ";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_objects_and_cycles_are_shown_once() {
        let xml = r##"
<hkobject name="#r" class="hkbBehaviorGraph"><hkparam name="rootGenerator">#a</hkparam><hkparam name="data">#g</hkparam></hkobject>
<hkobject name="#a" class="hkbStateMachine"><hkparam name="states" numelements="2">#s #t</hkparam></hkobject>
<hkobject name="#s" class="hkbStateMachineStateInfo"><hkparam name="generator">#c</hkparam></hkobject>
<hkobject name="#t" class="hkbStateMachineStateInfo"><hkparam name="transitions">#a</hkparam><hkparam name="generator">#c</hkparam></hkobject>
<hkobject name="#c" class="hkbClipGenerator"></hkobject>"##;
        let document = hkx::read_xml(xml).unwrap();
        assert_eq!(
            tree(&document),
            "\
hkbBehaviorGraph(#r)
|-- hkbStateMachine(#a)
|   |-- hkbStateMachineStateInfo(#s)
|   |   `-- hkbClipGenerator(#c)
|   `-- hkbStateMachineStateInfo(#t)
|       |-- hkbStateMachine(#a) (cycle)
|       `-- hkbClipGenerator(#c) (already shown)
`-- missing(#g)
"
        );
    }
}
