//! Finds the creatures of Skyrim, in the `Data` folder and its archives.
use bsa::DataDir;
use hkxc_common::error::{Error, Result};
use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

/// For the help.
pub const ACTORS_HELP: &str = "Actors are the folders of `meshes/actors`. If there is more than one skeleton, its name comes last:
  cow, bear, canine/dog, canine/wolf, character, character/female, dlc01/chaurusflyer
  `hkxc actor list` shows all of them.";

const ACTORS: &str = "meshes/actors/";

/// The game, as far as animations need it.
pub struct Game {
    pub data: DataDir,
    /// Sorted by ID.
    pub actors: Vec<Actor>,
}

/// A creature, or one of those that share a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actor {
    /// e.g. `canine/wolf`
    pub id: String,
    /// e.g. `meshes/actors/canine`
    pub folder: String,
    /// e.g. `meshes/actors/canine/character assets wolf/skeleton.hkx`
    pub skeleton: String,
    /// NIF files
    pub meshes: Vec<String>,
}

impl Game {
    /// `data`: the `Data` folder. `None`: finds the installed game.
    ///
    /// # Errors
    /// The folder is missing, or an archive cannot be read.
    pub fn open(data: Option<&Path>) -> Result<Self> {
        let path = match data {
            Some(path) => path.to_path_buf(),
            None => installed().ok_or_else(|| {
                Error::other("Skyrim is not installed. Use `--data` for its `Data` folder")
            })?,
        };
        let data = DataDir::open(path).map_err(Error::other)?;
        let actors = actors(&data.files_in(ACTORS));
        Ok(Self { data, actors })
    }

    /// `name`: an ID, or a folder with only one skeleton
    ///
    /// # Errors
    /// There is no such actor, or more than one.
    pub fn actor(&self, name: &str) -> Result<&Actor> {
        let name = bsa::normalize(name);
        let name = name.trim_end_matches('/');
        let name = name.strip_prefix(ACTORS).unwrap_or(name);
        if let Some(actor) = self.actors.iter().find(|actor| actor.id == name) {
            return Ok(actor);
        }
        let in_folder: Vec<&Actor> = self
            .actors
            .iter()
            .filter(|actor| actor.folder.strip_prefix(ACTORS) == Some(name))
            .collect();
        if let [actor] = in_folder.as_slice() {
            return Ok(actor);
        }
        let ids = |actors: &[&Actor]| {
            let ids: Vec<_> = actors.iter().map(|actor| actor.id.as_str()).collect();
            ids.join(", ")
        };
        if !in_folder.is_empty() {
            let ids = ids(&in_folder);
            return Err(Error::other(format!(
                "`{name}` has more than one skeleton. Use one of: {ids}"
            )));
        }
        let similar: Vec<&Actor> = self
            .actors
            .iter()
            .filter(|actor| {
                let last = actor.id.rsplit('/').next().unwrap_or_default();
                actor.id.contains(name) || name.contains(last)
            })
            .collect();
        Err(Error::other(match similar.is_empty() {
            true => format!("there is no actor `{name}`. `hkxc actor list` shows all of them"),
            false => format!(
                "there is no actor `{name}`. Did you mean: {}?",
                ids(&similar)
            ),
        }))
    }

    /// `id`: of the folder of the skeleton. See [`actor_of_path`].
    pub fn actor_of_skeleton(&self, skeleton: &Path, id: &str) -> Option<&Actor> {
        let path = bsa::normalize(&skeleton.to_string_lossy());
        let mut actors = self.actors.iter();
        actors
            .find(|actor| path.ends_with(&actor.skeleton))
            .or_else(|| self.actor(id).ok())
    }

    /// The file, from `folder` if it is there. It has the same sub folders as `Data`.
    ///
    /// # Errors
    /// The file is missing, or cannot be read.
    pub fn read(&self, folder: Option<&Path>, name: &str) -> Result<Vec<u8>> {
        if let Some(folder) = folder
            && let Ok(content) = fs::read(folder.join(name))
        {
            return Ok(content);
        }
        match self.data.read(name).map_err(Error::other)? {
            Some(content) => Ok(content.into_owned()),
            None => Err(Error::other(format!("the game has no file `{name}`"))),
        }
    }
}

impl Actor {
    /// Names of the animations in the game, and what follows `animations/`.
    pub fn animations(&self, data: &DataDir) -> Vec<(String, String)> {
        let folder = format!("{}/animations/", self.folder);
        let names = data.files_in(&folder).into_iter();
        names
            .filter(|name| name.ends_with(".hkx"))
            .filter_map(|name| {
                let inner = name.strip_prefix(&folder)?.to_owned();
                Some((name, inner))
            })
            .collect()
    }
}

