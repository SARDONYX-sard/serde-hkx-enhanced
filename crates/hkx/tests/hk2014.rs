//! Fallout 4: the other header, `hkRelArray`, and no 32bit files.
#![cfg(feature = "hk2014")]
#![allow(clippy::unwrap_used, reason = "helpers of tests")]
use hkx::{
    Document, Header, IdMaps, Object, Value,
    compare::{Precision, compare},
    read_bytes, read_xml,
    schema::{HK2010, HK2014, PointerSize},
    write_bytes, write_xml,
};

/// `hknpConvexPolytopeShape` has all fields of the type `hkRelArray`.
fn shape(vertices: usize) -> Document<'static> {
    let mut shape = Object::new(HK2014.find("hknpConvexPolytopeShape").unwrap());
    let vectors = |len| {
        let vector = [1.0_f32, 2.0, 3.0, 0.5].map(f32::to_le_bytes).concat();
        Value::Array(vec![Value::Pod(vector.into()); len])
    };
    let face = Value::Struct([Value::U16(1), Value::U8(4), Value::U8(127)].into());
    for (name, value) in [
        ("vertices", vectors(vertices)),
        ("planes", vectors(2)),
        ("faces", Value::Array(vec![face; 3])),
        ("indices", Value::Array(vec![Value::U8(9); 5])),
    ] {
        *shape.get_mut(name).unwrap() = value;
    }
    let mut document = Document::new(&HK2014, Header::fallout4());
    document.push("#0001", shape);
    document
}

fn write(document: &Document<'_>, header: &Header) -> Result<Vec<u8>, String> {
    write_bytes(document, header, &IdMaps::default()).map_err(|error| error.to_string())
}

#[test]
fn rel_arrays_have_a_length_and_a_distance() {
    let document = shape(2);
    let bytes = write(&document, &Header::fallout4()).unwrap();

    // Start of the data section, from the third section header.
    let start = u32::from_le_bytes(*bytes[64 + 2 * 64 + 20..].first_chunk().unwrap());
    let object = &bytes[usize::try_from(start).unwrap()..];
    let number = |at: usize| u16::from_le_bytes(*object[at..].first_chunk().unwrap());
    // The object has 80 bytes. Each array starts at a multiple of 16.
    for (field, len, first) in [(48, 2, 80), (64, 2, 112), (68, 3, 144), (72, 5, 160)] {
        assert_eq!(number(field), len);
        assert_eq!(number(field + 2), first - u16::try_from(field).unwrap());
    }

    let read = read_bytes(&bytes).unwrap();
    assert_eq!(compare(&document, &read, Precision::Exact), None);
}

#[test]
fn a_rel_array_too_far_away_is_an_error() {
    // 4096 * 16 bytes: `planes` is more than `u16::MAX` bytes after its field.
    let error = write(&shape(4096), &Header::fallout4()).unwrap_err();
    assert!(error.contains("too large"), "{error}");
    assert!(
        error.contains("in #0001 hknpConvexPolytopeShape.planes"),
        "{error}"
    );
}

#[test]
fn broken_bytes_never_panic() {
    let bytes = write(&shape(2), &Header::fallout4()).unwrap();
    for offset in 0..bytes.len() {
        let _ = read_bytes(&bytes[..offset]);
        for value in [0, 1, 0x7f, 0xff] {
            let mut bytes = bytes.clone();
            bytes[offset] = value;
            if let Ok(document) = read_bytes(&bytes) {
                let _ = write(&document, &document.header);
                let _ = write_xml(&document);
            }
        }
    }
}

#[test]
fn there_are_no_32bit_files() {
    let document = shape(1);
    let error = write(&document, &document.header_for(PointerSize::Four)).unwrap_err();
    assert!(error.contains("hk2014 has no 32bit files"), "{error}");

    let mut bytes = write(&document, &Header::fallout4()).unwrap();
    bytes[16] = 4;
    let error = read_bytes(&bytes).unwrap_err().to_string();
    assert!(error.contains("hk2014 has no 32bit files"), "{error}");
}

#[test]
fn a_header_of_another_version_is_an_error() {
    let error = write(&shape(1), &Header::skyrim_se()).unwrap_err();
    assert!(error.contains("of hk2014, but the header has file version 8"));

    let mut skyrim = Document::new(&HK2010, Header::skyrim_se());
    skyrim.push("#0001", Object::new(HK2010.find("hkbNode").unwrap()));
    let error = write(&skyrim, &Header::fallout4()).unwrap_err();
    assert!(error.contains("of hk2010, but the header has file version 11"));
}

#[test]
fn xml_has_the_version() {
    let xml = write_xml(&shape(1)).unwrap();
    assert!(
        xml.contains(r#"classversion="11" contentsversion="hk_2014.1.0-r1""#),
        "{xml}"
    );
    let document = read_xml(&xml).unwrap();
    assert_eq!(document.schema.name, "hk2014");
    assert_eq!(document.header, Header::fallout4());
}

#[test]
fn only_animations_have_predicates() {
    let mut document = shape(1);
    document.push(
        "#0002",
        Object::new(HK2014.find("hkaAnimationContainer").unwrap()),
    );
    let header = document.header_for(PointerSize::Eight);
    let mut predicates = vec![0; 16];
    predicates[0] = 20;
    assert_eq!(header.predicates, Some(predicates));
    let bytes = write(&document, &header).unwrap();
    assert_eq!(read_bytes(&bytes).unwrap().header, header);
}
