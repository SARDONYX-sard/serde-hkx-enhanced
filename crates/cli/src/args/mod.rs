#[cfg(feature = "animation")]
mod actor;
#[cfg(feature = "bsa")]
mod bsa;
mod check;
pub(crate) mod color;
mod convert;
mod diff;
mod dump;
#[cfg(any(feature = "animation", feature = "papyrus"))]
mod installed;
mod tree;
mod verify;

use self::color::get_styles;
use crate::{
    error::{Error, Result},
    files::FileKind,
};
use clap::CommandFactory as _;
use std::{io, path::PathBuf};

pub(crate) fn run(args: Args) -> Result<()> {
    // For drag & drop
    if !args.inputs.is_empty() {
        return drop_files(args.inputs);
    }
    match args.subcommand {
        Some(SubCommands::Convert(args)) => convert::convert(&args),
        #[cfg(feature = "animation")]
        Some(SubCommands::Actor(command)) => actor::run(&command),
        #[cfg(feature = "bsa")]
        Some(SubCommands::Bsa(command)) => bsa::run(&command),
        Some(SubCommands::Tree(args)) => tree::tree(&args),
        Some(SubCommands::Dump(args)) => dump::dump(&args),
        Some(SubCommands::Diff(args)) => diff::diff(&args),
        Some(SubCommands::Verify(args)) => verify::verify(&args),
        Some(SubCommands::Check(args)) => check::check(&args),
        Some(SubCommands::Completions { shell }) => {
            clap_complete::generate(shell, &mut Args::command(), "hkxc", &mut io::stdout());
            Ok(())
        }
        None => {
            Args::command().print_long_help()?;
            let message = "`hkxc` needs a subcommand, or the path of a file";
            Err(Error::from(io::Error::new(
                io::ErrorKind::InvalidInput,
                message,
            )))
        }
    }
}

/// Writes the other format next to each file, and unpacks archives.
fn drop_files(inputs: Vec<PathBuf>) -> Result<()> {
    let is_archive = |path: &PathBuf| matches!(FileKind::of(path), Ok(FileKind::Archive));
    let (archives, files): (Vec<_>, Vec<_>) = inputs.into_iter().partition(is_archive);
    #[cfg(feature = "bsa")]
    for archive in &archives {
        bsa::unpack(archive, &archive.with_extension(""), None)?;
    }
    #[cfg(not(feature = "bsa"))]
    if let Some(archive) = archives.first() {
        return Err(Error::NoFeature("bsa").with_path(archive));
    }
    match files.is_empty() {
        true => Ok(()),
        false => convert::to_the_other_format(files),
    }
}

fn examples() -> String {
    use color::{Example, examples};
    examples(
        Some(
            "Drop files on the program, or give their paths: the other format is written next to them.",
        ),
        &[
            Example::new(
                "hkx <-> XML, esp <-> XML, psc <-> pex, fbx or kf -> hkx, and unpack a bsa",
                "hkxc ./defaultmale.hkx",
            ),
            Example::new(
                "All files of a folder",
                "hkxc convert ./LeMod -o ./SeMod -f amd64",
            ),
            #[cfg(feature = "animation")]
            Example::new(
                "Animation -> FBX, with the cow of the game",
                "hkxc convert ./idle.hkx -f fbx -s cow",
            ),
            #[cfg(feature = "animation")]
            Example::new(
                "All animations of the cow in the game -> FBX",
                "hkxc actor export cow",
            ),
            #[cfg(feature = "bsa")]
            Example::new("Make an archive", "hkxc bsa pack ./MyMod"),
            Example::new("Find out why the game crashes", "hkxc check ./meshes"),
        ],
    )
}

/// CLI command arguments
#[derive(Debug, clap::Parser)]
#[clap(version, about, author)]
#[clap(styles = get_styles())]
#[clap(arg_required_else_help = true, args_conflicts_with_subcommands = true, after_long_help = examples())]
pub(crate) struct Args {
    /// Files to convert to their other format, for drag & drop. hkx files are 64bit
    #[clap(value_name = "FILE")]
    pub inputs: Vec<PathBuf>,

    #[clap(subcommand)]
    subcommand: Option<SubCommands>,

    /// Disable colored output. Only a terminal gets colors anyway
    // NOTE: This is read before parsing(see `main`) to apply it to help/errors of clap too.
    #[clap(global = true, long, display_order = 103)]
    pub no_color: bool,
}

impl Args {
    /// Parse args with `--no-color`/`NO_COLOR` applied to clap(help, errors) and `anstream`(others).
    pub fn parse_with_color() -> Self {
        use clap::FromArgMatches as _;

        let no_color = std::env::args_os().any(|arg| arg == "--no-color");
        if no_color {
            anstream::ColorChoice::Never.write_global();
        }
        let color = if no_color {
            clap::ColorChoice::Never
        } else {
            clap::ColorChoice::Auto // Auto: terminal only, respects `NO_COLOR` env
        };

        let mut matches = Self::command().color(color).get_matches();
        Self::from_arg_matches_mut(&mut matches).unwrap_or_else(|err| err.exit())
    }
}

#[derive(Debug, clap::Parser)]
pub(crate) enum SubCommands {
    /// hkx, XML, FBX, KF, JSON, esp, psc, pex: each other
    Convert(convert::Args),

    /// The creatures of the game, and their animations
    #[cfg(feature = "animation")]
    #[clap(subcommand)]
    Actor(actor::Command),

    /// Archives of the game (bsa, ba2)
    #[cfg(feature = "bsa")]
    #[clap(subcommand)]
    Bsa(bsa::Command),

    /// Show dependency tree from havok behavior(hkx/xml file)
    Tree(tree::Args),

    /// Dump binary data in hexadecimal
    Dump(dump::Args),

    /// Show diff between two files.(hkx files are compared as hexdump)
    Diff(diff::Args),

    /// Parallel hkx reproduction checks. Shows the difference if there is one
    Verify(verify::Args),

    /// Find pointers to objects of the wrong class. They crash the game
    Check(check::Args),

    /// Generate shell completions
    #[clap(arg_required_else_help = true)]
    Completions {
        /// The shell to generate the completions for
        #[arg(value_enum)]
        shell: clap_complete::Shell,
    },
}
