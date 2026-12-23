//! Broken input gives an error that shows where it is, and never a panic.
#![allow(
    clippy::unwrap_used,
    clippy::unwrap_in_result,
    reason = "helpers of tests"
)]
use hkx::{
    Document, Endian, Header, IdMaps, Object, Value, read_bytes, read_xml,
    schema::{HK2010, Kind, Shape},
    write_bytes, write_xml,
};

const DEFAULT_MALE: &[u8] =
    include_bytes!("../../../docs/handson_hex_dump/defaultmale/defaultmale.hkx");
const SKELETON: &[u8] = include_bytes!("../../../docs/handson_hex_dump/wisp_skeleton/skeleton.hkx");

fn xml(fields: &str) -> String {
    format!(
        "<hksection name=\"__data__\">\n<hkobject name=\"#0010\" class=\"hkbStateMachine\">\n{fields}\n</hkobject>\n</hksection>"
    )
}

fn xml_error(fields: &str) -> String {
    read_xml(&xml(fields)).unwrap_err().to_string()
}

#[test]
fn broken_bytes_never_panic() {
    // All offsets of the skeleton would take minutes. The step is odd, so each byte of a number is hit.
    for (bytes, step) in [(DEFAULT_MALE, 1), (SKELETON, 199)] {
        for len in (0..bytes.len()).step_by(step) {
            let _ = read_bytes(&bytes[..len]).map(|document| document.check());
        }
        for offset in (0..bytes.len()).step_by(step) {
            for value in [0, 1, 0x7f, 0xff] {
                let mut bytes = bytes.to_vec();
                bytes[offset] = value;
                if let Ok(mut document) = read_bytes(&bytes) {
                    let _ = document.check();
                    document.sort_for_bytes();
                    let _ = write_bytes(&document, &Header::skyrim_le(), &IdMaps::default());
                    let _ = write_xml(&document);
                }
            }
        }
    }
}

#[test]
fn broken_xml_never_panics() {
    let mut document = read_bytes(DEFAULT_MALE).unwrap();
    document.sort_for_xml();
    let xml = write_xml(&document).unwrap();
    assert!(xml.is_ascii());
    for at in (0..xml.len()).step_by(3) {
        let _ = read_xml(&xml[..at]);
        for replacement in ["", "<", "</", "\"", "é", "(", "9"] {
            let _ = read_xml(&format!("{}{replacement}{}", &xml[..at], &xml[at + 1..]));
        }
    }
}

#[test]
fn byte_error_shows_field_and_bytes() {
    let object = Object::new(HK2010.find("hkbStateMachine").unwrap());
    let mut document = Document::new(&HK2010, Header::skyrim_se());
    document.push("#0001", object);
    let mut bytes = write_bytes(&document, &Header::skyrim_se(), &IdMaps::default()).unwrap();

    let (_, field) = HK2010
        .find("hkbStateMachine")
        .unwrap()
        .field("states")
        .unwrap();
    // The data section starts after the class names.
    let data = u32::from_le_bytes(bytes[0xb4..0xb8].try_into().unwrap());
    let states = usize::try_from(data + field.offset.x64).unwrap();
    bytes[states + 15] = 0; // the flags of the array

    let error = read_bytes(&bytes).unwrap_err();
    assert_eq!(error.offset, states);
    assert_eq!(
        error.place.as_ref().unwrap().to_string(),
        "#0001 hkbStateMachine.states"
    );
    let message = error.to_string();
    assert!(message.contains("this is not an hkArray"), "{message}");
    assert!(message.contains("^^"), "{message}");
}

#[test]
fn xml_error_shows_line_and_field() {
    let error = read_xml(&xml("<hkparam name=\"startStateId\">12x</hkparam>"))
        .map(|_| ())
        .unwrap_err();
    assert_eq!(error.source.line_column(), (2, 29));
    let message = error.to_string();
    assert!(message.contains("but got `12x`"), "{message}");
    assert!(
        message.contains("in #0010 hkbStateMachine.startStateId"),
        "{message}"
    );
}

