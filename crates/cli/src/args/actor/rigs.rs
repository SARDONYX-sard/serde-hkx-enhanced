//! The skeletons and meshes for the animations of a command.
use super::game::{self, Game};
use crate::{
    animation,
    error::{Error, Result},
    files,
};
use rig::{Mesh, Skeleton, TextureSlot};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, PoisonError},
};

#[derive(Debug, Clone, Default, clap::Args)]
pub(crate) struct MeshArgs {
    /// The meshes of FBX files: a NIF file, or a part of the names of the meshes of the actor. Can be repeated
    #[clap(long, value_name = "FILE|TEXT", help_heading = "FBX")]
    pub mesh: Vec<String>,

    /// No meshes, only bones
    #[clap(long, conflicts_with = "mesh", help_heading = "FBX")]
    pub no_mesh: bool,

    /// Where the images of the meshes are
    #[clap(long, value_enum, help_heading = "FBX")]
    pub textures: Option<Textures>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Textures {
    /// In each FBX file
    Embed,
    /// In the folder `textures` of the output
    External,
    /// Nowhere
    None,
}

/// A skeleton, with what an FBX file shows of the creature.
pub(crate) struct Rig {
    pub skeleton: Skeleton,
    pub meshes: Vec<Mesh>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Source {
    File(PathBuf),
    Actor(String),
}

/// Errors are texts, because more than one file can have the same.
type Shared<T> = std::result::Result<T, String>;

pub(crate) struct Rigs<'a> {
    /// A file or an actor. `None`: depends on the path of the animation.
    pub skeleton: Option<&'a str>,
    /// The `Data` folder. `None`: the one of the installed game
    pub data: Option<&'a Path>,
    /// `None`: they are not needed
    pub meshes: Option<&'a MeshArgs>,
    pub textures: Textures,
    game: OnceLock<Shared<Game>>,
    rigs: Mutex<HashMap<Source, Arc<OnceLock<Shared<Rig>>>>>,
    /// Two threads must not write one image.
    images: Mutex<()>,
}

/// A rig, as long as `Rigs` or one of them is used.
pub(crate) struct RigRef(Arc<OnceLock<Shared<Rig>>>);

impl RigRef {
    pub fn get(&self) -> Result<&Rig> {
        match self.0.get() {
            Some(Ok(rig)) => Ok(rig),
            Some(Err(error)) => Err(Error::other(error.clone())),
            None => Err(Error::other("the skeleton is not loaded")),
        }
    }
}

impl<'a> Rigs<'a> {
    pub fn new(
        skeleton: Option<&'a str>,
        data: Option<&'a Path>,
        meshes: Option<&'a MeshArgs>,
        textures: Textures,
    ) -> Self {
        Self {
            skeleton,
            data,
            meshes: meshes.filter(|args| !args.no_mesh),
            textures: meshes.and_then(|args| args.textures).unwrap_or(textures),
            game: OnceLock::new(),
            rigs: Mutex::default(),
            images: Mutex::default(),
        }
    }

    pub fn game(&self) -> Result<&Game> {
        let open = || Game::open(self.data).map_err(|error| error.to_string());
        match self.game.get_or_init(open) {
            Ok(game) => Ok(game),
            Err(error) => Err(Error::other(error.clone())),
        }
    }

    /// The rig for an animation file.
    pub fn of_file(&self, path: &Path) -> Result<RigRef> {
        let source = match self.skeleton {
            Some(skeleton) if is_file(skeleton) => Source::File(skeleton.into()),
            Some(actor) => Source::Actor(actor.to_owned()),
            None => Self::guess(path)?,
        };
        self.load(source)
    }

    pub fn of_actor(&self, id: &str) -> Result<RigRef> {
        self.load(Source::Actor(id.to_owned()))
    }

    /// The rig of a file with a skeleton.
    pub fn of_skeleton(&self, path: &Path) -> Result<RigRef> {
        self.load(Source::File(path.to_path_buf()))
    }

    fn guess(path: &Path) -> Result<Source> {
        let near = animation::skeletons_near(path);
        if let [skeleton] = near.as_slice() {
            return Ok(Source::File(skeleton.clone()));
        }
        match game::actor_of_path(path) {
            Some((_, actor)) if near.is_empty() => Ok(Source::Actor(actor)),
            _ if !near.is_empty() => {
                let list: Vec<_> = near.iter().map(|path| path.display().to_string()).collect();
                Err(Error::other(format!(
                    "there is more than one skeleton. Use `-s` with one of:\n  {}",
                    list.join("\n  ")
                )))
            }
            _ => Err(Error::other(
                "the skeleton is unknown, because the file is not in `meshes/actors/<actor>/animations`.\n\
                 Use `-s`, e.g. `-s cow` or `-s skeleton.hkx`. `hkxc actor list` shows all actors",
            )),
        }
    }

    fn load(&self, source: Source) -> Result<RigRef> {
        let cell = {
            let mut rigs = self.rigs.lock().unwrap_or_else(PoisonError::into_inner);
            Arc::clone(rigs.entry(source.clone()).or_default())
        };
        // Files with the same skeleton wait here, and all others go on.
        cell.get_or_init(|| self.read(&source).map_err(|error| error.to_string()));
        let rig = RigRef(cell);
        rig.get()?;
        Ok(rig)
    }

