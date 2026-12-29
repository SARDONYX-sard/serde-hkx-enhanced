//! Reads and writes files.
use crate::error::{Error, Result};
use hkx::Document;
use std::{
    fs,
    io::{self, Read as _},
    path::{Path, PathBuf},
};

/// What a file has, by its extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum FileKind {
    Hkx,
    /// Tag file of Havok
    Hkt,
    /// Havok (hkx or tag file), or a plugin
    Xml,
    Kf,
    Fbx,
    Json,
    /// `.esp`, `.esm` and `.esl`
    #[value(name = "esp")]
    Plugin,
    /// Source of a script
    Psc,
    /// Compiled script
    Pex,
    /// `.bsa` and `.ba2`
    #[value(skip)]
    Archive,
}

impl FileKind {
    /// # Errors
    /// The extension is unknown.
    pub fn of(path: &Path) -> Result<Self> {
        let extension = path
            .extension()
            .map(|extension| extension.to_string_lossy().to_ascii_lowercase());
        Ok(match extension.as_deref() {
            Some("hkx") => Self::Hkx,
            Some("hkt") => Self::Hkt,
            Some("xml") => Self::Xml,
            Some("kf") => Self::Kf,
            Some("fbx") => Self::Fbx,
            Some("json") => Self::Json,
            Some("esp" | "esm" | "esl") => Self::Plugin,
            Some("psc") => Self::Psc,
            Some("pex") => Self::Pex,
            Some("bsa" | "ba2") => Self::Archive,
            _ => return Err(Error::UnsupportedExtension(extension)),
        })
    }

    /// Of a new file.
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Hkx => "hkx",
            Self::Hkt => "hkt",
            Self::Xml => "xml",
            Self::Kf => "kf",
            Self::Fbx => "fbx",
            Self::Json => "json",
            Self::Plugin => "esp",
            Self::Psc => "psc",
            Self::Pex => "pex",
            Self::Archive => "bsa",
        }
    }

    /// Can it be a [`Document`]?
    pub const fn is_havok(self) -> bool {
        matches!(self, Self::Hkx | Self::Hkt | Self::Xml)
    }
}

/// Reads a file, and calls `use_document` with it.
///
/// # Errors
/// The file cannot be read, or `use_document` failed.
pub fn with_document<T>(
    path: &Path,
    use_document: impl FnOnce(Document<'_>) -> Result<T>,
) -> Result<T> {
    let kind = FileKind::of(path)?;
    if !kind.is_havok() {
        return Err(Error::NoHavokFile(kind));
    }
    with_document_of(kind, &fs::read(path)?, use_document)
}

/// # Errors
/// `kind` is not a Havok file, `bytes` is broken, or `use_document` failed.
pub fn with_document_of<T>(
    kind: FileKind,
    bytes: &[u8],
    use_document: impl FnOnce(Document<'_>) -> Result<T>,
) -> Result<T> {
    match kind {
        FileKind::Hkx => match hkx::from_bytes(bytes) {
            Ok(document) => use_document(document),
            Err(error) => Err(Error::ReadHkx(error)),
        },
        FileKind::Hkt => match hkt::from_bytes(bytes) {
            Ok(document) => use_document(document),
            Err(error) => Err(Error::ReadHkt(Box::new(error))),
        },
        FileKind::Xml => {
            let text = auto_charset::decode_str_to_utf8(bytes)?;
            let document = match hkt::is_tag_xml(&text) {
                true => hkt::from_xml(&text),
                false => hkx::from_xml(&text),
            };
            match document {
                Ok(document) => use_document(document),
                Err(error) => Err(Error::ReadXml(error)),
            }
        }
        _ => Err(Error::NoHavokFile(kind)),
    }
}

/// Is this XML a plugin, and not a Havok file?
///
/// # Errors
/// The file cannot be read.
pub fn is_plugin_xml(path: &Path) -> io::Result<bool> {
    const START: &[u8] = b"<plugin";
    let mut start = Vec::new();
    fs::File::open(path)?.take(1024).read_to_end(&mut start)?;
    Ok(start.windows(START.len()).any(|part| part == START))
}

/// Text in any encoding.
///
/// # Errors
/// The file cannot be read or decoded.
pub fn read_text(path: &Path) -> Result<String> {
    Ok(auto_charset::decode_to_utf8(fs::read(path)?)?)
}

/// Writes a file, and the directories above it.
///
/// # Errors
/// There is no permission.
pub fn write(path: &Path, contents: impl AsRef<[u8]>) -> Result<()> {
    let contents = contents.as_ref();
    Ok(with_directory(path, || fs::write(path, contents))?)
}

/// Creates the directories above `path`, only if `write` needs them. Most files of an archive do not.
///
/// # Errors
/// There is no permission.
pub fn with_directory<T>(path: &Path, write: impl Fn() -> io::Result<T>) -> io::Result<T> {
    match (write(), path.parent()) {
        (Err(error), Some(parent)) if error.kind() == io::ErrorKind::NotFound => {
            fs::create_dir_all(parent)?;
            write()
        }
        (result, _) => result,
    }
}

/// Writes to a file or stdout.
///
/// # Errors
/// There is no permission.
pub fn write_text(output: Option<&Path>, text: &str) -> Result<()> {
    match output {
        Some(output) => write(output, text),
        None => {
            anstream::print!("{text}");
            Ok(())
        }
    }
}

/// The file itself, or all files of a directory that `is_wanted`, sorted by path.
///
/// # Errors
/// A directory cannot be read.
pub fn find(path: &Path, is_wanted: impl Fn(FileKind) -> bool) -> io::Result<Vec<PathBuf>> {
    if !path.is_dir() {
        fs::metadata(path)?; // Otherwise a missing path would be a directory without files.
        return Ok(vec![path.to_path_buf()]);
    }
    let mut files = Vec::new();
    let mut dirs = vec![path.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            if path.is_dir() {
                dirs.push(path);
            } else if FileKind::of(&path).is_ok_and(&is_wanted) {
                files.push(path);
            }
        }
    }
    files.sort_unstable();
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TempDir;

    #[test]
    fn files_of_a_directory() {
        let dir = TempDir::new("find");
        for file in ["b.HKX", "inner/a.xml", "inner/c.txt"] {
            write(&dir.0.join(file), "").unwrap();
        }
        let all = find(&dir.0, FileKind::is_havok).unwrap();
        assert_eq!(all, [dir.0.join("b.HKX"), dir.0.join("inner/a.xml")]);
        assert!(!is_plugin_xml(&dir.0.join("inner/a.xml")).unwrap());
        write(&dir.0.join("inner/a.xml"), "<?xml?>\n<plugin>").unwrap();
        assert!(is_plugin_xml(&dir.0.join("inner/a.xml")).unwrap());
        let hkx = find(&dir.0, |kind| kind == FileKind::Hkx).unwrap();
        assert_eq!(hkx, [dir.0.join("b.HKX")]);
        assert!(find(&dir.0.join("missing"), |_| true).is_err());
    }

    #[test]
    fn unknown_extensions() {
        let error = |path| FileKind::of(Path::new(path)).unwrap_err().to_string();
        assert!(error("a.TXT").ends_with("the extension `txt`"));
        assert!(error("a").ends_with("no extension"));
    }
}