/// `.../MyMod/meshes/actors/cow/animations/idle.hkx` -> (`.../MyMod`, `cow`)
pub fn actor_of_path(path: &Path) -> Option<(PathBuf, String)> {
    let path = std::path::absolute(path).ok()?;
    let actors = path.ancestors().find(|folder| {
        let is = |path: Option<&Path>, name: &str| {
            path.and_then(Path::file_name)
                .is_some_and(|found| found.eq_ignore_ascii_case(name))
        };
        is(Some(folder), "actors") && is(folder.parent(), "meshes")
    })?;
    let inner = path.strip_prefix(actors).ok()?;
    let is_end = |name: &str| name == "animations" || name.starts_with("character assets");
    let names: Vec<_> = inner
        .components()
        .map(|part| part.as_os_str().to_string_lossy().to_lowercase())
        .take_while(|name| !is_end(name))
        .collect();
    let has_end = names.len() < inner.components().count();
    let root = actors.parent()?.parent()?;
    (has_end && !names.is_empty()).then(|| (root.to_path_buf(), names.join("/")))
}

/// Files in `folder`, but not in the folders below.
fn directly_in<'f>(files: &'f BTreeSet<String>, folder: &str) -> impl Iterator<Item = &'f String> {
    let start = format!("{folder}/");
    let len = start.len();
    files
        .range(start.clone()..)
        .take_while(move |name| name.starts_with(&start))
        .filter(move |name| name.get(len..).is_some_and(|rest| !rest.contains('/')))
}

fn actors(files: &BTreeSet<String>) -> Vec<Actor> {
    let mut actors = Vec::new();
    for skeleton in files {
        let Some((assets, file)) = skeleton.rsplit_once('/') else {
            continue;
        };
        let Some((folder, assets_name)) = assets.rsplit_once('/') else {
            continue;
        };
        let stem = file.strip_suffix(".hkx").unwrap_or_default();
        let kind = assets_name
            .strip_prefix("character assets")
            .or_else(|| assets_name.strip_prefix("characterassets"));
        let (true, Some(kind), Some(id)) = (
            stem.starts_with("skeleton"),
            kind,
            folder.strip_prefix(ACTORS),
        ) else {
            continue;
        };
        let id = match kind.trim() {
            "" => id.to_owned(),
            kind => format!("{id}/{kind}"),
        };
        actors.push((
            stem,
            Actor {
                id,
                folder: folder.to_owned(),
                skeleton: skeleton.clone(),
                meshes: directly_in(files, folder)
                    .chain(directly_in(files, assets))
                    .filter(|name| is_mesh(files, name))
                    .cloned()
                    .collect(),
            },
        ));
    }

    // Draugr have `skeleton`, `skeletonf` and `skeletons` in one folder.
    let ids: Vec<String> = actors.iter().map(|(_, actor)| actor.id.clone()).collect();
    let mut actors: Vec<Actor> = actors
        .into_iter()
        .map(|(stem, mut actor)| {
            let is_unique = ids.iter().filter(|id| **id == actor.id).count() == 1;
            if stem != "skeleton" && !is_unique {
                actor.id = format!("{}/{stem}", actor.id);
            }
            if let Some((_, body)) = BODIES.iter().find(|(id, _)| *id == actor.id) {
                let start = format!("{}/character assets", actor.folder);
                actor.meshes = files
                    .range(start.clone()..)
                    .take_while(|name| name.starts_with(&start))
                    .filter(|name| {
                        let file = name.rsplit('/').next().unwrap_or_default();
                        body.contains(&file)
                    })
                    .cloned()
                    .collect();
            }
            actor
        })
        .collect();
    actors.sort_by(|a, b| a.id.cmp(&b.id));
    actors
}

/// People have the meshes of all races in one folder.
const BODIES: &[(&str, &[&str])] = &[
    (
        "character",
        &[
            "malebody_0.nif",
            "malehands_0.nif",
            "malefeet_0.nif",
            "malehead.nif",
        ],
    ),
    (
        "character/female",
        &[
            "femalebody_0.nif",
            "femalehands_0.nif",
            "femalefeet_0.nif",
            "femalehead.nif",
        ],
    ),
];

