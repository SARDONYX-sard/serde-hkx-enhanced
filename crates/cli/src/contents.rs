//! Contents of the output files.
use crate::error::{Error, Result};
use hkx::{Document, Header, IdMaps, schema::PointerSize};

/// What to write.
#[derive(Debug, Clone, Copy)]
pub enum Target {
    /// With the header of the game that has the classes of the document
    Hkx(PointerSize),
    Xml {
        /// With the values of `SERIALIZE_IGNORED` fields
        with_ignored: bool,
    },
    /// Bytes of a tag file (hkt)
    TagFile { with_ignored: bool },
    /// XML of a tag file
    TagXml { with_ignored: bool },
}

/// Writes a document. Objects that the root does not reach are left out.
///
/// Objects have the IDs of hkxcmd in XML, because patches use them.
///
/// # Errors
/// A pointer to a missing object, a value of the wrong type, or 32bit for a game that has no such files.
pub fn write(mut document: Document<'_>, target: Target) -> Result<Vec<u8>> {
    let xml = match target {
        Target::Hkx(pointer_size) => {
            document.sort_for_bytes();
            let header = Header::for_document(&document, pointer_size);
            return hkx::to_bytes(&document, &header, &IdMaps::of(&document))
                .map_err(Error::WriteHkx);
        }
        // They have their own order.
        Target::TagFile { with_ignored } => {
            return hkt::to_bytes(&document, &IdMaps::of(&document), with_ignored)
                .map_err(Error::WriteTagFile);
        }
        Target::TagXml { with_ignored } => {
            return match hkt::to_xml(&document, &IdMaps::of(&document), with_ignored) {
                Ok(xml) => Ok(xml.into_bytes()),
                Err(error) => Err(Error::WriteTagFile(error)),
            };
        }
        Target::Xml { with_ignored } => {
            document.sort_for_xml();
            if let Err(error) = hkxcmd_ids::assign_ids(&mut document) {
                // A broken file is easier to repair as XML, so this is not an error.
                anstream::eprintln!("warning: the objects do not have the IDs of hkxcmd: {error}");
            }
            match with_ignored {
                true => hkx::to_xml_with_ignored(&document),
                false => hkx::to_xml(&document),
            }
        }
    };
    match xml {
        Ok(xml) => Ok(xml.into_bytes()),
        Err(error) => Err(Error::WriteXml(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn xml(objects: &str) -> String {
        let document = hkx::from_xml(objects).unwrap();
        let xml = write(
            document,
            Target::Xml {
                with_ignored: false,
            },
        )
        .unwrap();
        String::from_utf8(xml).unwrap()
    }

    #[test]
    fn xml_has_the_ids_of_hkxcmd() {
        let root = r##"<hkobject name="#r" class="hkRootLevelContainer"></hkobject>"##;
        let unused = r##"<hkobject name="#u" class="hkbClipGenerator"></hkobject>"##;
        let xml = xml(&format!("{root}{unused}"));
        assert!(xml.contains(r##"toplevelobject="#0005""##), "{xml}");
        assert!(!xml.contains("hkbClipGenerator"), "{xml}");
    }

    #[test]
    fn a_file_without_a_root_keeps_its_ids() {
        assert!(
            xml(r##"<hkobject name="#a" class="hkbClipGenerator"></hkobject>"##).contains("\"#a\"")
        );
    }
}