#[test]
fn xml_errors_say_what_is_expected() {
    let field =
        |name: &str, value: &str| xml_error(&format!("<hkparam name=\"{name}\">{value}</hkparam>"));

    let message = field("startStateId", "2147483648");
    assert!(
        message.contains("`2147483648` does not fit in "),
        "{message}"
    );
    let message = field("startStateMode", "START");
    assert!(message.contains("START_STATE_MODE_DEFAULT, "), "{message}");
    let message = field("wrapAroundStateId", "yes");
    assert!(
        message.contains("expected `true` or `false`, but got `yes`"),
        "{message}"
    );
    let message = xml_error("<hkparam name=\"startStateId\">1");
    assert!(message.contains("expected `</hkparam>`"), "{message}");
    let message = read_xml("<hkobject name=\"#1\" class=\"hkbFoo\"/>")
        .unwrap_err()
        .to_string();
    assert!(message.contains("unknown class `hkbFoo`"), "{message}");
}

#[test]
fn unsupported_versions_are_reported() {
    let mut bytes = DEFAULT_MALE.to_vec();
    bytes[12] = 9;
    let message = read_bytes(&bytes).unwrap_err().to_string();
    let expected = "version 9 is not supported, only 8 (hk2010)";
    assert!(message.contains(expected), "{message}");
    let message = read_xml(r#"<hkpackfile classversion="9">"#).unwrap_err();
    assert!(message.to_string().contains(expected), "{message}");
}

#[test]
fn unknown_and_repeated_fields_are_skipped() {
    let text = xml(
        "<hkparam name=\"unknown\"><hkparam name=\"x\">1</hkparam></hkparam>\n\
         <hkparam name=\"startStateId\">1</hkparam><!-- c -->\n\
         <hkparam name=\"startStateId\">2</hkparam>",
    );
    let document = read_xml(&text).unwrap();
    let object = document.get(document.root().unwrap()).unwrap();
    assert_eq!(object.get("startStateId"), Some(&Value::I32(1)));
}

#[test]
fn names_of_events_and_variables_become_indexes() {
    let text = xml("<hkparam name=\"startStateId\">$eventID[JUMP]$</hkparam>\n\
         <hkparam name=\"returnToPreviousStateEventId\">$variableID[Speed]$</hkparam>");
    let document = read_xml(&text).unwrap();
    assert!(write_xml(&document).unwrap().contains(">$eventID[JUMP]$<"));

    let header = Header::skyrim_se();
    let error = write_bytes(&document, &header, &IdMaps::default()).unwrap_err();
    assert_eq!(
        error.to_string(),
        "there is no event `JUMP`\n  in #0010 hkbStateMachine.startStateId"
    );

    let ids = IdMaps {
        events: ["walk", "jump"].into_iter().collect(),
        variables: ["a", "b", "speed"].into_iter().collect(),
    };
    let bytes = write_bytes(&document, &header, &ids).unwrap();
    let document = read_bytes(&bytes).unwrap();
    let object = document.get(document.root().unwrap()).unwrap();
    assert_eq!(object.get("startStateId"), Some(&Value::I32(1)));
    assert_eq!(
        object.get("returnToPreviousStateEventId"),
        Some(&Value::I32(2))
    );
}

#[test]
fn an_index_must_fit_in_its_field() {
    let mut names = vec!["x"; 200];
    names.push("last");
    let ids = IdMaps {
        events: names.into_iter().collect(),
        ..IdMaps::default()
    };

    // `hkbVariableInfo.type` is `hkInt8`
    let mut document = Document::new(&HK2010, Header::skyrim_se());
    let id = document.push(
        "#0001",
        Object::new(HK2010.find("hkbVariableInfo").unwrap()),
    );
    *document.get_mut(id).unwrap().get_mut("type").unwrap() = Value::EventId("last".into());
    let error = write_bytes(&document, &Header::skyrim_se(), &ids).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("index 200, which does not fit in "),
        "{error}"
    );
}

#[test]
fn a_pointer_to_nothing_cannot_be_written_as_bytes() {
    let text = xml("<hkparam name=\"states\" numelements=\"2\">null #0099</hkparam>");
    let document = read_xml(&text).unwrap();
    assert_eq!(
        document.check()[0].to_string(),
        "#0010 hkbStateMachine.states[1] -> #0099: the object does not exist"
    );
    let error = write_bytes(&document, &Header::skyrim_se(), &IdMaps::default()).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("the object `#0099` does not exist"),
        "{error}"
    );
    assert!(write_xml(&document).unwrap().contains("null #0099\n"));
}

