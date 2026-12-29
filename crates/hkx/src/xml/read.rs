//! XML -> [`Document`]
use super::values::{Dialect, ValueReader};
use havok_document::{Document, Name, ObjId, Object, Value, XmlError};
use hkx_schema::{HK2010, Schema};
use std::{borrow::Cow, collections::HashMap};
use stdx::{
    failure::{Result, error_at},
    xml::scan::Scanner,
};

/// Reads XML. The document borrows strings from `text`.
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
/// use hkx::Value;
///
/// let xml = std::fs::read_to_string("0_master.xml")?;
/// let mut document = hkx::from_xml(&xml)?;
/// let ids = document.ids_by_name();
/// let clip = ids.get("#0106").and_then(|id| document.get_mut(*id));
/// if let Some(speed) = clip.and_then(|clip| clip.get_mut("playbackSpeed")) {
///     *speed = Value::F32(1.5);
/// }
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn from_xml(text: &str) -> std::result::Result<Document<'_>, XmlError> {
    let mut reader = ValueReader {
        scanner: Scanner::new(text),
        dialect: Objects {
            document: Document::new(&HK2010),
            ids: HashMap::new(),
        },
    };
    match file(&mut reader) {
        Ok(()) => Ok(reader.dialect.document),
        Err(failure) => Err(XmlError::new(failure, text)),
    }
}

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
