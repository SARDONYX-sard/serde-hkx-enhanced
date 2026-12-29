//! The XML and bytes of all classes are the same as those of hkxcmd.
//!
//! `golden.tsv` has the hashes of what hkxcmd wrote. To make it again (about 2 minutes, only on Windows):
//!
//! ```sh
//! HKXCMD=path/to/hkxcmd.exe cargo test -p hkx --test golden -- --ignored
//! ```
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unused_self,
    clippy::unwrap_used,
    reason = "test helpers"
)]
mod common;

use common::{apply, changes, filled, for_all_classes, hash};
use hkx::{
    Endian, Header, IdMaps, Name,
    compare::{Precision, compare},
    from_bytes, from_bytes_with_header, from_xml,
    schema::{Class, HK2010, SCHEMAS, Schema},
    to_bytes, to_xml,
};
use std::fmt::Write as _;

const fn headers() -> [Header; 4] {
    let mut headers = [
        Header::skyrim_se(),
        Header::skyrim_le(),
        Header::skyrim_se(),
        Header::skyrim_le(),
    ];
    headers[2].endian = Endian::Big;
    headers[3].endian = Endian::Big;
    headers
}

const GOLDEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden.tsv");

/// Seed and length of the arrays of each document
const DOCUMENTS: [(u64, usize); 3] = [(1, 0), (2, 1), (3, 17)];

