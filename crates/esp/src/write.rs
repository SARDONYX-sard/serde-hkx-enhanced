//! XML -> plugin
use crate::{
    COMPRESSED, Error, GROUP, Kind, LARGE,
    text::{self, WINDOWS_1252, parse_kind},
    xml::{Attributes, Event, Scanner, parse_hex},
};
use miniz_oxide::deflate::compress_to_vec_zlib;
use std::{
    borrow::Cow,
    num::NonZero,
    ops::Range,
    panic::resume_unwind,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
    thread,
};

/// Makes a plugin from the XML of [`to_xml`](crate::to_xml).
///
/// # Errors
/// The XML is not valid, or something is too large for a plugin.
pub fn from_xml(xml: &str) -> Result<Vec<u8>, Error> {
    let mut scanner = Scanner::new(xml);
    let result = plugin(&mut scanner);
    result.map_err(|message| scanner.error(message))
}

type Result<T, E = &'static str> = std::result::Result<T, E>;

/// A record or a group whose end is not known yet
struct Open {
    /// Where its header starts in the plugin
    start: usize,
    is_group: bool,
}

fn plugin(xml: &mut Scanner<'_>) -> Result<Vec<u8>> {
    let is_oblivion = match xml.next()? {
        Some(Event::Start {
            name: "plugin",
            attributes,
            is_closed: false,
        }) => attributes.get("game") == Some("oblivion"),
        _ => return Err("expected `<plugin>`"),
    };
    let mut writer = Writer {
        out: Vec::new(),
        groups: Vec::new(),
        compressed: Vec::new(),
        header: if is_oblivion { 20 } else { 24 },
    };
    let mut open: Vec<Open> = Vec::new();
    let mut bytes = Vec::new();
    loop {
        let is_in_record = open.last().is_some_and(|open| !open.is_group);
        match xml.next()?.ok_or("the file ends too early")? {
            Event::Start {
                name: name @ ("record" | "group"),
                attributes,
                is_closed,
            } if !is_in_record => {
                let item = Open {
                    start: writer.out.len(),
                    is_group: name == "group",
                };
                writer.start(item.is_group, &attributes)?;
                match is_closed {
                    true => writer.end(&item)?,
                    false => open.push(item),
                }
            }
            Event::Start {
                name: name @ ("text" | "data" | "rest"),
                attributes,
                is_closed,
            } if is_in_record => {
                let content = match is_closed {
                    true => Cow::Borrowed(""),
                    false => xml.text(name)?,
                };
                match name {
                    "text" => writer.field(&attributes, &encode(&content, &attributes)?)?,
                    "data" => {
                        bytes.clear();
                        parse_hex(&content, &mut bytes).ok_or(NO_BYTES)?;
                        writer.field(&attributes, &bytes)?;
                    }
                    _ => parse_hex(&content, &mut writer.out).ok_or(NO_BYTES)?,
                }
            }
            Event::Start { .. } => return Err("this tag is not known, or not allowed here"),
            Event::End(name) => match (open.pop(), name) {
                (Some(item), "record") if !item.is_group => writer.end(&item)?,
                (Some(item), "group") if item.is_group => writer.end(&item)?,
                (None, "plugin") => return writer.finish(),
                _ => return Err("another tag must be closed first"),
            },
        }
    }
}

/// The bytes of a text, with the NUL at its end
fn encode(text: &str, attributes: &Attributes<'_>) -> Result<Vec<u8>> {
    let mut bytes = match attributes.get("encoding") {
        None | Some("utf-8") => text.as_bytes().to_vec(),
        Some(WINDOWS_1252) => {
            let bytes: Option<Vec<u8>> = text.chars().map(text::encode).collect();
            bytes.ok_or("a letter is not in Windows-1252. Remove `encoding` to use UTF-8")?
        }
        Some(_) => return Err("the encoding must be `utf-8` or `windows-1252`"),
    };
    bytes.push(0);
    Ok(bytes)
}

struct Writer {
    out: Vec<u8>,
    /// Size of the headers of records and groups
    header: usize,
    /// All groups. Their size depends on the compressed records in them.
    groups: Vec<Range<usize>>,
    /// The fields of all records to compress. This is slow, so it is done at the end, in parallel.
    compressed: Vec<Range<usize>>,
}

impl Writer {
    fn start(&mut self, is_group: bool, attributes: &Attributes<'_>) -> Result<()> {
        let hex = |name| match attributes.get(name) {
            Some(text) => {
                u32::from_str_radix(text, 16).map_err(|_| "expected a number such as `000001ff`")
            }
            None => Ok(0),
        };
        let decimal = |name| match attributes.get(name) {
            Some(text) => text.parse::<u32>().map_err(|_| "expected a number"),
            None => Ok(0),
        };
        let (kind, numbers) = if is_group {
            let kind = decimal("type")?;
            let label = match kind {
                0 => u32::from_le_bytes(attribute_kind(attributes, "label")?),
                _ => hex("label")?,
            };
            (GROUP, [label, kind, hex("stamp")?, hex("unknown")?])
        } else {
            let [version, unknown] = [decimal("version")?, hex("unknown")?];
            if version > 0xffff || unknown > 0xffff {
                return Err("`version` or `unknown` is too large");
            }
            let last = version | (unknown << 16);
            let id = attributes.get("id").ok_or("`id` is missing")?;
            let id = u32::from_str_radix(id, 16)
                .map_err(|_| "`id` must be a number such as `01000800`")?;
            let kind = attribute_kind(attributes, "type")?;
            (kind, [hex("flags")?, id, hex("stamp")?, last])
        };
        let start = self.out.len();
        self.out.extend_from_slice(&kind);
        self.out.extend_from_slice(&[0; 4]); // The size, see `end`
        for number in numbers {
            self.out.extend_from_slice(&number.to_le_bytes());
        }
        self.out.truncate(start.saturating_add(self.header));
        Ok(())
    }

