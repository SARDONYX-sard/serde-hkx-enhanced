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
use hkx::{
    Document, Endian, Header, IdMaps, Name, Object, Value,
    compare::{Precision, compare},
    read_bytes, read_xml,
    schema::{Class, EnumRef, Field, HK2010, Kind, PointerSize, SCHEMAS, Schema, Shape},
    write_bytes, write_xml,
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

/// Makes values that are different from each other.
struct Filler {
    seed: u64,
    len: usize,
    /// XML cannot have ignored fields.
    with_ignored: bool,
    target: hkx::ObjId,
}

impl Filler {
    const fn next(&mut self) -> u64 {
        // splitmix64
        self.seed = self.seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut n = self.seed;
        n = (n ^ (n >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        n = (n ^ (n >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        n ^ (n >> 31)
    }

    fn fields(&mut self, class: &'static Class, depth: usize) -> Box<[Value<'static>]> {
        class
            .fields
            .iter()
            .map(|field| match field.ignored && !self.with_ignored {
                true => Value::default_of(field),
                false => self.field(field, depth),
            })
            .collect()
    }

    fn field(&mut self, field: &'static Field, depth: usize) -> Value<'static> {
        let len = match field.shape {
            Shape::One => return self.element(field, depth),
            Shape::Fixed(len) => usize::try_from(len).unwrap(),
            _ if field.kind == Kind::Void || depth > 4 => 0,
            _ => self.len,
        };
        Value::Array((0..len).map(|_| self.element(field, depth)).collect())
    }

    fn element(&mut self, field: &'static Field, depth: usize) -> Value<'static> {
        let random = self.next();
        if let Some(names) = field.names {
            let bits = match names {
                EnumRef::Enum(names) => {
                    let index = random as usize % names.items.len();
                    names.items[index].1 as u64
                }
                EnumRef::Flags(_) => random,
            };
            return Value::from_bits(field.kind, bits).unwrap();
        }
        let real = |shift: u32| ((random >> shift) as i16 as f32) / 64.0;
        match field.kind {
            Kind::Bool => Value::Bool(random & 1 == 1),
            Kind::Char => Value::Char(b'a' + (random % 26) as u8),
            Kind::F32 => Value::F32(real(0)),
            Kind::Half => Value::Half(((real(0).to_bits()) >> 16) as u16),
            Kind::String => Value::String(match random % 5 {
                0 => None,
                1 => Some("".into()),
                n => Some(format!(" a&<b>é {}", "x".repeat(n as usize * 7)).into()),
            }),
            Kind::Pointer => Value::Pointer((random & 3 != 0).then_some(self.target)),
            // `hkVariant` cannot be read from XML if the pointers are not null.
            Kind::Variant => Value::Variant {
                object: None,
                class: None,
            },
            Kind::Struct => Value::Struct(self.fields(field.class.unwrap(), depth + 1)),
            kind => match Value::from_bits(kind, random) {
                // x86 has only 4 bytes.
                Some(Value::Ulong(n)) => Value::Ulong(n & 0xffff_ffff),
                Some(integer) => integer,
                None => self.math(field, real),
            },
        }
    }

    /// Numbers that XML does not have are the default ones.
    fn math(&self, field: &Field, real: impl Fn(u32) -> f32) -> Value<'static> {
        let columns: &[usize] = match field.kind {
            Kind::Vector4 | Kind::Quaternion => &[4],
            Kind::Matrix3 | Kind::Rotation => &[3, 3, 3],
            Kind::QsTransform => &[3, 4, 3],
            Kind::Matrix4 => &[4; 4],
            Kind::Transform => &[3; 4],
            kind => panic!("{kind}"),
        };
        let mut bytes = Vec::new();
        for (row, columns) in columns.iter().enumerate() {
            for column in 0..4 {
                let number = match column < *columns {
                    true => real((row * 4 + column) as u32),
                    false if field.kind == Kind::Transform && row == 3 => 1.0,
                    false => 0.0,
                };
                bytes.extend(number.to_le_bytes());
            }
        }
        Value::Pod(bytes.into())
    }
}

/// `#0001` of `class`, with pointers to itself.
fn filled(
    schema: &'static Schema,
    class: &'static Class,
    seed: u64,
    len: usize,
    with_ignored: bool,
) -> Document<'static> {
    let mut document = Document::new(schema, Header::skyrim_se());
    document.header = document.header_for(PointerSize::Eight);
    let target = document.push("#0001", Object::new(class));
    let mut filler = Filler {
        seed,
        len,
        with_ignored,
        target,
    };
    document.get_mut(target).unwrap().fields = filler.fields(class, 0);
    document
}

/// FNV-1a. The hash of the standard library can change.
fn hash(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in bytes {
        hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
    }
    hash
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
    write_bytes(&document, &headers()[1], &IdMaps::default()).unwrap()
}

/// hkxcmd changes some values when it reads a file, e.g. `hkpMotion.gravityFactor` is always 1.
///
/// These are the bytes that are not the same after WIN32 -> WIN32. e.g. `1a0:3f,1a1:80`
fn changes(input: &[u8], output: &[u8]) -> String {
    let changes: Vec<_> = input
        .iter()
        .zip(output)
        .enumerate()
        .filter(|(_, (old, new))| old != new && input.len() == output.len())
        .map(|(offset, (_, new))| format!("{offset:x}:{new:02x}"))
        .collect();
    changes.join(",")
}

fn apply(changes: &str, bytes: &mut [u8]) {
    for change in changes.split(',').filter(|change| !change.is_empty()) {
        let (offset, byte) = change.split_once(':').unwrap();
        bytes[usize::from_str_radix(offset, 16).unwrap()] = u8::from_str_radix(byte, 16).unwrap();
    }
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
        let mut document = read_bytes(&input).unwrap();
        let id = document.objects().next().unwrap().0;
        document.rename(id, Name::Text("#0001".into()));
        for ((format, header), expected) in formats().iter().zip(hashes) {
            if *expected == "-" || is_different(name, format) {
                continue;
            }
            let output = match header {
                Some(header) => write_bytes(&document, header, &IdMaps::default()).unwrap(),
                None => write_xml(&document).unwrap().into_bytes(),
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

    let classes = HK2010.classes();
    let threads = std::thread::available_parallelism().unwrap().get();
    let line = &line;
    let lines = std::thread::scope(|scope| {
        let mut workers = Vec::new();
        for classes in classes.chunks(classes.len().div_ceil(threads)) {
            workers.push(scope.spawn(move || {
                let mut lines = String::new();
                for class in classes {
                    lines.extend(DOCUMENTS.map(|document| line(class, document)));
                }
                lines
            }));
        }
        let mut lines = String::new();
        for worker in workers {
            lines.push_str(&worker.join().unwrap());
        }
        lines
    });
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
                let bytes = write_bytes(&document, &header, &IdMaps::default()).unwrap();
                let read = read_bytes(&bytes).unwrap();
                assert_eq!(read.header, header);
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
        let xml = write_xml(&document).unwrap();
        let read = read_xml(&xml).unwrap();
        if let Some(difference) = compare(&document, &read, Precision::Xml) {
            panic!("{difference}");
        }
        assert_eq!(write_xml(&read).unwrap(), xml);
    }
}
