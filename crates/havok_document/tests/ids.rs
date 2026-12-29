//! Names of events
#![allow(clippy::unwrap_used, reason = "test helpers")]
use havok_document::IdMaps;
use hkx::from_xml;

const GRAPH: &str = r##"
<hkobject name="#1" class="hkbBehaviorGraphData"><hkparam name="stringData">#2</hkparam></hkobject>
<hkobject name="#2" class="hkbBehaviorGraphStringData">
<hkparam name="eventNames" numelements="2"><hkcstring>MoveStart</hkcstring><hkcstring>moveStop</hkcstring></hkparam>
</hkobject>"##;

#[test]
fn names_of_the_only_graph() {
    let ids = IdMaps::of(&from_xml(GRAPH).unwrap());
    assert_eq!(ids.events.get("MOVESTOP"), Some(1));
    assert_eq!(ids.variables.get("moveStop"), None);

    let second = r##"<hkobject name="#3" class="hkbBehaviorGraphData"></hkobject>"##;
    let text = format!("{GRAPH}{second}");
    assert_eq!(IdMaps::of(&from_xml(&text).unwrap()), IdMaps::default());
}
