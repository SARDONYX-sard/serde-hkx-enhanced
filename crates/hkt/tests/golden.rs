//! The tag files of all classes are the same as those of hkxcmd, and can be read again.
//!
//! `golden.tsv` has the hashes of what hkxcmd wrote. To make it again (about 2 minutes, only on Windows):
//!
//! ```sh
//! HKXCMD=path/to/hkxcmd.exe cargo test -p hkt --test golden -- --ignored
//! ```
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    reason = "test helpers"
)]
#[path = "../../hkx/tests/common/mod.rs"]
mod common;

use common::{apply, changes, filled, for_all_classes, hash};
use hkx::{
    Document, Header, IdMaps, Name, Value,
    compare::{Precision, compare},
    schema::{Class, HK2010, Kind},
};
use std::fmt::Write as _;

const GOLDEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden.tsv");

/// Of the values of each class
const SEEDS: [u64; 3] = [11, 12, 13];

/// Classes that hkxcmd writes in its own way. None of them is in a file of the game.
///
/// `""`: both formats
const DIFFERENT: [(&str, &str); 14] = [
    // It makes new values when it reads them.
    ("hkpBallSocketChainData", ""),
    ("hkpBreakableConstraintData", ""),
    ("hkpGenericConstraintData", ""),
    ("hkpMalleableConstraintData", ""),
    ("hkpPoweredChainData", ""),
    ("hkpStiffSpringChainData", ""),
    // The test has pointers to objects of the wrong class, which it converts.
    ("hkpConstraintChainInstance", ""),
    ("hkpConstraintInstance", ""),
    ("hkpSerializedAgentNnEntry", ""),
    // It loses the color in hkx files, so `changes` has a wrong one.
    ("hkMonitorStreamColorTable", ""),
    ("hkMonitorStreamColorTableColorPair", ""),
    // It also defines the class of the motion (e.g. `hkpBoxMotion`), but does not use it.
    ("hkpEntity", "hkt"),
    ("hkpRigidBody", "hkt"),
    // It defines the class twice.
    ("hkpSerializedSubTrack1nInfo", "xml"),
];

/// Values that hkxcmd can write
struct Fitter {
    seed: u64,
    /// Can other objects point to one of this class?
    has_references: bool,
}

impl Fitter {
    const fn next(&mut self, limit: usize) -> usize {
        self.seed = self
            .seed
            .wrapping_mul(0x5851_F42D_4C95_7F2D)
            .wrapping_add(1);
        (self.seed >> 33) as usize % limit
    }

    fn fields(&mut self, class: &'static Class, fields: &mut [Value<'_>]) {
        for (field, value) in class.fields.iter().zip(fields) {
            if field.ignored {
                continue;
            }
            match value {
                Value::Array(values) => {
                    let is_tuple = matches!(field.shape, hkx::schema::Shape::Fixed(_));
                    if !is_tuple {
                        values.truncate(self.next(4));
                    }
                    let is_zero = is_tuple && field.kind != Kind::Struct && self.next(3) == 0;
                    for value in values {
                        match is_zero {
                            true => *value = zero(value),
                            false => self.value(field.class, value),
                        }
                    }
                }
                value if field.kind != Kind::Struct && self.next(4) == 0 => *value = zero(value),
                value => self.value(field.class, value),
            }
        }
    }

    fn value(&mut self, class: Option<&'static Class>, value: &mut Value<'_>) {
        match value {
            Value::Struct(fields) => self.fields(class.unwrap(), fields),
            Value::Pointer(target) if !self.has_references => *target = None,
            // It only has 32 bits.
            Value::U64(number) => *number &= 0x7fff_ffff,
            Value::I64(number) => *number = i64::from(*number as i32),
            _ => {}
        }
    }
}

fn zero(value: &Value<'_>) -> Value<'static> {
    match value {
        Value::Bool(_) => Value::Bool(false),
        Value::Char(_) => Value::Char(0),
        Value::F32(_) => Value::F32(0.0),
        Value::Half(_) => Value::Half(0),
        Value::Pod(bytes) => Value::Pod(vec![0; bytes.len()].into()),
        Value::String(_) => Value::String(None),
        Value::Pointer(_) => Value::Pointer(None),
        value => {
            let kinds = [
                Kind::I8,
                Kind::U8,
                Kind::I16,
                Kind::U16,
                Kind::I32,
                Kind::U32,
                Kind::I64,
                Kind::U64,
                Kind::Ulong,
            ];
            let mut zeros = kinds.iter().map(|kind| Value::from_bits(*kind, 0).unwrap());
            let same = |zero: &Value<'_>| zero.type_name() == value.type_name();
            zeros
                .find(same)
                .unwrap_or_else(|| value.clone().into_owned())
        }
    }
}

fn is_referenced(class: &'static Class) -> bool {
    let mut next = Some(class);
    while let Some(class) = next {
        if class.name == "hkReferencedObject" {
            return true;
        }
        next = class.parent;
    }
    false
}

/// What hkxcmd reads
fn input(class: &'static Class, seed: u64) -> Vec<u8> {
    let mut document = filled(&HK2010, class, seed, 3, false);
    let mut fitter = Fitter {
        seed,
        has_references: is_referenced(class),
    };
    let id = document.root().unwrap();
    fitter.fields(class, &mut document.get_mut(id).unwrap().fields);
    hkx::to_bytes(&document, &Header::skyrim_le(), &IdMaps::default()).unwrap()
}

fn read<'a>(bytes: &'a [u8]) -> Document<'a> {
    let mut document = hkx::from_bytes(bytes).unwrap();
    let id = document.root().unwrap();
    document.rename(id, Name::Text("#0001".into()));
    document
}

