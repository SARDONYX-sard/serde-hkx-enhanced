mod args;
mod diff;
mod hexdump;
#[cfg(test)]
mod test_dir;
mod tree;

use crate::args::Args;
#[cfg(feature = "animation")]
use hkxc_common::animation;
use hkxc_common::{contents, error, files, progress};
use std::process::ExitCode;

fn main() -> ExitCode {
    match args::run(Args::parse_with_color()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let red = args::color::ERROR;
            anstream::eprintln!("{red}[Error]\n{error}{red:#}");
            ExitCode::FAILURE
        }
    }
}
