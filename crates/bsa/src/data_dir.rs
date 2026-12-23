use crate::{
    archive::Archive,
    error::{Error, ErrorKind},
    normalize,
};
use std::{
    borrow::Cow,
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
};

/// The `Data` folder of a game.
///
/// Files in folders are used before those in archives, as in the game.
#[derive(Debug)]
pub struct DataDir {
    /// The first one is used before the others.
    folders: Vec<PathBuf>,
    /// The last one is used before the others.
    archives: Vec<Archive>,
}

/// Starts of the names of the archives of the games, in the order in which they are loaded.
const LOAD_ORDER: &[&str] = &[
    "skyrim - ",
    "update",
    "dawnguard",
    "hearthfires",
    "dragonborn",
    "fallout4 - ",
    "dlcrobot",
    "dlcworkshop01",
    "dlccoast",
    "dlcworkshop02",
    "dlcworkshop03",
    "dlcnukaworld",
];

impl DataDir {
    /// Opens all archives in the folder. Archives of mods come last, in the order of their names.
    ///
    /// # Errors
    /// The folder or an archive cannot be read.
    pub fn open(folder: impl Into<PathBuf>) -> Result<Self, Error> {
        let folder = folder.into();
        let mut paths = Vec::new();
        for entry in fs::read_dir(&folder).map_err(Error::io(&folder))? {
            let path = entry.map_err(Error::io(&folder))?.path();
            let is_archive = path.extension().is_some_and(|extension| {
                extension.eq_ignore_ascii_case("bsa") || extension.eq_ignore_ascii_case("ba2")
            });
            if is_archive {
                let name = path.file_name().unwrap_or_default();
                let name = name.to_string_lossy().to_lowercase();
                let order = LOAD_ORDER.iter().position(|start| name.starts_with(start));
                paths.push((order.unwrap_or(LOAD_ORDER.len()), name, path));
            }
        }
        paths.sort_unstable();

        let mut archives = Vec::with_capacity(paths.len());
        for (_, _, path) in paths {
            match Archive::open(path) {
                Ok(archive) => archives.push(archive),
                Err(error) if matches!(error.kind, ErrorKind::TextureArchive) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(Self {
            folders: vec![folder],
            archives,
        })
    }

    /// Adds a folder with files that are used before all others.
    #[must_use]
    pub fn with_folder(mut self, folder: impl Into<PathBuf>) -> Self {
        self.folders.insert(0, folder.into());
        self
    }

    /// It is borrowed if it is in an archive and not compressed.
    ///
    /// e.g. `meshes/actors/cow/character assets/skeleton.hkx`. `None` if there is no such file.
    ///
    /// # Errors
    /// The file cannot be read or decompressed.
    pub fn read(&self, name: &str) -> Result<Option<Cow<'_, [u8]>>, Error> {
        for folder in &self.folders {
            let path = folder.join(name);
            match fs::read(&path) {
                Ok(content) => return Ok(Some(Cow::Owned(content))),
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                    ) => {}
                Err(error) => return Err(Error::io(&path)(error)),
            }
        }
        for archive in self.archives.iter().rev() {
            if let Some(content) = archive.read(name)? {
                return Ok(Some(content));
            }
        }
        Ok(None)
    }

    /// Names of all files that start with `start`, e.g. `meshes/actors/`.
    #[must_use]
    pub fn files_in(&self, start: &str) -> BTreeSet<String> {
        let start = normalize(start);
        let mut names = BTreeSet::new();
        for archive in &self.archives {
            let in_folder = archive.files().filter(|(name, _)| name.starts_with(&start));
            names.extend(in_folder.map(|(name, _)| name.to_owned()));
        }
        for root in &self.folders {
            add_files(root, &root.join(&start), &mut names);
        }
        names
    }
}

fn add_files(root: &Path, folder: &Path, names: &mut BTreeSet<String>) {
    // Most mods do not have all folders.
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            add_files(root, &path, names);
        } else if let Ok(name) = path.strip_prefix(root) {
            names.insert(normalize(&name.to_string_lossy()));
        }
    }
}
