//! Hex dump of a whole file.
//!
//! ```text
//! 00000000: 57 e0 e0 57 10 c0 c0 10 00 00 00 00 08 00 00 00  W..W............
//! ```
use crate::error::{Error, Result};
use std::fmt::Write as _;

const ROW: usize = 16;

pub fn from_bytes(bytes: &[u8]) -> String {
    let mut out = String::new();
    for (offset, chunk) in (0_usize..).step_by(ROW).zip(bytes.chunks(ROW)) {
        // Writing to a `String` cannot fail.
        let _ = write!(out, "{:08x}: ", offset);
        for column in 0..ROW {
            let _ = match chunk.get(column) {
                Some(byte) => write!(out, "{byte:02x} "),
                None => write!(out, "   "),
            };
        }
        out.push(' ');
        for byte in chunk {
            out.push(match byte {
                b' '..=b'~' => char::from(*byte),
                _ => '.',
            });
        }
        out.push('\n');
    }
    out
}

/// # Errors
/// A line is not `<offset>: <bytes>  <text>`.
pub fn to_bytes(dump: &str) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    for (number, line) in (1..).zip(dump.lines()) {
        if line.trim().is_empty() {
            continue;
        }
        match row(line) {
            Some(row) => bytes.extend(row),
            None => {
                return Err(Error::InvalidHexDump {
                    line: number,
                    text: line.to_owned(),
                });
            }
        }
    }
    Ok(bytes)
}

fn row(line: &str) -> Option<Vec<u8>> {
    let (_, rest) = line.split_once(": ")?;
    // Without the text at the end
    let hex = rest.get(..ROW * 3).unwrap_or(rest);
    hex.split_whitespace()
        .map(|byte| u8::from_str_radix(byte, 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DUMP: &str = "\
00000000: 57 e0 e0 57 10 c0 c0 10 00 00 00 00 08 00 00 00  W..W............
00000010: 68 6b 5f 32 20                                   hk_2 \n";

    #[test]
    fn there_and_back() {
        let bytes = to_bytes(DUMP).unwrap();
        assert_eq!(bytes.len(), 21);
        assert_eq!(from_bytes(&bytes), DUMP);
    }

    #[test]
    fn other_text_is_an_error() {
        let error = to_bytes("00000000: 57 e0\n00000010: xy\n").unwrap_err();
        assert_eq!(
            error.to_string(),
            "line 2 is not a hex dump: `00000010: xy`"
        );
    }
}
