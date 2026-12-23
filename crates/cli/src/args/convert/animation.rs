//! hkx <-> FBX, KF and JSON
use super::{Converter, Format, Job, Skipped};
use crate::{
    animation,
    args::actor::rigs::{MeshArgs, Rig, Rigs, Textures},
    error::{Error, Result},
    files::{self, FileKind},
};
use hkx::Document;
use rig::{Animation, json};
use std::path::{Path, PathBuf};

#[derive(Debug, clap::Args)]
pub(crate) struct AnimationArgs {
    /// The skeleton: a file, or an actor of the game (e.g. `cow`, see `hkxc actor list`).
    /// Without it, the path of the animation tells which one
    #[clap(short, long, value_name = "FILE|ACTOR", help_heading = "Animations")]
    pub skeleton: Option<String>,

    /// Frames for each second, for FBX and KF -> hkx
    #[clap(long, default_value_t = 30.0, value_parser = parse_fps, help_heading = "Animations")]
    pub fps: f64,

    /// The game adds the movement to other animations. Only needed for FBX and KF -> hkx
    #[clap(long, help_heading = "Animations")]
    pub additive: bool,

    /// The `Data` folder of the game. Without it, the installed Skyrim is used
    #[clap(long, value_name = "FOLDER", help_heading = "Animations")]
    pub data: Option<PathBuf>,

    #[clap(flatten)]
    pub meshes: MeshArgs,
}

impl Default for AnimationArgs {
    fn default() -> Self {
        Self {
            skeleton: None,
            fps: 30.0,
            additive: false,
            data: None,
            meshes: MeshArgs::default(),
        }
    }
}

fn parse_fps(text: &str) -> Result<f64, String> {
    match text.parse() {
        Ok(fps) if fps > 0.0 && fps <= 1000.0 => Ok(fps),
        _ => Err("expected a number from 0 to 1000".to_owned()),
    }
}

impl<'a> Rigs<'a> {
    pub(super) fn of_args(args: &'a AnimationArgs, jobs: &[Job]) -> Self {
        // They take much longer than the skeleton.
        let has_meshes = jobs.iter().any(|job| job.format.kind() == FileKind::Fbx);
        Self::new(
            args.skeleton.as_deref(),
            args.data.as_deref(),
            has_meshes.then_some(&args.meshes),
            Textures::Embed,
        )
    }
}

/// `None`: this is no animation.
const fn of_format(format: Format) -> Option<animation::Format> {
    Some(match format {
        Format::Fbx => animation::Format::Fbx(rig_fbx::Format::Binary),
        Format::FbxText => animation::Format::Fbx(rig_fbx::Format::Text),
        Format::Kf => animation::Format::Kf,
        Format::Json => animation::Format::Json,
        _ => return None,
    })
}

impl Converter<'_> {
    /// hkx -> FBX, KF, JSON
    pub fn export(&self, job: &Job, document: &Document<'_>) -> Result<Option<Skipped>> {
        let format = of_format(job.format).ok_or(Error::NoFeature("animation"))?;
        if animation::has_animation(document) {
            let rig = self.rigs.of_file(&job.input)?;
            let rig = rig.get()?;
            return export(&self.rigs, rig, document, format, &job.root, &job.output)
                .map(|()| None);
        }
        if job.is_in_folder {
            return Ok(Some(Skipped));
        }

        // A skeleton without an animation
        let rig = self.rigs.of_skeleton(&job.input)?;
        let rig = rig.get()?;
        if format == animation::Format::Json {
            files::write(&job.output, json::write_skeleton(&rig.skeleton))?;
            return Ok(None);
        }
        let rest = rig.skeleton.bones.iter().map(|bone| bone.rest).collect();
        let rest = Animation::new(0.0, 1, rest, Vec::new()).map_err(Error::other)?;
        write_animation(&self.rigs, rig, &rest, format, &job.root, &job.output)?;
        Ok(None)
    }

    /// FBX, KF, JSON -> all others
    pub fn import(&self, job: &Job) -> Result<()> {
        let args = &self.args.animation;
        let rig = self.rigs.of_file(&job.input)?;
        let rig = rig.get()?;
        let mut animation = animation::read(&job.input, &rig.skeleton, args.fps)?;
        animation.is_additive |= args.additive;
        match (job.format.target(), of_format(job.format)) {
            (Some(target), _) => {
                let document = animation::to_document(&animation, &rig.skeleton)?;
                self.write(document, target, &job.output)
            }
            (None, Some(format)) => {
                write_animation(&self.rigs, rig, &animation, format, &job.root, &job.output)
            }
            (None, None) => Err(Error::other("an animation cannot become a plugin")),
        }
    }
}

/// Writes all animations of a file. A killmove can have two actors, and the second one gets its own file.
pub fn export(
    rigs: &Rigs<'_>,
    rig: &Rig,
    document: &Document<'_>,
    format: animation::Format,
    root: &Path,
    output: &Path,
) -> Result<()> {
    let animations = rig_hkx::read_animations(document, &rig.skeleton).map_err(Error::other)?;
    let mut output = output.to_path_buf();
    for animation in &animations {
        write_animation(rigs, rig, animation, format, root, &output)?;
        output = animation::second_path(&output);
    }
    Ok(())
}

fn write_animation(
    rigs: &Rigs<'_>,
    rig: &Rig,
    animation: &Animation,
    format: animation::Format,
    root: &Path,
    output: &Path,
) -> Result<()> {
    let is_external = rigs.textures == Textures::External;
    let external = match is_external && !rig.meshes.is_empty() {
        true => Some(rigs.with_external_images(&rig.meshes, root, output)?),
        false => None,
    };
    let meshes = external.as_deref().unwrap_or(&rig.meshes);
    animation::write(output, animation, &rig.skeleton, meshes, format)
}