/// Is this a mesh of the living creature?
fn is_mesh(files: &BTreeSet<String>, name: &str) -> bool {
    let file = name.rsplit('/').next().unwrap_or_default();
    let is_other = ["skeleton", "1stperson", "decapitated"]
        .iter()
        .any(|start| file.starts_with(start));
    // `_1` is the same mesh with the highest weight.
    let is_heavy = name
        .strip_suffix("_1.nif")
        .is_some_and(|stem| files.contains(&format!("{stem}_0.nif")));
    file.ends_with(".nif") && !is_other && !is_heavy
}

/// The `Data` folder of Skyrim SE, or of LE.
fn installed() -> Option<PathBuf> {
    const GAMES: [&str; 2] = ["Skyrim Special Edition", "Skyrim"];
    let mut folders = Vec::new();
    for game in GAMES {
        let key = format!(r"HKLM\SOFTWARE\WOW6432Node\Bethesda Softworks\{game}");
        folders.extend(registry(&key, "installed path").map(PathBuf::from));
    }

    let steam = match registry(r"HKCU\Software\Valve\Steam", "SteamPath") {
        Some(steam) => PathBuf::from(steam),
        None => env::home_dir()?.join(".steam/steam"),
    };
    let list = fs::read_to_string(steam.join("steamapps/libraryfolders.vdf"));
    let libraries = list.unwrap_or_default();
    // e.g. `"path"		"D:\\STEAM"`
    let libraries = libraries.lines().filter_map(|line| {
        let path = line
            .trim()
            .strip_prefix("\"path\"")?
            .trim()
            .trim_matches('"');
        Some(PathBuf::from(path.replace(r"\\", r"\")))
    });
    for library in std::iter::once(steam).chain(libraries) {
        folders.extend(GAMES.map(|game| library.join("steamapps/common").join(game)));
    }
    let mut data = folders.into_iter().map(|folder| folder.join("Data"));
    data.find(|folder| folder.is_dir())
}

/// A text in the registry of Windows.
fn registry(key: &str, name: &str) -> Option<String> {
    if !cfg!(windows) {
        return None;
    }
    let output = Command::new("reg")
        .args(["query", key, "/v", name])
        .output();
    let text = String::from_utf8_lossy(&output.ok()?.stdout).into_owned();
    let (_, value) = text.split_once("REG_SZ")?;
    Some(value.lines().next()?.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actors_of_files() {
        let files = [
            "meshes/actors/canine/character assets dog/skeleton.hkx",
            "meshes/actors/canine/character assets dog/dog.nif",
            "meshes/actors/canine/character assets wolf/skeleton.hkx",
            "meshes/actors/character/character assets/hands_0.nif",
            "meshes/actors/character/character assets/malebody_0.nif",
            "meshes/actors/character/character assets/skeleton.hkx",
            "meshes/actors/cow/body_0.nif",
            "meshes/actors/cow/body_1.nif",
            "meshes/actors/cow/animations/idle.nif",
            "meshes/actors/cow/characterassets/skeleton.hkx",
            "meshes/actors/cow/characterassets/skeleton.nif",
            "meshes/actors/draugr/character assets/skeleton.hkx",
            "meshes/actors/draugr/character assets/skeletonf.hkx",
        ];
        let files: BTreeSet<_> = files.into_iter().map(ToOwned::to_owned).collect();
        let actors = actors(&files);
        let ids: Vec<_> = actors.iter().map(|actor| actor.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "canine/dog",
                "canine/wolf",
                "character",
                "cow",
                "draugr",
                "draugr/skeletonf"
            ]
        );
        let meshes: Vec<_> = actors.iter().map(|actor| actor.meshes.len()).collect();
        assert_eq!(meshes, [1, 0, 1, 1, 0, 0]);

        let data = DataDir::open(env::temp_dir()).unwrap();
        let game = Game { data, actors };
        assert_eq!(game.actor("Cow").unwrap().id, "cow");
        assert_eq!(game.actor(r"meshes\actors\draugr\").unwrap().id, "draugr");
        let error = |name| game.actor(name).unwrap_err().to_string();
        assert!(error("canine").ends_with("canine/dog, canine/wolf"));
        assert!(error("wolf").ends_with("Did you mean: canine/wolf?"));
        assert!(error("x").contains("actor list"));
    }

    #[test]
    fn actors_of_paths() {
        let actor = |path| Some(actor_of_path(Path::new(path))?.1);
        assert_eq!(
            actor("mod/Meshes/Actors/DLC01/Bat/Animations/a/b.hkx").as_deref(),
            Some("dlc01/bat")
        );
        for path in ["mod/meshes/actors/cow/b.hkx", "cow/animations/b.hkx"] {
            assert_eq!(actor(path), None);
        }
    }
}
