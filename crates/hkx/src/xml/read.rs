//! XML -> [`Document`]
use super::{
    scan::{Failure, Result, Scanner, error_at},
    values::{Dialect, ValueReader},
};
use crate::{
    bytes::header::Header,
    document::{Document, Name, ObjId, Object},
    place::Place,
    value::Value,
};
use core::fmt;
use hkx_schema::{HK2010, PointerSize, Schema};
use std::{borrow::Cow, collections::HashMap};
use winnow_ext::ReadableError;

/// Reads XML. The document borrows strings from `text`, and has the header of a 64bit file.
///
/// `classversion` tells the Havok version. Without it, it is the one of Skyrim.
///
/// - Unknown and ignored fields are skipped.
/// - Missing fields have their default. See [`Value::default_of`].
/// - If a name comes twice, the last object is used.
///
/// # Errors
/// The XML is broken, or has an unknown class. The error shows the field and the line.
///
/// # Example
/// ```no_run
/// use hkx::{Value, read_xml};
///
/// let xml = std::fs::read_to_string("0_master.xml")?;
/// let mut document = read_xml(&xml)?;
/// let ids = document.ids_by_name();
/// let clip = ids.get("#0106").and_then(|id| document.get_mut(*id));
/// if let Some(speed) = clip.and_then(|clip| clip.get_mut("playbackSpeed")) {
///     *speed = Value::F32(1.5);
/// }
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn read_xml(text: &str) -> std::result::Result<Document<'_>, ReadError> {
    let mut reader = ValueReader {
        scanner: Scanner::new(text),
        dialect: Objects {
            document: Document::new(&HK2010, Header::skyrim_se()),
            ids: HashMap::new(),
        },
    };
    match file(&mut reader) {
        Ok(()) => {
            let mut document = reader.dialect.document;
            document.header = document.header_for(PointerSize::Eight);
            Ok(document)
        }
        Err(failure) => Err(failure.show(text)),
    }
}

/// Why XML could not be read, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadError {
    /// `None`: not in an object.
    pub place: Option<Place>,
    /// Message, line and column.
    pub source: Box<ReadableError>,
}

impl Failure {
    /// Adds the line of `text` where this is.
    #[cold]
    #[must_use]
    pub fn show(self, text: &str) -> ReadError {
        ReadError {
            place: self.place,
            source: Box::new(ReadableError::from_display(
                self.message,
                text,
                self.position,
            )),
        }
    }
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.source)?;
        match &self.place {
            Some(place) => write!(f, "\n  in {place}"),
            None => Ok(()),
        }
    }
}

impl std::error::Error for ReadError {}

/// The objects read so far, by name.
struct Objects<'a> {
    document: Document<'a>,
    ids: HashMap<Cow<'a, str>, ObjId>,
}

impl<'a> Objects<'a> {
    fn id(&mut self, name: Cow<'a, str>) -> ObjId {
        match self.ids.get(&name) {
            Some(id) => *id,
            None => {
                let id = self.document.reserve(Name::Text(name.clone()));
                self.ids.insert(name, id);
                id
            }
        }
    }
}

impl<'a> Dialect<'a> for Objects<'a> {
    fn pointer(&mut self, name: &'a str) -> Value<'a> {
        Value::Pointer(Some(self.id(Cow::Borrowed(name))))
    }
}

fn file<'a>(reader: &mut ValueReader<'a, Objects<'a>>) -> Result<()> {
    if reader.scanner.seek("<hkpackfile") {
        let tag = reader.scanner.start("hkpackfile")?;
        if let Some((version, position)) = tag.attribute("classversion") {
            let schema = match version.parse() {
                Ok(version) => Schema::of_file_version(version),
                Err(_) => None,
            };
            let Some(schema) = schema else {
                let supported = crate::SupportedVersions;
                let message = format!("class version {version} is not supported, {supported}");
                return error_at(position, message);
            };
            reader.dialect.document.schema = schema;
        }
    }
    reader.scanner.seek("<hksection name=\"__data__\">");
    if !reader.scanner.seek("<hkobject") {
        return reader.scanner.error("there is no `<hkobject>`");
    }
    while reader.scanner.is_start("hkobject") {
        object(reader)?;
        reader.scanner.skip_space()?;
    }
    for name in ["hksection", "hkpackfile"] {
        if reader.scanner.is_end(name) {
            reader.scanner.end(name)?;
            reader.scanner.skip_space()?;
        }
    }
    match reader.scanner.rest().is_empty() {
        true => Ok(()),
        false => reader
            .scanner
            .error("expected `<hkobject>` or the end of the file"),
    }
}

fn object<'a>(reader: &mut ValueReader<'a, Objects<'a>>) -> Result<()> {
    let tag = reader.scanner.start("hkobject")?;
    let (name, _) = tag.required("name")?;
    let (class_name, position) = tag.required("class")?;
    let Some(class) = reader.dialect.document.schema.find(&class_name) else {
        let message = format!("unknown class `{class_name}`");
        return error_at(position, message);
    };
    let result = match tag.is_empty {
        true => Ok(Object::new(class).fields),
        false => reader.fields(class),
    };
    match result {
        Ok(fields) => {
            let id = reader.dialect.id(name);
            reader.dialect.document.define(id, Object { class, fields });
            Ok(())
        }
        Err(mut failure) => {
            let place = failure.place.get_or_insert_default();
            place.object = name.into_owned();
            place.class = class.name;
            Err(failure)
        }
    }
}
