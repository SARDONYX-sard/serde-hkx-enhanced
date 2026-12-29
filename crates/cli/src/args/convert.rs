//! Converts files of all kinds.
#[cfg(feature = "animation")]
pub mod animation;
#[cfg(feature = "papyrus")]
mod papyrus;

use crate::{
    contents::{self, Target},
    error::{Error, Result},
    files::{self, FileKind},
    progress,
};
use hkx::{
    Document,
    schema::{PointerSize, SCHEMAS, Schema},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

/// Command examples.
pub fn examples() -> String {
    use super::color::{Example, examples};
    let intro = "\
Without `-f`, the name of the output tells the format. Without both, each file becomes what is needed most:
  hkx -> XML, XML, hkt -> hkx (64bit), fbx, kf, json -> hkx (64bit), esp -> XML, XML of an esp -> esp,
  psc -> pex, pex -> psc

Folders need `-f`. All files that can be converted are taken, except for JSON and plugins. `--from` takes only one kind.";
    examples(
        Some(intro),
        &[
            Example::new("hkx -> XML, and back", "hkxc convert defaultmale.hkx"),
            Example::new(
                "All files of a mod for Skyrim SE (32bit -> 64bit)",
                "hkxc convert ./LeMod -o ./SeMod -f amd64",
            ),
            Example::new(
                "hkx -> tag file of Havok",
                "hkxc convert defaultmale.hkx -o defaultmale.hkt",
            )
            .with_note("its XML: `-f tag-xml`. Both can be converted back"),
            #[cfg(feature = "animation")]
            Example::new(
                "Animation -> FBX, with the cow of the game",
                "hkxc convert idle.hkx -o idle.fbx -s cow",
            ),
            #[cfg(feature = "animation")]
            Example::new(
                "Animation -> KF, with your own skeleton",
                "hkxc convert idle.hkx -f kf -s skeleton.hkx",
            ),
            #[cfg(feature = "animation")]
            Example::new("FBX of Blender -> hkx", "hkxc convert idle.fbx -s cow"),
            #[cfg(feature = "animation")]
            Example::new(
                "All animations of a mod -> FBX",
                "hkxc convert ./MyMod/meshes/actors -o ./out -f fbx",
            )
            .with_note("the paths tell the actors, so there is no `-s`"),
            #[cfg(feature = "papyrus")]
            Example::new(
                "Compile the scripts of a mod, and decompile them",
                "hkxc convert ./MyMod/Source/Scripts -o ./MyMod/Scripts -f pex",
            )
            .with_note("back: `-f psc`. Sources of other mods: `--import`"),
            #[cfg(feature = "esp")]
            Example::new("Plugin -> XML, and back", "hkxc convert MyMod.esp"),
            #[cfg(feature = "hk2014")]
            Example::new(
                "Skyrim -> Fallout 4, if it has the same classes",
                "hkxc convert idle.hkx -o fo4.hkx --edition 2014",
            ),
        ],
    )
}

#[derive(Debug, Default, clap::Args)]
#[clap(arg_required_else_help = true, after_long_help = examples())]
pub(crate) struct Args {
    /// Files or folders: hkx, hkt, xml, fbx, kf, json, esp, psc, pex
    #[clap(required_unless_present = "input")]
    pub inputs: Vec<PathBuf>,
    /// The same as an input without `-i`
    #[clap(short, long, hide = true)]
    pub input: Vec<PathBuf>,

    /// A file or a folder. Without it, the new files are next to the old ones
    #[clap(short, long)]
    pub output: Option<PathBuf>,

    /// What to write
    #[clap(short, long, visible_short_alias = 'v', ignore_case = true)]
    pub format: Option<Format>,

    /// Only this kind of files of a folder
    #[clap(long, value_name = "KIND", ignore_case = true)]
    pub from: Option<FileKind>,

    /// The Havok version of the new file. Works if it has the same classes. Skyrim: 2010, Fallout 4: 2014
    #[clap(long, value_parser = parse_edition)]
    pub edition: Option<&'static Schema>,

    /// The `Data` folder of the game. Without it, the installed Skyrim is used
    #[cfg(any(feature = "animation", feature = "papyrus"))]
    #[clap(long, value_name = "FOLDER")]
    pub data: Option<PathBuf>,

    #[cfg(feature = "animation")]
    #[clap(flatten)]
    pub animation: animation::AnimationArgs,

    #[cfg(feature = "papyrus")]
    #[clap(flatten)]
    pub papyrus: papyrus::PapyrusArgs,
}

/// `2010`, `2014`
fn parse_edition(text: &str) -> Result<&'static Schema, String> {
    let schema = |year: &str| SCHEMAS.iter().find(|schema| schema.name.ends_with(year));
    match text.len() {
        4 => schema(text).copied(),
        _ => None,
    }
    .ok_or_else(|| {
        let names = SCHEMAS
            .iter()
            .map(|schema| schema.name.trim_start_matches("hk"));
        format!("expected one of: {}", names.collect::<Vec<_>>().join(", "))
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Format {
    /// 64bit hkx (Skyrim SE, Fallout 4)
    #[value(alias = "hkx")]
    Amd64,
    /// 32bit hkx (Skyrim LE)
    Win32,
    /// XML of hkx files, with the object IDs of hkxcmd. Or the XML of a plugin
    Xml,
    /// Tag file of Havok (hkt), for tools that read it. Only for the classes of Skyrim
    #[value(aliases = ["hkt", "tagfile"])]
    TagFile,
    /// XML of a tag file
    #[value(alias = "tagxml")]
    TagXml,
    /// FBX for Blender
    Fbx,
    /// FBX as text
    #[value(alias = "fbx-ascii")]
    FbxText,
    /// Gamebryo animation, for Blender with PyNifly and other tools
    Kf,
    /// Animation for scripts
    Json,
    /// Plugin (from XML)
    #[value(aliases = ["esm", "esl"])]
    Esp,
    /// Source of a script (from pex). Comments and default values of parameters are not in the pex
    Psc,
    /// Compiled script (from psc)
    Pex,
}

impl Format {
    const fn kind(self) -> FileKind {
        match self {
            Self::Amd64 | Self::Win32 => FileKind::Hkx,
            Self::Xml | Self::TagXml => FileKind::Xml,
            Self::TagFile => FileKind::Hkt,
            Self::Fbx | Self::FbxText => FileKind::Fbx,
            Self::Kf => FileKind::Kf,
            Self::Json => FileKind::Json,
            Self::Esp => FileKind::Plugin,
            Self::Psc => FileKind::Psc,
            Self::Pex => FileKind::Pex,
        }
    }

    /// `None`: this is no Havok file.
    const fn target(self) -> Option<Target> {
        Some(match self {
            Self::Amd64 => Target::Hkx(PointerSize::Eight),
            Self::Win32 => Target::Hkx(PointerSize::Four),
            Self::Xml => Target::Xml {
                with_ignored: false,
            },
            Self::TagFile => Target::TagFile {
                with_ignored: false,
            },
            Self::TagXml => Target::TagXml {
                with_ignored: false,
            },
            _ => return None,
        })
    }

    /// Is it useful to convert all files of this kind in a folder?
    const fn takes(self, from: FileKind) -> bool {
        match self {
            Self::Amd64 | Self::Win32 => matches!(
                from,
                FileKind::Hkx | FileKind::Hkt | FileKind::Xml | FileKind::Fbx | FileKind::Kf
            ),
            Self::Xml | Self::Fbx | Self::FbxText | Self::Kf | Self::Json => {
                matches!(from, FileKind::Hkx | FileKind::Hkt)
            }
            Self::TagFile => matches!(from, FileKind::Hkx | FileKind::Xml),
            Self::TagXml => matches!(from, FileKind::Hkx | FileKind::Hkt),
            Self::Esp => matches!(from, FileKind::Xml),
            Self::Psc => matches!(from, FileKind::Pex),
            Self::Pex => matches!(from, FileKind::Psc),
        }
    }

    /// By the extension
    fn of_output(output: &Path) -> Option<Self> {
        Some(match FileKind::of(output).ok()? {
            FileKind::Hkx => Self::Amd64,
            FileKind::Hkt => Self::TagFile,
            FileKind::Xml => Self::Xml,
            FileKind::Fbx => Self::Fbx,
            FileKind::Kf => Self::Kf,
            FileKind::Json => Self::Json,
            FileKind::Plugin => Self::Esp,
            FileKind::Psc => Self::Psc,
            FileKind::Pex => Self::Pex,
            FileKind::Archive => return None,
        })
    }

    fn default_for(input: &Path) -> Result<Self> {
        Ok(match FileKind::of(input)? {
            FileKind::Xml if files::is_plugin_xml(input)? => Self::Esp,
            FileKind::Hkx | FileKind::Plugin => Self::Xml,
            FileKind::Hkt | FileKind::Xml | FileKind::Fbx | FileKind::Kf | FileKind::Json => {
                Self::Amd64
            }
            FileKind::Psc => Self::Pex,
            FileKind::Pex => Self::Psc,
            FileKind::Archive => return Err(Error::other("use `hkxc bsa unpack` for archives")),
        })
    }
}

/// For drag & drop: writes the other format next to each file.
pub fn to_the_other_format(inputs: Vec<PathBuf>) -> Result<()> {
    convert(&Args {
        inputs,
        ..Args::default()
    })
}

struct Job {
    input: PathBuf,
    output: PathBuf,
    format: Format,
    /// The user did not choose this file, so it is no error if it has no animation.
    #[cfg_attr(not(feature = "animation"), expect(dead_code))]
    is_in_folder: bool,
    /// The folder of all outputs
    #[cfg_attr(not(feature = "animation"), expect(dead_code))]
    root: PathBuf,
}

/// There is nothing to convert in the file.
struct Skipped;

pub fn convert(args: &Args) -> Result<()> {
    let jobs = plan(args)?;
    if jobs.is_empty() {
        return Err(Error::other("there are no files to convert"));
    }
    let converter = Converter {
        args,
        #[cfg(feature = "animation")]
        rigs: super::actor::rigs::Rigs::of_args(&args.animation, args.data.as_deref(), &jobs),
        #[cfg(feature = "papyrus")]
        compiler: papyrus::Compiler::for_jobs(&args.papyrus, args.data.as_deref(), &jobs),
    };
    let mut results = progress::for_each(&jobs, |job| converter.convert(job));
    if let ([job], Some(Err(_))) = (jobs.as_slice(), results.last())
        && let Some(Err(error)) = results.pop()
    {
        return Err(error.with_path(&job.input));
    }
    let skipped = results
        .iter()
        .filter(|result| matches!(result, Ok(Some(Skipped))))
        .count();
    if skipped > 0 {
        anstream::eprintln!("{skipped} files have no animation");
    }
    progress::failures(jobs.iter().map(|job| job.input.as_path()), results)
}

/// Which files to read and write.
fn plan(args: &Args) -> Result<Vec<Job>> {
    let mut jobs = Vec::new();
    let mut inputs = args.inputs.iter().chain(&args.input);
    let is_one_file = match (inputs.next(), inputs.next()) {
        (Some(input), None) => !input.is_dir(),
        _ => false,
    };
    for input in args.inputs.iter().chain(&args.input) {
        let with_path = |error: Error| error.with_path(input);
        if !input.is_dir() {
            let by_output = match &args.output {
                Some(output) if is_one_file && !is_folder(output) => Format::of_output(output),
                _ => None,
            };
            let format = match args.format.or(by_output) {
                Some(format) => format,
                None => Format::default_for(input).map_err(with_path)?,
            };
            let output = match &args.output {
                Some(output) if is_one_file && !is_folder(output) => output.clone(),
                Some(output) => output.join(output_name(input, format)),
                None => input.with_file_name(output_name(input, format)),
            };
            let root = match &args.output {
                Some(output) if is_folder(output) || !is_one_file => output.clone(),
                _ => output
                    .parent()
                    .unwrap_or_else(|| Path::new(""))
                    .to_path_buf(),
            };
            jobs.push(Job {
                input: input.clone(),
                output,
                format,
                is_in_folder: false,
                root,
            });
            continue;
        }

        let Some(format) = args.format else {
            return Err(with_path(Error::other(
                "a folder needs `-f`, e.g. `-f amd64`",
            )));
        };
        let is_wanted = |kind| {
            args.from
                .map_or_else(|| format.takes(kind), |from| from == kind)
        };
        let root = args.output.as_ref().unwrap_or(input);
        for file in files::find(input, is_wanted).map_err(|error| with_path(error.into()))? {
            if is_side_file(&file) {
                continue;
            }
            let inner = file.strip_prefix(input).unwrap_or(&file);
            let output = root.join(inner.with_file_name(output_name(&file, format)));
            jobs.push(Job {
                input: file,
                output,
                format,
                is_in_folder: true,
                root: root.clone(),
            });
        }
    }

    // Otherwise the last one of them would win.
    let mut outputs = HashMap::with_capacity(jobs.len());
    for job in &jobs {
        if let Some(other) = outputs.insert(&job.output, &job.input) {
            return Err(Error::other(format!(
                "these files would both become {}. Use `--from` for only one kind:\n  {}\n  {}",
                job.output.display(),
                other.display(),
                job.input.display()
            )));
        }
    }
    Ok(jobs)
}

/// Is an output with this path a folder?
fn is_folder(output: &Path) -> bool {
    output.is_dir() || output.extension().is_none()
}

/// Files that this program writes in addition to an animation.
fn is_side_file(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    name.to_lowercase().ends_with(".annotations.json")
}

/// `a.hkx` -> `a.xml`, `Skyrim.esm` <-> `Skyrim.esm.xml`
fn output_name(input: &Path, format: Format) -> PathBuf {
    let name = Path::new(input.file_name().unwrap_or_default());
    let is_plugin = |path: &Path| matches!(FileKind::of(path), Ok(FileKind::Plugin));
    if is_plugin(name) {
        let mut name = name.as_os_str().to_os_string();
        name.push(".xml");
        return name.into();
    }
    let stem = Path::new(name.file_stem().unwrap_or_default());
    match format == Format::Esp && is_plugin(stem) {
        true => stem.to_path_buf(),
        false => name.with_extension(format.kind().extension()),
    }
}

struct Converter<'a> {
    args: &'a Args,
    #[cfg(feature = "animation")]
    rigs: super::actor::rigs::Rigs<'a>,
    /// `None`: there is nothing to compile.
    #[cfg(feature = "papyrus")]
    compiler: Option<papyrus::Compiler>,
}

impl Converter<'_> {
    fn convert(&self, job: &Job) -> Result<Option<Skipped>> {
        let from = FileKind::of(&job.input)?;
        match (from, job.format) {
            #[cfg(feature = "esp")]
            (FileKind::Plugin, Format::Xml) => {
                plugin_to_xml(&job.input, &job.output).map(|()| None)
            }
            #[cfg(feature = "esp")]
            (FileKind::Xml, Format::Esp) => xml_to_plugin(&job.input, &job.output).map(|()| None),
            _ if cfg!(not(feature = "esp"))
                && (from == FileKind::Plugin || job.format == Format::Esp) =>
            {
                Err(Error::NoFeature("esp"))
            }
            (FileKind::Plugin, _) => Err(Error::other("a plugin can only become XML")),
            (_, Format::Esp) => Err(Error::other("only XML can become a plugin")),
            #[cfg(feature = "papyrus")]
            (FileKind::Psc, Format::Pex) => match &self.compiler {
                Some(compiler) => compiler.compile(&job.input, &job.output).map(|()| None),
                None => Ok(None),
            },
            #[cfg(feature = "papyrus")]
            (FileKind::Pex, Format::Psc) => {
                papyrus::decompile(&job.input, &job.output).map(|()| None)
            }
            #[cfg(not(feature = "papyrus"))]
            (FileKind::Psc | FileKind::Pex, _) | (_, Format::Psc | Format::Pex) => {
                Err(Error::NoFeature("papyrus"))
            }
            #[cfg(feature = "papyrus")]
            (FileKind::Psc, _) => Err(Error::other("a psc file can only become a pex file")),
            #[cfg(feature = "papyrus")]
            (FileKind::Pex, _) => Err(Error::other("a pex file can only become a psc file")),
            #[cfg(feature = "papyrus")]
            (_, Format::Psc | Format::Pex) => Err(Error::other(
                "only a psc file can become a pex file, and back",
            )),
            (FileKind::Archive, _) => Err(Error::other("use `hkxc bsa unpack` for archives")),
            (FileKind::Hkx | FileKind::Hkt | FileKind::Xml, format) => {
                files::with_document(&job.input, |document| match format.target() {
                    Some(target) => self.write(document, target, &job.output).map(|()| None),
                    #[cfg(feature = "animation")]
                    None => self.export(job, &document),
                    #[cfg(not(feature = "animation"))]
                    None => Err(Error::NoFeature("animation")),
                })
            }
            #[cfg(feature = "animation")]
            (FileKind::Kf | FileKind::Fbx | FileKind::Json, _) => self.import(job).map(|()| None),
            #[cfg(not(feature = "animation"))]
            (FileKind::Kf | FileKind::Fbx | FileKind::Json, _) => {
                Err(Error::NoFeature("animation"))
            }
        }
    }

    fn write(&self, mut document: Document<'_>, target: Target, output: &Path) -> Result<()> {
        if let Some(edition) = self.args.edition {
            let lost = document.convert_to(edition).map_err(Error::other)?;
            if !lost.is_empty() {
                let lost: Vec<_> = lost.iter().map(ToString::to_string).collect();
                anstream::eprintln!(
                    "warning: {}: {} has no place for {}",
                    output.display(),
                    edition.name,
                    lost.join(", ")
                );
            }
        }
        files::write(output, contents::write(document, target)?)
    }
}

#[cfg(feature = "esp")]
fn plugin_to_xml(input: &Path, output: &Path) -> Result<()> {
    let plugin = std::fs::read(input)?;
    // The XML can have more than a gigabyte, so it is not in memory.
    let mut file = files::with_directory(output, || std::fs::File::create(output))?;
    let result = esp::to_xml(&plugin, &mut file).map_err(Error::other);
    if result.is_err() {
        drop(file);
        let _ = std::fs::remove_file(output); // It is not complete.
    }
    result
}

#[cfg(feature = "esp")]
fn xml_to_plugin(input: &Path, output: &Path) -> Result<()> {
    let plugin = esp::from_xml(&files::read_text(input)?).map_err(Error::other)?;
    files::write(output, plugin)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TempDir;

    const HKX: &[u8] =
        include_bytes!("../../../../docs/handson_hex_dump/defaultmale/defaultmale_x86.hkx");
    const XML: &str =
        include_str!("../../../../docs/handson_hex_dump/defaultmale/defaultmale_x86.xml");

    #[test]
    fn a_folder_there_and_back() {
        let dir = TempDir::new("convert");
        let path = |path: &str| dir.0.join(path);
        files::write(&path("in/inner/male.hkx"), HKX).unwrap();
        files::write(&path("in/readme.txt"), "").unwrap();

        let args = |input, output, format| Args {
            inputs: vec![path(input)],
            output: Some(path(output)),
            format: Some(format),
            ..Args::default()
        };
        convert(&args("in", "xml", Format::Xml)).unwrap();
        let xml = files::read_text(&path("xml/inner/male.xml")).unwrap();
        assert_eq!(xml, XML.replace("\r\n", "\n"));

        convert(&args("xml", "hkx", Format::Win32)).unwrap();
        assert_eq!(std::fs::read(path("hkx/inner/male.hkx")).unwrap(), HKX);

        to_the_other_format(vec![path("xml/inner/male.xml")]).unwrap();
        assert!(path("xml/inner/male.hkx").exists());
        convert(&Args {
            inputs: vec![path("in/inner/male.hkx")],
            output: Some(path("x64.hkx")),
            ..Args::default()
        })
        .unwrap();
        assert!(std::fs::read(path("x64.hkx")).unwrap().len() > HKX.len());

        // Both would become `male.hkx`.
        let mut args = args("xml", "both", Format::Amd64);
        let error = convert(&args).unwrap_err().to_string();
        assert!(error.contains("--from"), "{error}");
        args.from = Some(FileKind::Xml);
        convert(&args).unwrap();
        args.format = None;
        let error = convert(&args).unwrap_err().to_string();
        assert!(error.contains("needs `-f`"), "{error}");
    }

    #[test]
    fn tag_files_there_and_back() {
        const TAG_FILE: &[u8] =
            include_bytes!("../../../../docs/handson_hex_dump/defaultmale/defaultmale.hkt");

        let dir = TempDir::new("convert_tag_files");
        let path = |path: &str| dir.0.join(path);
        files::write(&path("a.hkx"), HKX).unwrap();
        for (input, output, format) in [
            ("a.hkx", "b.hkt", None),
            ("b.hkt", "c.xml", Some(Format::TagXml)),
            ("c.xml", "d.hkt", Some(Format::TagFile)),
            ("d.hkt", "e.hkx", Some(Format::Win32)),
        ] {
            convert(&Args {
                inputs: vec![path(input)],
                output: Some(path(output)),
                format,
                ..Args::default()
            })
            .unwrap();
        }
        for file in ["b.hkt", "d.hkt"] {
            assert_eq!(std::fs::read(path(file)).unwrap(), TAG_FILE, "{file}");
        }
        assert_eq!(std::fs::read(path("e.hkx")).unwrap(), HKX);

        files::write(&path("bad.hkt"), HKX).unwrap();
        let error = to_the_other_format(vec![path("bad.hkt")]).unwrap_err();
        assert!(error.to_string().contains("not a tag file"), "{error}");

        #[cfg(feature = "hk2014")]
        {
            let error = convert(&Args {
                inputs: vec![path("a.hkx")],
                format: Some(Format::TagFile),
                edition: Some(parse_edition("2014").unwrap()),
                ..Args::default()
            });
            let error = error.unwrap_err().to_string();
            assert!(error.contains("only have the classes of hk2010"), "{error}");
        }
    }

    #[test]
    fn errors_have_the_path() {
        let dir = TempDir::new("convert_errors");
        files::write(&dir.0.join("bad.hkx"), "text").unwrap();
        files::write(&dir.0.join("good.hkx"), HKX).unwrap();
        let args = Args {
            inputs: vec![dir.0.clone()],
            format: Some(Format::Xml),
            ..Args::default()
        };
        let error = convert(&args).unwrap_err().to_string();
        assert!(error.starts_with("1 of 2 files failed:"), "{error}");
        assert!(error.contains("bad.hkx"), "{error}");
        assert!(dir.0.join("good.xml").exists());
    }

    #[test]
    fn names_of_plugins() {
        let name = |input: &str, format| output_name(Path::new(input), format);
        assert_eq!(name("a/B.esm", Format::Xml), Path::new("B.esm.xml"));
        assert_eq!(name("a/B.esm.xml", Format::Esp), Path::new("B.esm"));
        assert_eq!(name("a/B.xml", Format::Esp), Path::new("B.esp"));
        assert_eq!(name("a/b.c.hkx", Format::Fbx), Path::new("b.c.fbx"));
    }

    #[cfg(feature = "esp")]
    #[test]
    fn a_plugin_there_and_back() {
        let dir = TempDir::new("plugin");
        let path = dir.0.join("a.esl.xml");
        let xml = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<plugin>\n  <record type=\"TES4\" id=\"00000000\" version=\"44\">\n  </record>\n</plugin>\n";
        files::write(&path, xml).unwrap();
        to_the_other_format(vec![path.clone()]).unwrap();
        std::fs::remove_file(&path).unwrap();
        to_the_other_format(vec![dir.0.join("a.esl")]).unwrap();
        assert_eq!(files::read_text(&path).unwrap(), xml);
    }

    #[cfg(feature = "papyrus")]
    #[test]
    fn scripts_there_and_back() {
        const SOURCE: &str = "ScriptName Child extends Base Hidden\n\nInt Function Twice(Int x)\n  Return Add(x, x) ; a comment\nEndFunction\n";
        const BASE: &str =
            "ScriptName Base\n\nInt Function Add(Int a, Int b)\n  Return a + b\nEndFunction\n";
        let dir = TempDir::new("scripts");
        let path = |path: &str| dir.0.join(path);
        files::write(&path("src/Child.psc"), SOURCE).unwrap();
        files::write(&path("src/inner/Base.psc"), BASE).unwrap();
        files::write(
            &path("game/Scripts/Source/Form.psc"),
            "ScriptName Form Hidden\n",
        )
        .unwrap();
        files::write(&path("bad/Bad.psc"), "ScriptName Bad\n\nInt x = Missing\n").unwrap();

        let args = |input: &str, output: &str, format| Args {
            inputs: vec![path(input)],
            output: Some(path(output)),
            format: Some(format),
            data: Some(path("game")),
            ..Args::default()
        };
        convert(&args("src", "pex", Format::Pex)).unwrap();
        assert!(path("pex/inner/Base.pex").exists());

        // The other script is found next to it, and in the folder of `--import`.
        convert(&args("src/Child.psc", "one/Child.pex", Format::Pex)).unwrap();
        files::write(&path("alone/Child.psc"), SOURCE).unwrap();
        let mut alone = args("alone/Child.psc", "alone/Child.pex", Format::Pex);
        let error = convert(&alone).unwrap_err().to_string();
        assert!(error.contains("unknown script `Base`"), "{error}");
        alone.papyrus.import = vec![path("src/inner")];
        convert(&alone).unwrap();
        alone.data = Some(path("no game"));
        let error = convert(&alone).unwrap_err().to_string();
        assert!(error.contains("sources of the game"), "{error}");

        convert(&args("pex", "back", Format::Psc)).unwrap();
        let back = files::read_text(&path("back/Child.psc")).unwrap();
        assert!(back.contains("Child extends Base Hidden"), "{back}");
        assert!(back.contains("Return Add(x, x)"), "{back}");

        let error = convert(&args("bad/Bad.psc", "Bad.pex", Format::Pex)).unwrap_err();
        assert!(error.to_string().contains("Bad.psc(3,"), "{error}");
        assert!(!path("Bad.pex").exists());
        assert!(convert(&args("src/Child.psc", "a.xml", Format::Xml)).is_err());
    }

    #[test]
    fn editions() {
        assert_eq!(parse_edition("2010").unwrap().name, "hk2010");
        assert!(parse_edition("0").unwrap_err().contains("2010"));
    }

    #[cfg(feature = "animation")]
    #[test]
    fn animations_of_all_formats() {
        use rig::{Animation, Annotation, Bone, Skeleton, Transform};

        let dir = TempDir::new("animations");
        let path = |path: &str| dir.0.join(path);
        let skeleton = Skeleton {
            bones: ["Root", "Head"]
                .into_iter()
                .enumerate()
                .map(|(index, name)| Bone {
                    name: name.to_owned(),
                    parent: index.checked_sub(1),
                    rest: Transform::IDENTITY,
                })
                .collect(),
        };
        let xml = r##"<hkobject name="#1" class="hkaSkeleton">
            <hkparam name="parentIndices" numelements="2">-1 0</hkparam>
            <hkparam name="bones" numelements="2">
                <hkobject><hkparam name="name">Root</hkparam></hkobject>
                <hkobject><hkparam name="name">Head</hkparam></hkobject>
            </hkparam>
            <hkparam name="referencePose" numelements="2">
                (0 0 0)(0 0 0 1)(1 1 1) (0 0 0)(0 0 0 1)(1 1 1)
            </hkparam>
        </hkobject>"##;
        files::write(&path("cow/character assets/skeleton.xml"), xml).unwrap();

        let key = |x| Transform {
            position: [x, 0.0, 0.0],
            ..Transform::IDENTITY
        };
        let keys = [0.0, 1.0, 2.0, 0.0, 5.0, 0.0].map(key).to_vec();
        let annotation = Annotation {
            time: 0.0,
            text: "HitFrame".to_owned(),
            track: 0,
        };
        let animation = Animation::new(2.0 / 30.0, 3, keys, vec![annotation]).unwrap();
        let document = crate::animation::to_document(&animation, &skeleton).unwrap();
        let hkx = contents::write(document, Target::Hkx(PointerSize::Eight)).unwrap();
        files::write(&path("cow/animations/idle.hkx"), hkx).unwrap();

        // hkx -> fbx -> kf -> json -> hkx. The skeleton is the one of the folder.
        let mut last = "cow/animations/idle.hkx".to_owned();
        for (step, format) in [
            Format::FbxText,
            Format::Fbx,
            Format::Kf,
            Format::Json,
            Format::Xml,
        ]
        .into_iter()
        .enumerate()
        {
            let next = format!("cow/{step}/idle.{}", format.kind().extension());
            let args = Args {
                inputs: vec![path(&last)],
                output: Some(path(&next)),
                format: Some(format),
                ..Args::default()
            };
            convert(&args).unwrap();
            last = next;
        }
        files::with_document(&path(&last), |document| {
            let read = rig_hkx::read_animations(&document, &skeleton).unwrap();
            let [read] = read.as_slice() else { panic!() };
            assert_eq!(read.annotations, animation.annotations);
            for (a, b) in read.tracks().flatten().zip(animation.tracks().flatten()) {
                assert!((a.position[0] - b.position[0]).abs() < 1.0e-3);
            }
            Ok(())
        })
        .unwrap();
    }
}
