//! `hkxc check`
use super::color::{ERROR, NOTE, SUCCESS};
use crate::{
    error::Result,
    files::{self, FileKind},
};
use havok_document::Problem;
use std::{io, path::PathBuf};

/// Command examples.
pub fn examples() -> String {
    use super::color::{Example, examples};
    examples(
        Some(
            "Finds pointers that would crash the game: the target has the wrong class, or does not exist.

e.g. #0010 hkbStateMachineStateInfo.generator -> #0042: expected hkbGenerator, [...], but got hkbTimerModifier",
        ),
        &[
            Example::new("Check one file", "hkxc check ./0_master.hkx"),
            Example::new("Check all hkx, hkt and XML files of a directory", "hkxc check ./meshes"),
        ],
    )
}

#[derive(Debug, clap::Args)]
#[clap(arg_required_else_help = true, after_long_help = examples())]
pub(crate) struct Args {
    /// hkx/hkt/xml file, or a directory
    pub path: PathBuf,
    /// Also show pointers that cannot be checked, because the class tables do not know their type
    #[clap(long)]
    pub untyped: bool,
}

/// # Errors
/// At least one file has a problem, or cannot be read.
pub fn check(args: &Args) -> Result<()> {
    let paths = files::find(&args.path, FileKind::is_havok)?;
    let mut bad_files = 0_usize;
    for path in &paths {
        let problems = match files::with_document(path, |document| Ok(document.check())) {
            Ok(problems) => problems,
            Err(error) => {
                anstream::println!("{ERROR}{}{ERROR:#}\n{error}\n", path.display());
                bad_files = bad_files.saturating_add(1);
                continue;
            }
        };
        let is_bad = problems.iter().any(Problem::is_error);
        bad_files = bad_files.saturating_add(is_bad.into());
        if !is_bad && !(args.untyped && !problems.is_empty()) {
            continue;
        }
        anstream::println!("{}", path.display());
        for problem in &problems {
            match problem.is_error() {
                true => anstream::println!("  {ERROR}error{ERROR:#}: {problem}"),
                false if args.untyped => anstream::println!("  {NOTE}note{NOTE:#}: {problem}"),
                false => {}
            }
        }
    }

    if bad_files > 0 {
        let message = format!("{bad_files} of {} files have errors.", paths.len());
        return Err(io::Error::other(message).into());
    }
    anstream::println!("{SUCCESS}No errors in {} files.{SUCCESS:#}", paths.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TempDir;

    const STATE_WITH_MODIFIER: &str = r##"
<hkobject name="#0001" class="hkbStateMachineStateInfo" signature="0xed7f9d0">
    <hkparam name="generator">#0002</hkparam>
</hkobject>
<hkobject name="#0002" class="hkbTimerModifier" signature="0x338b4879"></hkobject>
"##;

    #[test]
    fn wrong_target_is_an_error() {
        let dir = TempDir::new("check");
        let check = |path: &str| {
            let path = dir.0.join(path);
            check(&Args {
                path,
                untyped: false,
            })
        };

        let good = STATE_WITH_MODIFIER.replace("hkbTimerModifier", "hkbClipGenerator");
        files::write(&dir.0.join("inner/good.xml"), good).unwrap();
        assert!(check("").is_ok());

        files::write(&dir.0.join("bad.xml"), STATE_WITH_MODIFIER).unwrap();
        let error = check("").unwrap_err().to_string();
        assert!(error.contains("1 of 2 files have errors."), "{error}");
        assert!(check("inner/good.xml").is_ok());
        assert!(check("missing.hkx").is_err());
    }
}
