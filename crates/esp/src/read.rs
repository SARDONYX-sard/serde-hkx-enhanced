//! Plugin -> XML
use crate::{
    COMPRESSED, Error, GROUP, Kind, LARGE,
    text::{self, ShowKind, WINDOWS_1252},
    xml::{escape, push_hex},
};
use std::io::Write;
use stdx::{Reader, num};

/// Writes the XML of a plugin to `out`.
///
/// # Errors
/// The file is no plugin of a supported game, is broken, or `out` has an error.
pub fn to_xml(plugin: &[u8], out: &mut impl Write) -> Result<(), Error> {
    if !plugin.starts_with(b"TES4") {
        return Err(Error::Plugin {
            offset: 0,
            message: match plugin.starts_with(b"TES3") {
                true => "plugins of Morrowind are not supported",
                false => "this is not a plugin",
            },
        });
    }
    // Its first field comes 4 bytes earlier.
    let is_oblivion = plugin.get(20..24) == Some(b"HEDR");
    let mut converter = Converter {
        out,
        buffer: Vec::with_capacity(BUFFER.saturating_mul(2)),
        is_oblivion,
    };
    converter.write(format_args!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<plugin{}>\n",
        if is_oblivion {
            " game=\"oblivion\""
        } else {
            ""
        }
    ));
    converter.items(plugin)?;
    converter.write(format_args!("</plugin>\n"));
    converter.flush()
}

/// Many small writes are slow, even to a buffered file.
const BUFFER: usize = 1 << 16;

struct Converter<'o, W> {
    out: &'o mut W,
    buffer: Vec<u8>,
    is_oblivion: bool,
}

impl<W: Write> Converter<'_, W> {
    /// Writes to the buffer, which cannot fail.
    fn write(&mut self, text: core::fmt::Arguments<'_>) {
        let _ = self.buffer.write_fmt(text);
    }

    fn flush(&mut self) -> Result<(), Error> {
        let result = self.out.write_all(&self.buffer).map_err(Error::Io);
        self.buffer.clear();
        result
    }

    fn indent(&mut self, depth: usize) {
        for _ in 0..depth {
            self.buffer.extend_from_slice(b"  ");
        }
    }

    /// All records and groups of the file.
    fn items(&mut self, plugin: &[u8]) -> Result<(), Error> {
        let mut input = Reader::new(plugin);
        // Where each open group ends
        let mut ends = Vec::new();
        loop {
            if self.buffer.len() >= BUFFER {
                self.flush()?;
            }
            let start = input.position();
            while ends.last() == Some(&start) {
                ends.pop();
                self.indent(ends.len().saturating_add(1));
                self.write(format_args!("</group>\n"));
            }
            let end = ends.last().copied().unwrap_or(plugin.len());
            if start == end {
                return Ok(());
            }
            let error = |message| Error::Plugin {
                offset: start,
                message,
            };
            let too_short = |_| error("the record or group ends too early");
            let kind: Kind = input.array().map_err(too_short)?;
            let size = input.count().map_err(too_short)?;
            let [a, b, c] = [(); 3].map(|()| input.u32());
            let [a, b, c] = [a, b, c].map(|n| n.map_err(too_short));
            let (a, b, c) = (a?, b?, c?);
            let d = match self.is_oblivion {
                true => 0,
                false => input.u32().map_err(too_short)?,
            };

            let depth = ends.len().saturating_add(1);
            self.indent(depth);
            if kind == GROUP {
                let group_end = start.saturating_add(size);
                if group_end < input.position() || group_end > end {
                    return Err(error("the size of the group is wrong"));
                }
                self.write(format_args!("<group type=\"{b}\" label=\""));
                match b {
                    0 => self.write(format_args!("{}\"", ShowKind(a.to_le_bytes()))),
                    _ => self.write(format_args!("{a:08x}\"")),
                }
                self.hex("stamp", c);
                self.hex("unknown", d);
                self.write(format_args!(">\n"));
                ends.push(group_end);
            } else {
                let data = input.take(size).map_err(too_short)?;
                if input.position() > end {
                    return Err(error("the record is larger than its group"));
                }
                let [version, unknown] = [d & 0xffff, d >> 16];
                self.write(format_args!(
                    "<record type=\"{}\" id=\"{b:08x}\"",
                    ShowKind(kind)
                ));
                self.hex("flags", a);
                self.hex("stamp", c);
                if version != 0 {
                    self.write(format_args!(" version=\"{version}\""));
                }
                self.hex("unknown", unknown);
                self.write(format_args!(">\n"));
                if a & COMPRESSED == 0 {
                    self.fields(data, depth);
                } else {
                    let data = decompress(data)
                        .ok_or_else(|| error("the record cannot be decompressed"))?;
                    self.fields(&data, depth);
                }
                self.indent(depth);
                self.write(format_args!("</record>\n"));
            }
        }
    }

    /// An attribute, but not for `0`
    fn hex(&mut self, name: &str, number: u32) {
        if number != 0 {
            self.write(format_args!(" {name}=\"{number:08x}\""));
        }
    }

    fn fields(&mut self, data: &[u8], depth: usize) {
        let depth = depth.saturating_add(1);
        let mut input = Reader::new(data);
        while !input.is_empty() {
            let rest = input.rest();
            self.indent(depth);
            let Some((kind, bytes)) = field(&mut input) else {
                // The game reads them too, so they are kept as they are.
                self.write(format_args!("<rest>"));
                push_hex(&mut self.buffer, rest);
                return self.write(format_args!("</rest>\n"));
            };
            if let Some((text, is_windows)) = text::decode(kind, bytes) {
                self.write(format_args!("<text type=\"{}\"", ShowKind(kind)));
                if is_windows {
                    self.write(format_args!(" encoding=\"{WINDOWS_1252}\""));
                }
                self.write(format_args!(">{}</text>\n", escape(&text)));
            } else {
                self.write(format_args!("<data type=\"{}\">", ShowKind(kind)));
                push_hex(&mut self.buffer, bytes);
                self.write(format_args!("</data>\n"));
            }
        }
    }
}

/// `None`: these are not fields.
fn field<'a>(input: &mut Reader<'a>) -> Option<(Kind, &'a [u8])> {
    let kind = input.array().ok()?;
    let size = usize::from(input.u16().ok()?);
    if kind != LARGE {
        return Some((kind, input.take(size).ok()?));
    }
    // Only if the size is needed. Otherwise the same bytes could not be written again.
    let size = input
        .count()
        .ok()
        .filter(|large| size == 4 && *large > 0xffff)?;
    let kind = input.array().ok()?;
    let 0 = input.u16().ok()? else { return None };
    Some((kind, input.take(size).ok()?))
}

fn decompress(data: &[u8]) -> Option<Vec<u8>> {
    let (size, data) = data.split_first_chunk()?;
    let size = num::to_usize(u32::from_le_bytes(*size));
    miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(data, size).ok()
}
