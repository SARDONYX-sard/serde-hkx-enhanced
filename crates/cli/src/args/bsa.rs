//! Archives
use super::color::SUCCESS;
use crate::{
    error::{Error, Result},
    files,
    progress::{self, Progress},
};
use bsa::Archive;
use std::path::{Component, Path, PathBuf};

fn examples() -> String {
    use super::color::{Example, examples};
    examples(
        None,
        &[
            Example::new(
                "Files of an archive",
                "hkxc bsa list ./Skyrim-Animations.bsa",
            ),
            Example::new("Unpack", "hkxc bsa unpack ./MyMod.bsa")
                .with_note("the files are in the folder `MyMod`"),
            Example::new(
                "Unpack only some files",
                "hkxc bsa unpack ./Skyrim-Animations.bsa --only actors/cow -o ./cow",
            ),
            Example::new("Pack for Skyrim SE", "hkxc bsa pack ./MyMod"),
            Example::new(
                "Pack for Skyrim LE",
                "hkxc bsa pack ./MyMod -g le -o ./MyMod.bsa",
            ),
        ],
    )
}

#[derive(Debug, clap::Subcommand)]
#[clap(after_long_help = examples())]
pub(crate) enum Command {
    /// Show the names and sizes of the files
    #[clap(after_long_help = examples())]
    List {
        archive: PathBuf,
        /// Only files with this text in their path
        #[clap(long, value_name = "TEXT")]
        only: Option<String>,
    },
    /// Write the files to a folder
    #[clap(after_long_help = examples())]
    Unpack {
        #[clap(required = true)]
        archives: Vec<PathBuf>,
        /// Without it, each archive gets a folder with its name
        #[clap(short, long)]
        output: Option<PathBuf>,
        /// Only files with this text in their path
        #[clap(long, value_name = "TEXT")]
        only: Option<String>,
    },
    /// Make an archive from all files of a folder
    #[clap(after_long_help = examples())]
    Pack {
        /// Has the same sub folders as `Data`, e.g. `meshes`
        folder: PathBuf,
        /// Without it, the archive has the name of the folder
        #[clap(short, long)]
        output: Option<PathBuf>,
        #[clap(short, long, value_enum, default_value_t = Game::Se)]
        game: Game,
        /// Loads faster, but needs more space
        #[clap(long)]
        no_compression: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Game {
    /// Skyrim LE
    Le,
    /// Skyrim SE and AE
    Se,
    /// Fallout 4 and 76, but not for textures
    Fo4,
}

pub fn run(command: &Command) -> Result<()> {
    match command {
        Command::List { archive, only } => {
            let opened = Archive::open(archive).map_err(Error::other)?;
            for (name, size) in files_of(&opened, only.as_deref()) {
                anstream::println!("{size:>10}  {name}");
            }
            Ok(())
        }
        Command::Unpack {
            archives,
            output,
            only,
        } => archives.iter().try_for_each(|archive| {
            let folder = match output {
                Some(output) => output.clone(),
                None => archive.with_extension(""),
            };
            unpack(archive, &folder, only.as_deref())
        }),
        Command::Pack {
            folder,
            output,
            game,
            no_compression,
        } => pack(folder, output.as_deref(), *game, !no_compression),
    }
}

fn files_of<'a>(
    archive: &'a Archive,
    only: Option<&str>,
) -> impl Iterator<Item = (&'a str, u32)> + use<'a> {
    let only = bsa::normalize(only.unwrap_or_default());
    archive
        .files()
        .filter(move |(name, _)| name.contains(&only))
}

pub fn unpack(path: &Path, folder: &Path, only: Option<&str>) -> Result<()> {
    if folder.is_file() || folder == path {
        return Err(Error::other("the output is a file. Use `-o` for a folder").with_path(folder));
    }
    let archive = Archive::open(path).map_err(Error::other)?;
    let names: Vec<_> = files_of(&archive, only)
        .map(|(name, _)| PathBuf::from(name))
        .collect();
    if names.is_empty() {
        return Err(Error::other("the archive has no such files").with_path(path));
    }
    let results = progress::for_each(&names, |name| {
        if !is_inside(name) {
            return Err(Error::other("the file would be outside of the folder"));
        }
        let content = archive
            .read(&name.to_string_lossy())
            .map_err(Error::other)?;
        let content = content.ok_or_else(|| Error::other("the file is missing"))?;
        files::write(&folder.join(name), content)
    });
    let done = results.iter().filter(|result| result.is_ok()).count();
    anstream::println!(
        "{SUCCESS}{done} files are in {}{SUCCESS:#}",
        folder.display()
    );
    progress::failures(names.iter().map(PathBuf::as_path), results)
}

/// An archive can come from anyone, so its names must not leave the folder.
fn is_inside(name: &Path) -> bool {
    name.components().all(|part| match part {
        // `file:stream` is another file on Windows.
        Component::Normal(part) => !part.to_string_lossy().contains(':'),
        _ => false,
    })
}

fn pack(folder: &Path, output: Option<&Path>, game: Game, is_compressed: bool) -> Result<()> {
    let (format, extension) = match game {
        Game::Le => (bsa::Format::SkyrimLe, "bsa"),
        Game::Se => (bsa::Format::SkyrimSe, "bsa"),
        Game::Fo4 => (bsa::Format::Fallout4, "ba2"),
    };
    let output = match output {
        Some(output) => output.to_path_buf(),
        None => {
            // `.` has no name.
            let folder = std::path::absolute(folder)?;
            let mut name = folder.file_name().unwrap_or_default().to_os_string();
            name.push(".");
            name.push(extension);
            folder.with_file_name(name)
        }
    };
    let files = bsa::files_in(folder).map_err(Error::other)?;
    if files.is_empty() {
        return Err(Error::other("the folder has no files").with_path(folder));
    }
    if let Some(file) = files.iter().find(|file| !file.name.contains('/')) {
        anstream::eprintln!(
            "warning: `{}` is in no sub folder. The folder should have `meshes`, `textures`, ...",
            file.name
        );
    }
    let progress = Progress::new(files.len());
    let on_file = |_| progress.add(false);
    let result = bsa::pack(&files, &output, format, is_compressed, on_file);
    progress.finish();
    result.map_err(Error::other)?;
    let count = files.len();
    anstream::println!(
        "{SUCCESS}{count} files are in {}{SUCCESS:#}",
        output.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TempDir;

    #[test]
    fn there_and_back() {
        let dir = TempDir::new("bsa");
        let path = |path: &str| dir.0.join(path);
        let long = "a".repeat(5000);
        files::write(&path("mod/meshes/a.nif"), &long).unwrap();
        files::write(&path("mod/meshes/b/c.hkx"), "c").unwrap();
        for game in [Game::Le, Game::Se, Game::Fo4] {
            pack(&path("mod"), Some(&path("x.bsa")), game, true).unwrap();
            unpack(&path("x.bsa"), &path("all"), None).unwrap();
            assert_eq!(files::read_text(&path("all/meshes/a.nif")).unwrap(), long);
            std::fs::remove_dir_all(path("all")).unwrap();

            unpack(&path("x.bsa"), &path("all"), Some("Meshes\\B")).unwrap();
            assert!(path("all/meshes/b/c.hkx").exists());
            assert!(!path("all/meshes/a.nif").exists());
        }
        assert!(unpack(&path("x.bsa"), &path("all"), Some("missing")).is_err());
        pack(&path("mod"), None, Game::Se, false).unwrap();
        assert!(path("mod.bsa").exists());
    }

    #[test]
    fn names_that_leave_the_folder() {
        assert!(is_inside(Path::new("meshes/a.nif")));
        for name in ["../a", "a/../../b", "/a", "C:/a", "a:b"] {
            assert!(!is_inside(Path::new(name)), "{name}");
        }
    }
}
