//! Skyrim -> Fallout 4, and back
#![cfg(feature = "hk2014")]
#![allow(clippy::unwrap_used, reason = "test helpers")]
use havok_document::{
    Document, Object,
    schema::{Class, HK2010, HK2014},
};
use hkx::{from_xml, to_xml};
use std::collections::BTreeSet;

const XML: &str = r##"
<hkobject name="#1" class="hkaSplineCompressedAnimation">
    <hkparam name="type">HK_SPLINE_COMPRESSED_ANIMATION</hkparam>
    <hkparam name="duration">1.5</hkparam>
    <hkparam name="data" numelements="3">1 2 3</hkparam>
</hkobject>
<hkobject name="#2" class="hkaAnimationBinding">
    <hkparam name="animation">#1</hkparam>
    <hkparam name="blendHint">ADDITIVE</hkparam>
</hkobject>"##;

#[test]
fn there_and_back() {
    let mut document = from_xml(XML).unwrap();
    let xml = to_xml(&document).unwrap();
    assert_eq!(document.convert_to(&HK2014), Ok(BTreeSet::new()));
    let hint = |document: &Document<'_>| {
        let (_, binding) = document.objects().nth(1).unwrap();
        binding.get("blendHint").unwrap().bits()
    };
    assert_eq!(hint(&document), Some(2));
    let xml_2014 = to_xml(&document).unwrap();
    assert!(xml_2014.contains("classversion=\"11\""));
    assert!(xml_2014.contains("HK_SPLINE_COMPRESSED_ANIMATION"));

    document.convert_to(&HK2010).unwrap();
    assert_eq!(hint(&document), Some(1));
    assert_eq!(to_xml(&document).unwrap(), xml);
}

#[test]
fn missing_classes_and_fields() {
    let is_missing = |class: &&&Class| HK2014.find(class.name).is_none();
    let class = HK2010.classes().iter().find(is_missing).unwrap();
    let mut document = Document::new(&HK2010);
    document.push("#1", Object::new(class));
    let error = document.convert_to(&HK2014).unwrap_err();
    assert!(error.to_string().ends_with(class.name), "{error}");
    assert_eq!(document.schema.name, "hk2010");
}
