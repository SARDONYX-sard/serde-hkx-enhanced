//! Documents with values in all fields, to compare the output for them with that of hkxcmd. The crate `hkt` also
//! uses it.
#![allow(dead_code, reason = "not each test uses all of it")]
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
    Document, ObjId, Object, Value,
    schema::{Class, EnumRef, Field, HK2010, Kind, Schema, Shape},
};

/// Makes values that are different from each other.
struct Filler {
    seed: u64,
    len: usize,
    /// XML cannot have ignored fields.
    with_ignored: bool,
    target: ObjId,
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
pub fn filled(
    schema: &'static Schema,
    class: &'static Class,
    seed: u64,
    len: usize,
    with_ignored: bool,
) -> Document<'static> {
    let mut document = Document::new(schema);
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
pub fn hash(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in bytes {
        hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// hkxcmd changes some values when it reads a file, e.g. `hkpMotion.gravityFactor` is always 1.
///
/// These are the bytes that are not the same after WIN32 -> WIN32. e.g. `1a0:3f,1a1:80`
pub fn changes(input: &[u8], output: &[u8]) -> String {
    let changes: Vec<_> = input
        .iter()
        .zip(output)
        .enumerate()
        .filter(|(_, (old, new))| old != new && input.len() == output.len())
        .map(|(offset, (_, new))| format!("{offset:x}:{new:02x}"))
        .collect();
    changes.join(",")
}

pub fn apply(changes: &str, bytes: &mut [u8]) {
    for change in changes.split(',').filter(|change| !change.is_empty()) {
        let (offset, byte) = change.split_once(':').unwrap();
        bytes[usize::from_str_radix(offset, 16).unwrap()] = u8::from_str_radix(byte, 16).unwrap();
    }
}

/// The lines for all classes, in their order. It runs in many threads, because hkxcmd is slow.
pub fn for_all_classes(lines_of: impl Fn(&'static Class) -> String + Sync) -> String {
    let classes = HK2010.classes();
    let threads = std::thread::available_parallelism().unwrap().get();
    let lines_of = &lines_of;
    std::thread::scope(|scope| {
        let mut workers = Vec::new();
        for classes in classes.chunks(classes.len().div_ceil(threads)) {
            workers.push(scope.spawn(move || {
                let lines = classes.iter().map(|class| lines_of(class));
                lines.collect::<String>()
            }));
        }
        let lines = workers.into_iter().map(|worker| worker.join().unwrap());
        lines.collect()
    })
}
