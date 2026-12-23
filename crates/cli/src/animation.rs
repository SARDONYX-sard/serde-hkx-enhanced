//! Skeletons and animations of all file formats.
use crate::{
    error::{Error, Result},
    files::{self, FileKind},
};
use hkx::{Document, schema::HK2010};
use rig::{Animation, Mesh, Skeleton, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// What to write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Kf,
    Fbx(rig_fbx::Format),
    Json,
}

/// # Errors
/// The file cannot be read, or has no skeleton.
pub fn read_skeleton(path: &Path) -> Result<Skeleton> {
    let read = |document: Document<'_>| rig_hkx::read_skeleton(&document).map_err(Error::other);
    files::with_document(path, read).map_err(|error| error.with_path(path))
}

/// Is there an animation in the file, of any kind?
#[must_use]
pub fn has_animation(document: &Document<'_>) -> bool {
    let base = document.schema.find("hkaAnimation");
    let mut classes = document.objects().map(|(_, object)| object.class);
    classes.any(|class| base.is_some_and(|base| class.is_a(base)))
}

/// Files with the skeletons of the creature that a file belongs to.
///
/// They are in `character assets*`, next to a folder that the file is in.
#[must_use]
pub fn skeletons_near(path: &Path) -> Vec<PathBuf> {
    fn files_in(folder: &Path, is_wanted: impl Fn(&str) -> bool) -> Vec<PathBuf> {
        let Ok(entries) = fs::read_dir(folder) else {
            return Vec::new();
        };
        let mut paths: Vec<_> = entries
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                is_wanted(&name.to_lowercase())
            })
            .collect();
        paths.sort_unstable();
        paths
    }

    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    for folder in path.ancestors().skip(1) {
        let mut skeletons = Vec::new();
        for assets in files_in(folder, |name| {
            name.starts_with("character assets") || name == "characterassets"
        }) {
            skeletons.extend(files_in(&assets, |name| {
                let name = name
                    .strip_suffix(".hkx")
                    .or_else(|| name.strip_suffix(".xml"));
                name.is_some_and(|name| name.starts_with("skeleton"))
            }));
        }
        let is_last = folder
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("actors"));
        if is_last || !skeletons.is_empty() {
            return skeletons;
        }
    }
    Vec::new()
}

/// Reads a KF, FBX or JSON file. The annotations of the first two are in another file.
///
/// `frame_rate`: of the result. JSON has its own.
///
/// # Errors
/// The file cannot be read, or is for another skeleton.
pub fn read(path: &Path, skeleton: &Skeleton, frame_rate: f64) -> Result<Animation> {
    let mut animation = match FileKind::of(path)? {
        FileKind::Kf => {
            rig_nif::read_kf(&fs::read(path)?, skeleton, frame_rate).map_err(Error::other)?
        }
        FileKind::Fbx => {
            rig_fbx::read_fbx(&fs::read(path)?, skeleton, frame_rate, None).map_err(Error::other)?
        }
        FileKind::Json => {
            return json::read_animation(&files::read_text(path)?).map_err(Error::other);
        }
        _ => return Err(Error::other("expected a `.kf`, `.fbx` or `.json` file")),
    };
    let annotations = annotations_path(path);
    if annotations.is_file() {
        let read =
            || json::read_annotations(&files::read_text(&annotations)?).map_err(Error::other);
        animation.annotations = read().map_err(|error| error.with_path(&annotations))?;
    }
    Ok(animation)
}

/// An animation for Skyrim.
///
/// # Errors
/// The animation does not fit to the skeleton.
pub fn to_document(animation: &Animation, skeleton: &Skeleton) -> Result<Document<'static>> {
    rig_hkx::write_animation(animation, skeleton, &HK2010).map_err(Error::other)
}

/// Writes one file, and its annotations if there are any.
///
/// # Errors
/// The file cannot be written, or would be too large.
pub fn write(
    path: &Path,
    animation: &Animation,
    skeleton: &Skeleton,
    meshes: &[Mesh],
    format: Format,
) -> Result<()> {
    match format {
        Format::Json => return files::write(path, json::write_animation(animation)),
        Format::Kf => files::write(path, rig_nif::write_kf(animation, skeleton))?,
        Format::Fbx(format) => {
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            let fbx = rig_fbx::write_fbx(animation, skeleton, meshes, &name, format);
            files::write(path, fbx.map_err(Error::other)?)?;
        }
    }
    // Annotations of an older file must not stay.
    let annotations = annotations_path(path);
    match animation.annotations.is_empty() && !annotations.exists() {
        true => Ok(()),
        false => files::write(
            &annotations,
            json::write_annotations(&animation.annotations),
        ),
    }
}

/// `idle.fbx` -> `idle.annotations.json`
fn annotations_path(path: &Path) -> PathBuf {
    path.with_extension("annotations.json")
}

/// `idle.hkx` -> `idle_2.hkx`, for the second actor of a killmove
#[must_use]
pub fn second_path(path: &Path) -> PathBuf {
    let mut name = path.file_stem().unwrap_or_default().to_os_string();
    name.push("_2");
    if let Some(extension) = path.extension() {
        name.push(".");
        name.push(extension);
    }
    path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TempDir;

    #[test]
    fn nearest_skeletons() {
        let dir = TempDir::new("skeletons");
        let path = |path: &str| dir.0.join(path);
        for file in [
            "actors/character assets/skeleton.hkx",
            "actors/cow/Character Assets/Skeleton.HKX",
            "actors/cow/character assets/skeleton.nif",
            "actors/dog/character assets dog/skeleton.xml",
            "actors/dog/character assets wolf/skeleton.hkx",
            "actors/cow/animations/sub/idle.hkx",
        ] {
            files::write(&path(file), "").unwrap();
        }
        let near = |file: &str| skeletons_near(&path(file)).len();
        assert_eq!(near("actors/cow/animations/sub/idle.hkx"), 1);
        assert_eq!(near("actors/dog/animations/idle.fbx"), 2);
        assert_eq!(second_path(Path::new("a/b.c.kf")), Path::new("a/b.c_2.kf"));
    }
}