/// The formats of hkxcmd. `None`: XML
fn formats() -> [(&'static str, Option<Header>); 4] {
    let [amd64, win32, _, xbox360] = headers();
    [
        ("XML", None),
        ("WIN32", Some(win32)),
        ("AMD64", Some(amd64)),
        ("XBOX360", Some(xbox360)),
    ]
}

/// Classes that hkxcmd writes in its own way. None of them is in a file of the game.
const DIFFERENT: [(&str, &str); 13] = [
    // It writes them as the types of the file, not as objects.
    ("hkClass", ""),
    ("hkClassEnum", ""),
    ("hkClassEnumItem", ""),
    ("hkClassMember", ""),
    // It makes new values when it reads them.
    ("hkpMalleableConstraintData", ""),
    ("hkpStorageExtendedMeshShape", ""),
    // It does not know the names of its own numbers, because of their sign.
    ("hkMonitorStreamColorTable", "XML"),
    ("hkMonitorStreamColorTableColorPair", "XML"),
    // It calculates another size of the class if the memory is not that of WIN32.
    ("hkpCompressedMeshShape", "AMD64"),
    ("hkpVehicleLinearCastWheelCollide", "AMD64"),
    ("hkpVehicleRayCastWheelCollide", "AMD64"),
    ("hkpWorld", "AMD64"),
    ("hkpWorld", "XBOX360"),
];

fn is_different(class: &str, format: &str) -> bool {
    DIFFERENT
        .iter()
        .any(|(name, only)| *name == class && (only.is_empty() || *only == format))
}

/// What hkxcmd reads
fn input(class: &'static Class, (seed, len): (u64, usize)) -> Vec<u8> {
    let document = filled(&HK2010, class, seed, len, false);
    to_bytes(&document, &headers()[1], &IdMaps::default()).unwrap()
}

/// Columns: class, seed, a hash for each of [`formats`] (`-`: hkxcmd wrote nothing), [`changes`]
#[test]
fn output_is_the_same_as_that_of_hkxcmd() {
    let golden = std::fs::read_to_string(GOLDEN).unwrap();
    assert_eq!(
        golden.lines().count(),
        HK2010.classes().len() * DOCUMENTS.len()
    );
    let (mut same, mut bad) = (0_usize, Vec::new());
    for line in golden.lines() {
        let columns: Vec<_> = line.split('\t').collect();
        let [name, seed, hashes @ .., changes] = columns.as_slice() else {
            panic!("{line}");
        };
        let class = HK2010.find(name).unwrap();
        let which = DOCUMENTS
            .iter()
            .find(|(number, _)| number.to_string() == **seed);
        let mut input = input(class, *which.unwrap());
        apply(changes, &mut input);
        let mut document = from_bytes(&input).unwrap();
        let id = document.objects().next().unwrap().0;
        document.rename(id, Name::Text("#0001".into()));
        for ((format, header), expected) in formats().iter().zip(hashes) {
            if *expected == "-" || is_different(name, format) {
                continue;
            }
            let output = match header {
                Some(header) => to_bytes(&document, header, &IdMaps::default()).unwrap(),
                None => to_xml(&document).unwrap().into_bytes(),
            };
            match format!("{:016x}", hash(&output)) == **expected {
                true => same += 1,
                false => bad.push(format!("{name} {seed} {format}")),
            }
        }
    }
    assert!(bad.is_empty(), "{same} are the same, but not: {bad:#?}");
    assert!(same > 7000, "{same}");
}

/// Writes `golden.tsv`.
#[test]
#[ignore = "needs hkxcmd.exe"]
fn update_golden_with_hkxcmd() {
    let hkxcmd = std::env::var_os("HKXCMD").unwrap();
    let hkxcmd = std::path::absolute(hkxcmd).unwrap();
    let dir = std::env::temp_dir().join(format!("hkx_golden_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    let line = |class: &'static Class, document: (u64, usize)| {
        let input = input(class, document);
        let name = format!("{}_{}", class.name, document.0);
        std::fs::write(dir.join(format!("{name}.hkx")), &input).unwrap();
        let mut line = format!("{}\t{}", class.name, document.0);
        let mut win32 = Vec::new();
        for (format, header) in formats() {
            let extension = if header.is_some() { "hkx" } else { "xml" };
            let output = format!("{name}_{format}.{extension}");
            // It crashes for some classes, e.g. abstract ones.
            let _ = std::process::Command::new(&hkxcmd)
                .current_dir(&dir)
                .args(["convert", &format!("-v:{format}"), &format!("{name}.hkx")])
                .arg(&output)
                .output()
                .unwrap();
            let mut bytes = std::fs::read(dir.join(output)).unwrap_or_default();
            if header.is_none() {
                bytes = with_id_1(&String::from_utf8_lossy(&bytes)).into_bytes();
            }
            match bytes.is_empty() {
                true => line.push_str("\t-"),
                false => write!(line, "\t{:016x}", hash(&bytes)).unwrap(),
            }
            if format == "WIN32" {
                win32 = bytes;
            }
        }
        format!("{line}\t{}\n", changes(&input, &win32))
    };

    let lines = for_all_classes(|class| DOCUMENTS.map(|document| line(class, document)).concat());
    std::fs::write(GOLDEN, lines).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

/// The only object of the XML of hkxcmd gets the name `#0001`. Empty: the XML has no object.
fn with_id_1(xml: &str) -> String {
    let id = xml
        .split_once("toplevelobject=\"")
        .and_then(|(_, rest)| rest.split_once('"'));
    match id {
        Some((id, _)) if xml.contains("<hkobject name=") => xml.replace(id, "#0001"),
        _ => String::new(),
    }
}

/// Of all versions
fn all_classes() -> impl Iterator<Item = (&'static Schema, &'static Class)> {
    SCHEMAS
        .iter()
        .flat_map(|schema| schema.classes().iter().map(move |class| (*schema, *class)))
}

fn headers_of(schema: &Schema) -> Vec<Header> {
    if schema.file_version == HK2010.file_version {
        return headers().to_vec();
    }
    let mut big = Header::fallout4();
    big.endian = Endian::Big;
    vec![Header::fallout4(), big]
}

#[test]
fn values_survive_bytes() {
    for (schema, class) in all_classes() {
        for (seed, len) in [(5, 1), (6, 3)] {
            let document = filled(schema, class, seed, len, true);
            for header in headers_of(schema) {
                let bytes = to_bytes(&document, &header, &IdMaps::default()).unwrap();
                let (read, read_header) = from_bytes_with_header(&bytes).unwrap();
                assert_eq!(read_header, header);
                if let Some(difference) = compare(&document, &read, Precision::Exact) {
                    panic!("{:?}: {difference}", header.pointer_size);
                }
            }
        }
    }
}

#[test]
fn values_survive_xml() {
    for (schema, class) in all_classes() {
        let document = filled(schema, class, 7, 3, false);
        let xml = to_xml(&document).unwrap();
        let read = from_xml(&xml).unwrap();
        if let Some(difference) = compare(&document, &read, Precision::Xml) {
            panic!("{difference}");
        }
        assert_eq!(to_xml(&read).unwrap(), xml);
    }
}