    fn read(&self, source: &Source) -> Result<Rig> {
        let (skeleton, folder, actor) = match source {
            Source::Actor(name) => {
                let game = self.game()?;
                let actor = game.actor(name)?;
                let bytes = game.read(None, &actor.skeleton)?;
                let skeleton = files::with_document_of(files::FileKind::Hkx, &bytes, |document| {
                    rig_hkx::read_skeleton(&document).map_err(Error::other)
                });
                let skeleton =
                    skeleton.map_err(|error| error.with_path(actor.skeleton.as_ref()))?;
                (skeleton, None, Some(actor))
            }
            Source::File(path) => {
                let place = game::actor_of_path(path);
                // The meshes are only a help, so this works without the game.
                let actor = match (&place, self.meshes) {
                    (Some((_, id)), Some(_)) => {
                        let game = self.game().ok();
                        game.and_then(|game| game.actor_of_skeleton(path, id))
                    }
                    _ => None,
                };
                (
                    animation::read_skeleton(path)?,
                    place.map(|(root, _)| root),
                    actor,
                )
            }
        };

        let mut meshes = Vec::new();
        if let Some(args) = self.meshes {
            let (paths, names): (Vec<_>, Vec<_>) = args.mesh.iter().partition(|mesh| is_file(mesh));
            for path in paths {
                let path = Path::new(path);
                let bytes = fs::read(path).map_err(|error| Error::from(error).with_path(path))?;
                let root = path.ancestors().find(|folder| {
                    folder
                        .file_name()
                        .is_some_and(|name| name.eq_ignore_ascii_case("meshes"))
                });
                self.add_meshes(&mut meshes, root.and_then(Path::parent), &bytes)
                    .map_err(|error| error.with_path(path))?;
            }
            let all = args.mesh.is_empty();
            for name in actor.into_iter().flat_map(|actor| &actor.meshes) {
                let file = name.rsplit('/').next().unwrap_or_default();
                if !all && !names.iter().any(|part| file.contains(&part.to_lowercase())) {
                    continue;
                }
                let folder = folder.as_deref();
                let bytes = self.game()?.read(folder, name)?;
                if let Err(error) = self.add_meshes(&mut meshes, folder, &bytes) {
                    anstream::eprintln!("warning: {name} is left out: {error}");
                }
            }
        }
        Ok(Rig { skeleton, meshes })
    }

    /// `folder`: has the same sub folders as `Data`
    fn add_meshes(&self, meshes: &mut Vec<Mesh>, folder: Option<&Path>, nif: &[u8]) -> Result<()> {
        let mut new = rig_nif::read_meshes(nif).map_err(Error::other)?;
        for mesh in &mut new {
            if self.textures == Textures::None {
                mesh.textures.clear();
            }
            // Only the first one is needed to see the creature.
            for texture in &mut mesh.textures {
                let loose = folder.and_then(|folder| fs::read(folder.join(&texture.path)).ok());
                let content = match loose {
                    Some(content) => Ok(content),
                    None => self.game().and_then(|game| game.read(None, &texture.path)),
                };
                match content {
                    Ok(content) => texture.content = Some(content.into()),
                    Err(error) if texture.slot == TextureSlot::Diffuse => {
                        anstream::eprintln!("warning: {} is missing: {error}", texture.path);
                    }
                    Err(_) => {}
                }
            }
        }
        meshes.append(&mut new);
        Ok(())
    }

    /// Writes the images to `root`, and returns the meshes that refer to them from `output`.
    pub fn with_external_images(
        &self,
        meshes: &[Mesh],
        root: &Path,
        output: &Path,
    ) -> Result<Vec<Mesh>> {
        let back = path_back(output, root);
        let mut meshes = meshes.to_vec();
        for texture in meshes.iter_mut().flat_map(|mesh| &mut mesh.textures) {
            if let Some(content) = texture.content.take() {
                let path = root.join(&texture.path);
                let _guard = self.images.lock();
                if !path.exists() {
                    files::write(&path, content)?;
                }
            }
            texture.path.insert_str(0, &back);
        }
        Ok(meshes)
    }
}

/// Not an actor.
fn is_file(text: &str) -> bool {
    let path = Path::new(text);
    let has_extension = path.extension().is_some_and(|extension| {
        ["hkx", "xml", "nif"]
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    });
    has_extension || path.is_file()
}

/// From the folder of a file to one above it. e.g. (`out/cow/a/b.fbx`, `out`) -> `../../`
fn path_back(file: &Path, folder: &Path) -> String {
    let inner = file.strip_prefix(folder).unwrap_or(file);
    let depth = inner.components().count().saturating_sub(1);
    "../".repeat(depth)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_way_back() {
        let back = |file: &str| path_back(Path::new(file), Path::new("out"));
        assert_eq!(back("out/cow/a/b.fbx"), "../../");
        assert_eq!(back("out/b.fbx"), "");
        assert_eq!(path_back(Path::new("b.fbx"), Path::new("")), "");
    }

    #[test]
    fn files_and_actors() {
        assert!(is_file("missing/skeleton.HKX"));
        assert!(!is_file("canine/wolf"));
    }
}
