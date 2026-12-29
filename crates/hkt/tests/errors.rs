//! Broken files give an error with the place, and never a panic.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::unwrap_used,
    reason = "test helpers"
)]
use hkx::{Document, IdMaps, Object, Value, schema::HK2010};

const HKX: &[u8] = include_bytes!("../../../docs/handson_hex_dump/defaultmale/defaultmale_x86.hkx");
/// Written by hkxcmd
const BYTES: &[u8] = include_bytes!("../../../docs/handson_hex_dump/defaultmale/defaultmale.hkt");
/// Written by hkxcmd
const XML: &str = include_str!("../../../docs/handson_hex_dump/defaultmale/defaultmale_tag.xml");

#[test]
fn a_file_of_hkxcmd() {
    let xml = XML.replace("\r\n", "\n");
    let ids = IdMaps::default();
    for document in [
        hkx::from_bytes(HKX).unwrap(),
        hkt::from_bytes(BYTES).unwrap(),
        hkt::from_xml(&xml).unwrap(),
    ] {
        assert_eq!(hkt::to_bytes(&document, &ids, false).unwrap(), BYTES);
        assert_eq!(hkt::to_xml(&document, &ids, false).unwrap(), xml);
    }
}

#[test]
fn broken_bytes() {
    for len in 0..BYTES.len() {
        assert!(hkt::from_bytes(&BYTES[..len]).is_err(), "{len}");
    }
    // Any other byte: an error or another value, but no panic and no endless memory
    let mut bytes = BYTES.to_vec();
    for index in 0..bytes.len() {
        for byte in [0, 1, 0x7f, 0x80, 0xff, bytes[index] ^ 2] {
            let old = std::mem::replace(&mut bytes[index], byte);
            let _ = hkt::from_bytes(&bytes);
            bytes[index] = old;
        }
    }
    let error = hkt::from_bytes(HKX).unwrap_err().to_string();
    assert!(error.contains("not a tag file"), "{error}");
}

#[test]
fn an_error_in_bytes_has_the_place() {
    // The last string is in the last object.
    let mut bytes = BYTES.to_vec();
    let start = bytes.iter().rposition(u8::is_ascii_alphabetic).unwrap();
    bytes[start] = 0xff;
    let error = hkt::from_bytes(&bytes).unwrap_err();
    assert_eq!(error.message, "the string is not UTF-8");
    assert!(error.place.unwrap().object.starts_with('#'));
}

#[test]
fn many_empty_structs_do_not_need_all_memory() {
    fn integer(out: &mut Vec<u8>, mut number: usize) {
        let mut byte = u8::try_from(number & 0x3f).unwrap() << 1;
        number >>= 6;
        while number != 0 {
            out.push(byte | 0x80);
            byte = u8::try_from(number & 0x7f).unwrap();
            number >>= 7;
        }
        out.push(byte);
    }
    let mut document = Document::new(&HK2010);
    let class = HK2010.find("hkRootLevelContainer").unwrap();
    let mut root = Object::new(class);
    let variant = HK2010.find("hkRootLevelContainerNamedVariant").unwrap();
    *root.get_mut("namedVariants").unwrap() =
        Value::Array(vec![Value::Struct(Object::new(variant).fields)]);
    document.push("#0001", root);
    let mut bytes = hkt::to_bytes(&document, &IdMaps::default(), false).unwrap();
    assert!(hkt::from_bytes(&bytes).is_ok());

    // The end of the file: the length 1, no bits of members, and the end tag
    let end = bytes.split_off(bytes.len() - 3);
    assert_eq!(end, [2, 0, 14]);
    integer(&mut bytes, 1 << 40);
    bytes.extend([0, 14]);
    let error = hkt::from_bytes(&bytes).unwrap_err();
    assert!(error.message.contains("structs are too many"), "{error}");
}

#[test]
fn broken_xml() {
    let file = |classes: &str, objects: &str| {
        format!(r#"<?xml version="1.0"?><hktagfile version="1">{classes}{objects}</hktagfile>"#)
    };
    let class = r#"<class name="hkaBone" version="0">
        <member name="name" type="string"/><member name="lockTranslation" type="byte"/></class>"#;
    let object = |fields: &str| format!(r##"<object id="#1" type="hkaBone">{fields}</object>"##);
    let good = object(r#"<string name="name">a &lt; b</string>"#);
    let text = file(class, &good);
    assert!(hkt::is_tag_xml(&text));
    let document = hkt::from_xml(&text).unwrap();
    let (_, bone) = document.objects().next().unwrap();
    assert_eq!(bone.get("name"), Some(&Value::String(Some("a < b".into()))));

    for (text, expected) in [
        (String::new(), "there is no `<hktagfile>`"),
        (
            text.replace(r#""1">"#, r#""2">"#),
            "version 2 is not supported",
        ),
        (file("", &good), "the file has no class `hkaBone`"),
        (
            file(&class.replace("hkaBone", "x"), ""),
            "unknown class `x`",
        ),
        (file(&class.replace('0', "7"), ""), "has version 7"),
        (
            file(&class.replace("byte", "real"), ""),
            "cannot be of the type `real`",
        ),
        (file(class, &good.repeat(2)), "the object #1 comes twice"),
        (
            file(class, &object("<int name=\"name\">1</int>")),
            "expected `<string>`",
        ),
        (
            file(class, &object("<int name=\"x\">1</int>")),
            "has no member `x`",
        ),
        (
            file(class, &object("<byte name=\"lockTranslation\">a</byte>")),
            "expected an integer, but got `a`",
        ),
        (file(class, "<other/>"), "expected `<class>`"),
        (text.replace("</hktagfile>", ""), "expected `<class>`"),
    ] {
        let error = hkt::from_xml(&text).unwrap_err().to_string();
        assert!(error.contains(expected), "{expected}: {error}");
    }
    let text = file(class, &object("<byte name=\"lockTranslation\">300</byte>"));
    let place = hkt::from_xml(&text).unwrap_err().place.unwrap();
    assert_eq!(place.to_string(), "#1 hkaBone.lockTranslation");
}
