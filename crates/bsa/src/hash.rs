//! Games find files by the hashes of their names.

/// Of a folder of a `.bsa`, in lower case with `\` between folders.
pub fn folder(name: &str) -> u64 {
    combine(name.as_bytes(), &[])
}

/// Of a file of a `.bsa`, in lower case.
pub fn file(name: &str) -> u64 {
    let (stem, extension) = name.split_at(name.rfind('.').unwrap_or(name.len()));
    let flags = match extension {
        ".kf" => 0x80,
        ".nif" => 0x8000,
        ".dds" => 0x8080,
        ".wav" => 0x8000_0000,
        _ => 0,
    };
    combine(stem.as_bytes(), extension.as_bytes()) | flags
}

/// ```text
/// bits  0..8   last character
/// bits  8..16  the one before, if there are more than 2
/// bits 16..24  length
/// bits 24..32  first character
/// bits 32..64  hash of the characters between the first and the second last + hash of the extension
/// ```
fn combine(name: &[u8], extension: &[u8]) -> u64 {
    let hash = |bytes: &[u8]| {
        bytes.iter().fold(0u32, |hash, byte| {
            hash.wrapping_mul(0x1003f).wrapping_add(u32::from(*byte))
        })
    };
    let first = name.first().copied().unwrap_or(0);
    let last = name.last().copied().unwrap_or(0);
    let (middle, second_last) = match name {
        [_, middle @ .., second_last, _] => (middle, *second_last),
        _ => (&[][..], 0),
    };
    let [length, ..] = name.len().to_le_bytes();
    let low = u32::from_le_bytes([last, second_last, length, first]);
    let high = hash(middle).wrapping_add(hash(extension));
    u64::from(low) | (u64::from(high) << 32)
}

/// Of a folder, or of a file without its extension, of a `.ba2`. In lower case with `\` between folders.
///
/// CRC-32 with the start value 0, and without the inversion at the end.
pub fn crc32(name: &str) -> u32 {
    name.bytes().fold(0, |crc, byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| {
            (crc >> 1) ^ if crc & 1 == 0 { 0 } else { 0xedb8_8320 }
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// From `Skyrim - Animations.bsa`
    #[test]
    fn same_as_the_game() {
        assert_eq!(
            folder(r"meshes\dungeons\nordic\levers\pullchainanim"),
            0x0028_1e96_6d2b_696d
        );
        assert_eq!(file("norpullchainanim01.hkx"), 0x4d8c_6e71_6e12_3031);
        assert_eq!(crc32(""), 0);
    }
}
