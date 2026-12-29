//! Names of enum items and flags.
use core::fmt::Write as _;
use havok_document::Value;
use hkx_schema::{Enum, EnumRef, Kind};
use std::borrow::Cow;

/// Reads an enum item or flags. e.g. `BLEND_CURVE_SMOOTH`, `FLAG_A|FLAG_B|0x100`, `3`
///
/// XML comments are skipped. e.g. hkxcmd writes `<!-- UNKNOWN BITS -->0x1680`
///
/// # Errors
/// A message that shows the names the enum has.
pub fn parse_names(kind: Kind, names: EnumRef, text: &str) -> Result<Value<'static>, String> {
    let text = &remove_comments(text);
    let bits = match names {
        EnumRef::Enum(names) => item(names, text.trim())?,
        EnumRef::Flags(names) => flags(names, text)?,
    };
    match Value::from_bits(kind, bits) {
        Some(value) => Ok(value),
        None => Err(format!("{kind} is not an integer")),
    }
}

fn remove_comments(text: &str) -> Cow<'_, str> {
    if !text.contains("<!--") {
        return Cow::Borrowed(text);
    }
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, comment)) = rest.split_once("<!--") {
        out.push_str(before);
        rest = match comment.split_once("-->") {
            Some((_, after)) => after,
            None => "",
        };
    }
    out.push_str(rest);
    Cow::Owned(out)
}

fn flags(names: &Enum, text: &str) -> Result<u64, String> {
    let mut bits = 0;
    for name in text.split('|') {
        let name = name.trim();
        if !name.is_empty() {
            bits |= item(names, name)?;
        }
    }
    Ok(bits)
}

/// The bits of a name or number. Numbers can be larger than the field: only the low bits are used.
///
/// e.g. the original writes `0xfffff300` for a 16 bit field.
fn item(names: &Enum, name: &str) -> Result<u64, String> {
    const SHOWN: usize = 8;

    for (item, value) in names.items {
        if item.eq_ignore_ascii_case(name) {
            return Ok(value.cast_unsigned());
        }
    }
    if let Some(bits) = number(name) {
        return Ok(bits);
    }
    let mut expected: Vec<_> = names
        .items
        .iter()
        .take(SHOWN)
        .map(|(item, _)| *item)
        .collect();
    if names.items.len() > SHOWN {
        expected.push("...");
    }
    Err(format!(
        "expected {} ({}) or a number, but got `{name}`",
        names.name,
        expected.join(", ")
    ))
}

fn number(text: &str) -> Option<u64> {
    if let Some((prefix, digits)) = text.split_at_checked(2) {
        let radix = match prefix {
            "0x" | "0X" => 16,
            "0o" | "0O" => 8,
            "0b" | "0B" => 2,
            _ => 10,
        };
        if radix != 10 {
            return u64::from_str_radix(&digits.replace('_', ""), radix).ok();
        }
    }
    match text.parse::<i64>() {
        Ok(number) => Some(number.cast_unsigned()),
        Err(_) => text.parse().ok(),
    }
}

/// Writes the names of an enum item or of flags. `bits` are those of `value`.
pub fn write_names(out: &mut String, names: EnumRef, value: &Value<'_>, bits: u64) {
    match names {
        EnumRef::Enum(names) => write_item(out, names, value, bits),
        EnumRef::Flags(names) => write_flags(out, names, value, bits),
    }
}

/// A number without a name is written as it is.
fn write_item(out: &mut String, names: &Enum, value: &Value<'_>, bits: u64) {
    let item = names.items.iter().find(|(_, item)| {
        // The low bits are compared, because items of unsigned enums can be stored in signed fields.
        low_bits(value, *item) == bits
    });
    match item {
        Some((name, _)) => out.push_str(name),
        None => write_integer(out, value),
    }
}

/// Names joined with `|`, the highest first, as hkxcmd writes them. Bits without a name are added as a number.
///
/// e.g. `FLAG_HIDDEN|FLAG_NONE|<!-- UNKNOWN BITS -->0xfc0`
fn write_flags(out: &mut String, names: &Enum, value: &Value<'_>, bits: u64) {
    if bits == 0 {
        out.push('0');
        return;
    }
    let mut remaining = bits;
    let mut separator = "";
    for (name, item) in names.items.iter().rev() {
        if remaining == 0 {
            break;
        }
        let item = low_bits(value, *item);
        // An item without bits is written too, if there are bits left.
        if remaining & item == item {
            out.push_str(separator);
            out.push_str(name);
            separator = "|";
            remaining &= !item;
        }
    }
    if remaining != 0 {
        out.push_str(separator);
        // hkxcmd writes negative numbers of small types as 32 bits.
        let bits = match value {
            Value::I8(_) | Value::U8(_) => sign_extended(remaining, 8),
            Value::I16(_) | Value::U16(_) => sign_extended(remaining, 16),
            _ => remaining,
        };
        let _ = write!(out, "<!-- UNKNOWN BITS -->{bits:#x}");
    }
}

/// Writes an integer in decimal.
pub fn write_integer(out: &mut String, value: &Value<'_>) {
    // Writing to a `String` cannot fail.
    let _ = match value {
        Value::I8(v) => write!(out, "{v}"),
        Value::I16(v) => write!(out, "{v}"),
        Value::I32(v) => write!(out, "{v}"),
        Value::I64(v) => write!(out, "{v}"),
        unsigned => write!(out, "{}", unsigned.bits().unwrap_or_default()),
    };
}

/// The bits of a number of `size` bits as an `i32`.
const fn sign_extended(bits: u64, size: u32) -> u64 {
    let is_negative = bits >> size.saturating_sub(1) & 1 == 1;
    match is_negative {
        true => bits | (0xffff_ffff_u64 >> size << size),
        false => bits,
    }
}

/// The bits of `item` when it is stored in the type of `value`.
fn low_bits(value: &Value<'_>, item: i64) -> u64 {
    let mask = match value {
        Value::I8(_) | Value::U8(_) => u64::from(u8::MAX),
        Value::I16(_) | Value::U16(_) => u64::from(u16::MAX),
        Value::I32(_) | Value::U32(_) => u64::from(u32::MAX),
        _ => u64::MAX,
    };
    item.cast_unsigned() & mask
}

#[cfg(test)]
mod tests {
    use super::*;
    use hkx_schema::HK2010;

    #[test]
    fn flags_can_be_names_and_numbers() {
        let class = HK2010.find("hkbStateMachineTransitionInfo").unwrap();
        let (_, field) = class.field("flags").unwrap();
        let read = |text| parse_names(field.kind, field.names.unwrap(), text);
        assert_eq!(read("FLAG_DISABLE_CONDITION | 0x1"), read("0x101"));
        assert_eq!(read("<!-- UNKNOWN BITS -->0x1680"), read("0x1680"));
        assert_eq!(
            read("FLAG_DISABLE_CONDITION<!-- a --><!-- b -->|1"),
            read("0x101")
        );
        assert!(read("FLAG_NOTHING").unwrap_err().contains("FLAG_"));
    }
}
