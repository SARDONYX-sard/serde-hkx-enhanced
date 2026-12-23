//! The creatures of the game.
pub mod game;
pub mod rigs;

use self::{
    game::{ACTORS_HELP, Game},
    rigs::{MeshArgs, Rigs, Textures},
};
use crate::{
    animation,
    error::{Error, Result},
    files::{self, FileKind},
    progress,
};
use std::path::{Path, PathBuf};

fn list_examples() -> String {
    use super::color::{Example, examples};
    examples(
        Some(ACTORS_HELP),
        &[
            Example::new("All actors", "hkxc actor list"),
            Example::new("Only some", "hkxc actor list dragon"),
        ],
    )
}

fn export_examples() -> String {
    use super::color::{Example, examples};
    examples(
        Some(ACTORS_HELP),
        &[
            Example::new("All animations of the cow -> FBX", "hkxc actor export cow"),
            Example::new("Only some of them", "hkxc actor export cow --only attack"),
            Example::new(
                "All animations of the game",
                "hkxc actor export --all -o ./out",
            ),
            Example::new(
                "KF files of the wolf",
                "hkxc actor export canine/wolf -f kf",
            ),
        ],
    )
}

#[derive(Debug, clap::Subcommand)]
pub(crate) enum Command {
    /// Show the actors, and how many animations they have
    #[clap(after_long_help = list_examples())]
    List {
        /// Only actors with this text in their name
        name: Option<String>,

        /// The `Data` folder of the game. Without it, the installed Skyrim is used
        #[clap(long, value_name = "FOLDER")]
        data: Option<PathBuf>,
    },
    /// Animations of the game -> FBX, KF or JSON, with the meshes of the actor
    #[clap(arg_required_else_help = true, after_long_help = export_examples())]
    Export(ExportArgs),
}

#[derive(Debug, clap::Args)]
pub(crate) struct ExportArgs {
    /// e.g. `cow`, `canine/wolf`
    #[clap(value_name = "ACTOR", required_unless_present = "all")]
    pub actors: Vec<String>,

    /// All actors
    #[clap(long, conflicts_with = "actors")]
    pub all: bool,

    /// Only animations with this text in their path
    #[clap(long, value_name = "TEXT")]
    pub only: Option<String>,

    /// The files are in `<OUTPUT>/<ACTOR>`
    #[clap(short, long, default_value = "output")]
    pub output: PathBuf,

    /// What to write
    #[clap(short, long, visible_short_alias = 'v', value_enum, default_value_t = Format::Fbx, ignore_case = true)]
    pub format: Format,

    /// The `Data` folder of the game. Without it, the installed Skyrim is used
    #[clap(long, value_name = "FOLDER")]
    pub data: Option<PathBuf>,

    /// `--textures` is `external` here, if it is not given
    #[clap(flatten)]
    pub meshes: MeshArgs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Format {
    Fbx,
    #[value(alias = "fbx-ascii")]
    FbxText,
    Kf,
    Json,
}

impl Format {
    const fn get(self) -> (animation::Format, &'static str) {
        match self {
            Self::Fbx => (animation::Format::Fbx(rig_fbx::Format::Binary), "fbx"),
            Self::FbxText => (animation::Format::Fbx(rig_fbx::Format::Text), "fbx"),
            Self::Kf => (animation::Format::Kf, "kf"),
            Self::Json => (animation::Format::Json, "json"),
        }
    }
}

pub fn run(command: &Command) -> Result<()> {
    match command {
        Command::List { name, data } => list(name.as_deref(), data.as_deref()),
        Command::Export(args) => export(args),
    }
}

fn list(name: Option<&str>, data: Option<&Path>) -> Result<()> {
    let game = Game::open(data)?;
    let name = name.unwrap_or_default().to_lowercase();
    let actors: Vec<_> = game
        .actors
        .iter()
        .filter(|actor| actor.id.contains(&name))
        .collect();
    if actors.is_empty() {
        return Err(Error::other(format!(
            "there is no actor with `{name}` in its name"
        )));
    }
    let width = actors.iter().map(|actor| actor.id.len()).max().unwrap_or(0);
    for actor in actors {
        anstream::println!(
            "{:<width$} {:>5} animations {:>3} meshes  {}",
            actor.id,
            actor.animations(&game.data).len(),
            actor.meshes.len(),
            actor.skeleton
        );
    }
    Ok(())
}

struct Job {
    actor: String,
    /// Name in the game
    input: PathBuf,
    output: PathBuf,
}

fn export(args: &ExportArgs) -> Result<()> {
    let (format, extension) = args.format.get();
    let meshes = matches!(format, animation::Format::Fbx(_)).then_some(&args.meshes);
    let rigs = Rigs::new(None, args.data.as_deref(), meshes, Textures::External);
    let game = rigs.game()?;
    let actors = match args.all {
        true => game.actors.iter().collect(),
        false => args
            .actors
            .iter()
            .map(|name| game.actor(name))
            .collect::<Result<Vec<_>>>()?,
    };

    let only = args.only.as_deref().unwrap_or_default();
    let only = bsa::normalize(only);
    let mut jobs = Vec::new();
    for actor in actors {
        for (name, inner) in actor.animations(&game.data) {
            if inner.contains(&only) {
                let output = args.output.join(&actor.id).join(inner);
                jobs.push(Job {
                    actor: actor.id.clone(),
                    input: name.into(),
                    output: output.with_extension(extension),
                });
            }
        }
    }
    if jobs.is_empty() {
        return Err(Error::other("there are no such animations"));
    }

    let results = progress::for_each(&jobs, |job| {
        let rig = rigs.of_actor(&job.actor)?;
        let hkx = game.read(None, &job.input.to_string_lossy())?;
        files::with_document_of(FileKind::Hkx, &hkx, |document| {
            super::convert::animation::export(
                &rigs,
                rig.get()?,
                &document,
                format,
                &args.output,
                &job.output,
            )
        })
    });
    let done = results.iter().filter(|result| result.is_ok()).count();
    anstream::println!("{done} animations are in {}", args.output.display());
    progress::failures(jobs.iter().map(|job| job.input.as_path()), results)
}