/// `#1 -> #2 -> #1`, and `#3` that nothing points to.
#[test]
fn sort_ends_with_cycles() {
    let text = r##"
<hkobject name="#3" class="hkbStateMachine"/>
<hkobject name="#2" class="hkbStateMachine"><hkparam name="states">#1</hkparam></hkobject>
<hkobject name="#1" class="hkRootLevelContainer"><hkparam name="namedVariants">
    <hkobject><hkparam name="variant">#2</hkparam></hkobject></hkparam></hkobject>"##;
    let names = |document: &Document<'_>| -> Vec<String> {
        document
            .objects()
            .map(|(id, _)| document.name(id).to_string())
            .collect()
    };
    let mut document = read_xml(text).unwrap();
    assert_eq!(names(&document), ["#3", "#2", "#1"]);
    document.sort_for_bytes();
    assert_eq!(names(&document), ["#1", "#2"]);
    document.sort_for_xml();
    assert_eq!(names(&document), ["#2", "#1"]);
}

#[test]
fn all_formats_keep_the_values() {
    let mut document = read_bytes(SKELETON).unwrap();
    document.sort_for_bytes();
    for endian in [Endian::Little, Endian::Big] {
        for mut header in [Header::skyrim_se(), Header::skyrim_le()] {
            header.endian = endian;
            let bytes = write_bytes(&document, &header, &IdMaps::default()).unwrap();
            let read = read_bytes(&bytes).unwrap();
            let objects = |document: &Document<'_>| -> Vec<Object<'static>> {
                let owned = |object: &Object<'_>| Object {
                    class: object.class,
                    fields: object
                        .fields
                        .iter()
                        .map(|v| v.clone().into_owned())
                        .collect(),
                };
                document
                    .objects()
                    .map(|(_, object)| owned(object))
                    .collect()
            };
            assert_eq!(objects(&read), objects(&document));
        }
    }
}

/// The smallest and largest number of each type, and the ones next to them.
#[test]
fn numbers_keep_their_limits() {
    let limits: [(Kind, i128, i128); 8] = [
        (Kind::I8, i8::MIN.into(), i8::MAX.into()),
        (Kind::U8, u8::MIN.into(), u8::MAX.into()),
        (Kind::I16, i16::MIN.into(), i16::MAX.into()),
        (Kind::U16, u16::MIN.into(), u16::MAX.into()),
        (Kind::I32, i32::MIN.into(), i32::MAX.into()),
        (Kind::U32, u32::MIN.into(), u32::MAX.into()),
        (Kind::I64, i64::MIN.into(), i64::MAX.into()),
        (Kind::U64, u64::MIN.into(), u64::MAX.into()),
    ];
    for (kind, min, max) in limits {
        let mut fields = HK2010
            .classes()
            .iter()
            .flat_map(|class| class.fields.iter().map(move |field| (*class, field)));
        let Some((class, field)) = fields.find(|(_, field)| {
            field.kind == kind
                && field.shape == Shape::One
                && field.names.is_none()
                && !field.ignored
        }) else {
            // No class of Skyrim uses these in XML. `Value` has its own test.
            assert!(matches!(kind, Kind::I64 | Kind::U64), "{kind}");
            continue;
        };
        let read = |number: i128| {
            let text = format!(
                "<hkobject name=\"#0001\" class=\"{}\"><hkparam name=\"{}\">{number}</hkparam></hkobject>",
                class.name, field.name
            );
            let document = read_xml(&text).map_err(|error| error.to_string())?;
            let mut header = Header::skyrim_se();
            header.endian = Endian::Big;
            let bytes = write_bytes(&document, &header, &IdMaps::default()).unwrap();
            Ok::<_, String>(write_xml(&read_bytes(&bytes).unwrap()).unwrap())
        };
        for number in [min, max] {
            let xml = read(number).unwrap();
            assert!(
                xml.contains(&format!("\"{}\">{number}<", field.name)),
                "{kind} {number}"
            );
        }
        for number in [min - 1, max + 1] {
            let error = read(number).unwrap_err();
            // `-1` is not a number at all for the parser of unsigned types.
            assert!(error.contains("does not fit in") || number == -1, "{error}");
        }
    }
}