    fn end(&mut self, item: &Open) -> Result<()> {
        let end = self.out.len();
        let content = item.start.saturating_add(self.header);
        if item.is_group {
            self.groups.push(item.start..end);
        } else if self.flags(item) & COMPRESSED != 0 {
            self.compressed.push(content..end);
        } else {
            self.set_size(item.start, end.saturating_sub(content))?;
        }
        Ok(())
    }

    fn set_size(&mut self, start: usize, size: usize) -> Result<()> {
        let size = u32::try_from(size).map_err(|_| TOO_LARGE)?;
        let place = self.out.get_mut(start.saturating_add(4)..);
        if let Some(place) = place.and_then(<[u8]>::first_chunk_mut) {
            *place = size.to_le_bytes();
        }
        Ok(())
    }

    /// Compresses the records, and sets the sizes that depend on it.
    fn finish(mut self) -> Result<Vec<u8>> {
        let records = std::mem::take(&mut self.compressed);
        let packed = compress(&self.out, &records)?;
        // How many bytes are gone up to the end of each record. Can be negative for tiny ones.
        let mut change = 0_isize;
        let mut changes = Vec::with_capacity(records.len());
        for (record, packed) in records.iter().zip(&packed) {
            change = change
                .saturating_add_unsigned(packed.len())
                .saturating_sub_unsigned(record.len());
            changes.push(change);
            self.set_size(record.start.saturating_sub(self.header), packed.len())?;
        }
        let change_before = |place: usize| {
            let count = records.partition_point(|record| record.end <= place);
            let last = count.checked_sub(1).and_then(|last| changes.get(last));
            last.copied().unwrap_or(0)
        };
        for group in std::mem::take(&mut self.groups) {
            let change = change_before(group.end).saturating_sub(change_before(group.start));
            self.set_size(group.start, group.len().saturating_add_signed(change))?;
        }
        if records.is_empty() {
            return Ok(self.out);
        }

        let mut out = Vec::with_capacity(self.out.len().saturating_add_signed(change));
        let mut start = 0;
        for (record, packed) in records.iter().zip(&packed) {
            out.extend_from_slice(self.out.get(start..record.start).unwrap_or_default());
            out.extend_from_slice(packed);
            start = record.end;
        }
        out.extend_from_slice(self.out.get(start..).unwrap_or_default());
        Ok(out)
    }

    fn flags(&self, item: &Open) -> u32 {
        let flags = self.out.get(item.start.saturating_add(8)..);
        flags
            .and_then(<[u8]>::first_chunk)
            .map_or(0, |bytes| u32::from_le_bytes(*bytes))
    }

    fn field(&mut self, attributes: &Attributes<'_>, bytes: &[u8]) -> Result<()> {
        let kind = attribute_kind(attributes, "type")?;
        let size = match u16::try_from(bytes.len()) {
            Ok(size) => size,
            Err(_) => {
                let size = u32::try_from(bytes.len()).map_err(|_| TOO_LARGE)?;
                self.out.extend_from_slice(&LARGE);
                self.out.extend_from_slice(&4u16.to_le_bytes());
                self.out.extend_from_slice(&size.to_le_bytes());
                0
            }
        };
        self.out.extend_from_slice(&kind);
        self.out.extend_from_slice(&size.to_le_bytes());
        self.out.extend_from_slice(bytes);
        Ok(())
    }
}

/// The size and the compressed bytes of each record, with all cores.
fn compress(plugin: &[u8], records: &[Range<usize>]) -> Result<Vec<Vec<u8>>> {
    let next = AtomicUsize::new(0);
    let work = || -> Result<Vec<(usize, Vec<u8>)>> {
        let mut done = Vec::new();
        loop {
            let index = next.fetch_add(1, Relaxed);
            let Some(record) = records.get(index) else {
                return Ok(done);
            };
            let fields = plugin.get(record.clone()).unwrap_or_default();
            let size = u32::try_from(fields.len()).map_err(|_| TOO_LARGE)?;
            let mut packed = size.to_le_bytes().to_vec();
            packed.extend(compress_to_vec_zlib(fields, 6));
            done.push((index, packed));
        }
    };
    // Threads are not worth it for a few records.
    let threads = match records.len() {
        0..32 => 1,
        _ => thread::available_parallelism().map_or(1, NonZero::get),
    };
    let mut all = thread::scope(|scope| -> Result<_> {
        let others: Vec<_> = (1..threads).map(|_| scope.spawn(work)).collect();
        let mut all = work()?;
        for other in others {
            match other.join() {
                Ok(done) => all.extend(done?),
                Err(panic) => resume_unwind(panic),
            }
        }
        Ok(all)
    })?;
    all.sort_unstable_by_key(|(index, _)| *index);
    Ok(all.into_iter().map(|(_, packed)| packed).collect())
}

const NO_BYTES: &str = "expected bytes such as `01ff`";
const TOO_LARGE: &str = "larger than the limit of 4 GiB";

fn attribute_kind(attributes: &Attributes<'_>, name: &str) -> Result<Kind> {
    let kind = attributes.get(name).and_then(parse_kind);
    kind.ok_or("the type must have 4 letters, such as `BOOK`")
}
