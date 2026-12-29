use super::color::is_color_enabled;
use crate::{
    error::Result,
    files::{self, FileKind},
    hexdump,
};
use std::{
    io,
    path::{Path, PathBuf},
};

/// Command examples.
pub fn examples() -> String {
    use super::color::{Example, examples};
    examples(
        None,
        &[
            Example::new(
                "XML diff -> stdout",
                "hkxc diff ./defaultmale_by_hkxcmd.xml ./defaultmale_by_HavokBehaviorProcess.xml",
            ),
            Example::new(
                "hkx hexdump diff -> stdout",
                "hkxc diff ./defaultmale_by_hkxcmd.hkx ./defaultmale_by_HavokBehaviorProcess.hkx",
            ),
            Example::new(
                "hexdump diff -> a file(no color)",
                "hkxc diff ./defaultmale_x86_hexdump.txt ./defaultmale_x64_hexdump.txt -o diff.txt",
            ),
        ],
    )
}

#[derive(Debug, clap::Args)]
#[clap(arg_required_else_help = true, after_long_help = examples())]
pub(crate) struct Args {
    /// Old path
    pub old: PathBuf,
    /// New path
    pub new: PathBuf,

    /// If specified, write to a file (If not specified, stdout)
    #[clap(short, long)]
    pub output: Option<PathBuf>,
}

pub fn diff(args: &Args) -> Result<()> {
    let (old, new) = (text(&args.old)?, text(&args.new)?);
    // A file never has color.
    let has_color = args.output.is_none() && is_color_enabled(&io::stdout());
    files::write_text(args.output.as_deref(), &show(&old, &new, has_color))
}

pub fn show(old: &str, new: &str, has_color: bool) -> String {
    match has_color {
        true => crate::diff::colored_diff(old, new),
        false => crate::diff::diff(old, new),
    }
}

/// Hex dump of an hkx or hkt file, or any text.
fn text(path: &Path) -> Result<String> {
    let text = match FileKind::of(path) {
        Ok(FileKind::Hkx | FileKind::Hkt) => match std::fs::read(path) {
            Ok(bytes) => Ok(hexdump::from_bytes(&bytes)),
            Err(error) => Err(error.into()),
        },
        _ => files::read_text(path),
    };
    text.map_err(|error| error.with_path(path))
}
