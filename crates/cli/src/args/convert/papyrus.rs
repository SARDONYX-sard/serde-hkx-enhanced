//! psc <-> pex: scripts of Skyrim
use super::{Format, Job};
use crate::{
    args::installed,
    error::{Error, Result},
    files,
};
use papyrus_compiler::{CompileError, CompileOptions, PexHeader, loader};
use papyrus_ide::{Diagnostic, Workspace};
use papyrus_intern::Name;
use papyrus_pex::PexFile;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

/// Where the sources of the game are in `Data`: of the Creation Kit of LE (and SKSE), and of SE.
const GAME_SOURCES: [&str; 2] = ["Scripts/Source", "Source/Scripts"];
const FLAGS: &str = "TESV_Papyrus_Flags.flg";

#[derive(Debug, Default, clap::Args)]
pub(crate) struct PapyrusArgs {
    /// Folder with sources (psc) that the scripts use. The folders of the scripts and those of the game
    /// are searched too
    #[clap(long, value_name = "FOLDER", help_heading = "Scripts")]
    pub import: Vec<PathBuf>,

    /// The same as `-optimize` of the compiler of the Creation Kit
    #[clap(long, help_heading = "Scripts")]
    pub optimize: bool,
}

/// All scripts to compile, and what they use.
pub struct Compiler {
    workspace: Workspace,
    options: CompileOptions,
    /// Are the sources of the game there? Without `Form`, the compiler checks neither names nor types, and
    /// writes a pex file that does something else.
    has_game: bool,
}

impl Compiler {
    /// `None`: there is nothing to compile.
    ///
    /// `data`: the `Data` folder. `None`: finds the installed game.
    pub fn for_jobs(args: &PapyrusArgs, data: Option<&Path>, jobs: &[Job]) -> Option<Self> {
        let scripts: Vec<PathBuf> = jobs
            .iter()
            .filter(|job| job.format == Format::Pex)
            .map(|job| absolute(&job.input))
            .collect();
        if scripts.is_empty() {
            return None;
        }

        let data = data.map_or_else(installed::data_folder, |data| Some(data.to_path_buf()));
        let of_game: Vec<_> = data
            .iter()
            .flat_map(|data| GAME_SOURCES.map(|folder| data.join(folder)))
            .filter(|folder| folder.is_dir())
            .collect();
        // The first folder with a script wins.
        let mut imports = args.import.clone();
        imports.extend(top_folders(&scripts));
        imports.extend(of_game);

        let mut workspace = Workspace::new();
        // Without the file, the compiler knows the flags of Skyrim.
        let flags = imports.iter().map(|folder| folder.join(FLAGS));
        if let Some((path, text)) =
            { flags }.find_map(|path| files::read_text(&path).ok().map(|text| (path, text)))
        {
            workspace.set_flags_file(path, text.into());
        }
        loader::load(&mut workspace, &scripts, &imports);
        Some(Self {
            options: CompileOptions {
                optimize: args.optimize,
                header: PexHeader {
                    // The compiler of the Creation Kit writes them into each script that a mod releases.
                    user: Some(String::new()),
                    computer: Some(String::new()),
                    ..PexHeader::default()
                },
                ..CompileOptions::default()
            },
            has_game: workspace.script(Name::new("Form")).is_some(),
            workspace,
        })
    }

    /// Writes a pex file.
    ///
    /// # Errors
    /// The script has errors, or a file cannot be read or written.
    pub fn compile(&self, input: &Path, output: &Path) -> Result<()> {
        if !self.has_game {
            return Err(Error::other(
                "the sources of the game are needed (e.g. `Form.psc`, from the Creation Kit). Use `--data` for its `Data` folder, or `--import`",
            ));
        }
        let unreadable = || Error::other("cannot read the script");
        let file = self
            .workspace
            .file_id(&absolute(input))
            .ok_or_else(unreadable)?;
        match papyrus_compiler::compile(&self.workspace, file, &self.options) {
            Ok(pex) => files::write(output, pex.to_bytes().map_err(Error::other)?),
            Err(CompileError::Unreadable) => Err(unreadable()),
            Err(CompileError::Diagnostics(diagnostics)) => {
                let source = self.workspace.text(file).unwrap_or_default();
                let lines: Vec<_> = diagnostics
                    .iter()
                    .map(|diagnostic| line_of(input, &source, diagnostic))
                    .collect();
                Err(Error::other(lines.join("\n")))
            }
        }
    }
}

/// Writes a psc file.
///
/// # Errors
/// The pex file is broken or of another game, or a file cannot be read or written.
pub fn decompile(input: &Path, output: &Path) -> Result<()> {
    let bytes = std::fs::read(input)?;
    let pex = PexFile::from_bytes(&bytes).map_err(Error::other)?;
    let name = input.file_name().unwrap_or_default().to_string_lossy();
    let source = papyrus_decompiler::decompile(&pex);
    files::write(
        output,
        format!("; Decompiled from {name}. This is not the original source.\n\n{source}"),
    )
}

/// `file(line,column): message`, as the compiler of the Creation Kit writes it. Editors know this format.
fn line_of(path: &Path, source: &str, diagnostic: &Diagnostic) -> String {
    let start = usize::from(diagnostic.range.start());
    let before = source.get(..start).unwrap_or(source);
    let line = before.split('\n').count();
    let column = before
        .rsplit('\n')
        .next()
        .map_or(0, |line| line.chars().count())
        .saturating_add(1);
    format!(
        "{}({line},{column}): {}",
        path.display(),
        diagnostic.message
    )
}

/// The compiler knows files by their absolute path.
fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// The folders of the files, without those in another one of them.
fn top_folders(files: &[PathBuf]) -> Vec<PathBuf> {
    let folders: BTreeSet<&Path> = files.iter().filter_map(|file| file.parent()).collect();
    let is_top = |folder: &&&Path| {
        let mut above = folder.ancestors().skip(1);
        !above.any(|above| folders.contains(above))
    };
    let tops = folders.iter().filter(is_top);
    tops.map(|folder| folder.to_path_buf()).collect()
}