/// Columns: class, seed, hashes of the bytes and the XML (`-`: hkxcmd wrote nothing), [`changes`]
#[test]
fn output_is_the_same_as_that_of_hkxcmd() {
    let golden = std::fs::read_to_string(GOLDEN).unwrap();
    assert_eq!(golden.lines().count(), HK2010.classes().len() * SEEDS.len());
    let (mut same, mut bad) = (0_usize, Vec::new());
    for line in golden.lines() {
        let columns: Vec<_> = line.split('\t').collect();
        let [name, seed, bytes, xml, changes] = columns.as_slice() else {
            panic!("{line}");
        };
        let mut input = input(HK2010.find(name).unwrap(), seed.parse().unwrap());
        apply(changes, &mut input);
        let document = read(&input);
        let ids = IdMaps::default();
        let is_different = |format| {
            DIFFERENT
                .iter()
                .any(|(class, only)| class == name && (only.is_empty() || *only == format))
        };
        if *bytes != "-" && !is_different("hkt") {
            let output = hkt::to_bytes(&document, &ids, false).unwrap();
            match format!("{:016x}", hash(&output)) == **bytes {
                true => same += 1,
                false => bad.push(format!("{name} {seed} hkt")),
            }
        }
        if *xml != "-" && !is_different("xml") {
            let output = hkt::to_xml(&document, &ids, false).unwrap();
            match format!("{:016x}", hash(output.as_bytes())) == **xml {
                true => same += 1,
                false => bad.push(format!("{name} {seed} xml")),
            }
        }
    }
    assert!(bad.is_empty(), "{same} are the same, but not: {bad:#?}");
    assert!(same > 3500, "{same}");
}

/// Writes `golden.tsv`.
#[test]
#[ignore = "needs hkxcmd.exe"]
fn update_golden_with_hkxcmd() {
    let hkxcmd = std::env::var_os("HKXCMD").unwrap();
    let hkxcmd = std::path::absolute(hkxcmd).unwrap();
    let dir = std::env::temp_dir().join(format!("hkt_golden_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    let line = |class: &'static Class, seed: u64| {
        let input = input(class, seed);
        let name = format!("{}_{seed}", class.name);
        std::fs::write(dir.join(format!("{name}.hkx")), &input).unwrap();
        let output = |format: &str, output: String| {
            // It crashes for some classes, e.g. abstract ones.
            let _ = std::process::Command::new(&hkxcmd)
                .current_dir(&dir)
                .args(["convert", &format!("-v:{format}"), &format!("{name}.hkx")])
                .arg(&output)
                .output()
                .unwrap();
            std::fs::read(dir.join(output)).unwrap_or_default()
        };
        let mut line = format!("{}\t{seed}", class.name);
        for bytes in [
            output("TAGFILE", format!("{name}.hkt")),
            output("TAGXML", format!("{name}.xml")),
        ] {
            match bytes.is_empty() {
                true => line.push_str("\t-"),
                false => write!(line, "\t{:016x}", hash(&bytes)).unwrap(),
            }
        }
        let win32 = output("WIN32", format!("{name}_win32.hkx"));
        format!("{line}\t{}\n", changes(&input, &win32))
    };
    let lines = for_all_classes(|class| SEEDS.map(|seed| line(class, seed)).concat());
    std::fs::write(GOLDEN, lines).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn values_survive() {
    for class in HK2010.classes() {
        for (seed, len) in [(5, 1), (6, 3)] {
            for with_ignored in [false, true] {
                let mut document = filled(&HK2010, class, seed, len, with_ignored);
                let id = document.root().unwrap();
                document.rename(id, Name::Text("#0001".into()));
                let ids = IdMaps::default();
                let precision = match with_ignored {
                    true => Precision::Exact,
                    false => Precision::Xml,
                };

                let bytes = hkt::to_bytes(&document, &ids, with_ignored).unwrap();
                let read = hkt::from_bytes(&bytes).unwrap();
                if let Some(difference) = compare(&document, &read, precision) {
                    panic!("bytes: {difference}");
                }
                let again = hkt::to_bytes(&read, &ids, with_ignored).unwrap();
                assert!(again == bytes, "{}", class.name);

                let xml = hkt::to_xml(&document, &ids, with_ignored).unwrap();
                let read = hkt::from_xml(&xml).unwrap();
                if let Some(difference) = compare(&document, &read, precision) {
                    panic!("XML: {difference}");
                }
                assert_eq!(hkt::to_xml(&read, &ids, with_ignored).unwrap(), xml);
            }
        }
    }
}
