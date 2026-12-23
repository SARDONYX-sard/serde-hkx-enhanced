//! Hex dump of the bytes around an error.
use core::fmt::{self, Write as _};

const ROW: usize = 16;

/// The row of `offset`, and one row before and after it.
///
/// ```text
///   00000010: 0801 0001 0300 0000 0200 0000 0000 0000  ................
///                       ^^
/// ```
pub fn around(bytes: &[u8], offset: usize) -> String {
    let mut out = String::new();
    // Writing to a `String` cannot fail.
    let _ = write_rows(&mut out, bytes, offset);
    out
}

fn write_rows(out: &mut String, bytes: &[u8], offset: usize) -> fmt::Result {
    let error_row = offset.checked_div(ROW).unwrap_or_default();
    let first = error_row.saturating_sub(1);
    for (row, chunk) in bytes.chunks(ROW).enumerate().skip(first) {
        if row > error_row.saturating_add(1) {
            break;
        }
        write!(out, "  {:08x}:", row.saturating_mul(ROW))?;
        for column in 0..ROW {
            if column.is_multiple_of(2) {
                out.push(' ');
            }
            match chunk.get(column) {
                Some(byte) => write!(out, "{byte:02x}")?,
                None => out.push_str("  "),
            }
        }
        out.push_str("  ");
        for byte in chunk {
            out.push(match byte {
                b' '..=b'~' => char::from(*byte),
                _ => '.',
            });
        }
        out.push('\n');
        if row == error_row {
            let column = offset.checked_rem(ROW).unwrap_or_default();
            let spaces = column.div_euclid(2).saturating_add(1);
            let indent = column
                .saturating_mul(2)
                .saturating_add(spaces)
                .saturating_add(11);
            writeln!(out, "{:indent$}^^", "")?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_is_below_the_byte() {
        let bytes: Vec<u8> = (0..64).collect();
        let dump = around(&bytes, 0x15);
        let lines: Vec<_> = dump.lines().collect();
        let [before, row, mark, after] = lines.as_slice() else {
            panic!("{dump}");
        };
        assert!(before.starts_with("  00000000: 0001 "), "{dump}");
        assert_eq!(row.find("15"), mark.find("^^"), "{dump}");
        assert!(after.starts_with("  00000020:"), "{dump}");
    }

    #[test]
    fn offset_after_the_end_is_fine() {
        assert_eq!(around(&[1, 2], usize::MAX), "");
        assert_eq!(around(&[], 0), "");
    }
}
