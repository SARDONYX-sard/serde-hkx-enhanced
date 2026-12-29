//! The commands of hkxcmd with the same options, for tools that call it.
//!
//! What is different on purpose:
//! - The exit code is 1 if a file fails.
//! - Without `-v`, the format is the one of the output's name. hkxcmd writes XML to `.hkx` files.
//! - All files of a directory get a name in the same way. hkxcmd gives those in the directory itself another
//!   one than those in the directories below.
#[cfg(feature = "animation")]
mod animation;
mod options;
mod usage;

use hkx::{Document, Object, Value, schema::PointerSize};
use hkxc_common::{
    contents::{self, Target},
    error::Result,
    files,
};
use options::{Format, Options};
use std::{
    io,
    path::{Path, PathBuf},
    process::ExitCode,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Command {
    Convert,
    DumpList,
    ConvertKf,
    ExportKf,
    Retarget,
}

impl Command {
    const fn usage(self) -> &'static str {
        match self {
            Self::Convert => usage::CONVERT,
            Self::DumpList => usage::DUMP_LIST,
            Self::ConvertKf => usage::CONVERT_KF,
            Self::ExportKf => usage::EXPORT_KF,
            Self::Retarget => usage::RETARGET,
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            if !message.is_empty() {
                eprintln!("{message}");
            }
            ExitCode::FAILURE
        }
    }
}

/// The error is a message for the user. Empty: it was shown before.
fn run(args: &[String]) -> Result<(), String> {
    let (command, args) = match args {
        [help, command, ..] if help.eq_ignore_ascii_case("help") => (command.as_str(), &[][..]),
        [command, args @ ..] => (command.as_str(), args),
        [] => ("help", &[][..]),
    };
    let command = match command.to_ascii_lowercase().as_str() {
        "convert" => Command::Convert,
        "dumplist" => Command::DumpList,
        "convertkf" => Command::ConvertKf,
        "exportkf" => Command::ExportKf,
        "retarget" => Command::Retarget,
        "about" => {
            print!("{}", usage::ABOUT);
            return Ok(());
        }
        "help" => {
            print!("{}", usage::COMMANDS);
            return Ok(());
        }
        _ => {
            print!("{}", usage::COMMANDS);
            return Err(format!("Unknown command '{command}'"));
        }
    };
    let options = Options::parse(command, args)?;
    let needs_skeleton = !matches!(command, Command::Convert | Command::DumpList);
    let Some(paths) = Paths::new(&options, needs_skeleton) else {
        print!("{}", command.usage());
        return Err(String::new());
    };
    let extension = match command {
        Command::ConvertKf => "kf",
        _ => "hkx",
    };
    let (dir, mut inputs) = find(&paths.input, extension).map_err(|error| error.to_string())?;
    if options.is_flat {
        inputs.retain(|input| input.parent() == Some(&dir));
    }
    if inputs.is_empty() {
        return Err(format!("No files found in '{}'", paths.input.display()));
    }
    let mut has_failed = false;
    for input in &inputs {
        let inner = input.strip_prefix(&dir).unwrap_or(input);
        println!("Converting '{}' ...", Path::new(".").join(inner).display());
        let result = match command {
            Command::Convert => convert(&options, &paths, input, inner),
            Command::DumpList => dump_list(&paths, input, inner),
            #[cfg(feature = "animation")]
            _ => animation::run(command, &options, &paths, input, inner),
            #[cfg(not(feature = "animation"))]
            _ => Err(hkxc_common::error::Error::NoFeature("animation")),
        };
        if let Err(error) = result {
            eprintln!("File is not loadable: '{}'\n{error}", input.display());
            has_failed = true;
        }
    }
    match has_failed {
        true => Err(String::new()),
        false => Ok(()),
    }
}

/// The paths of a command
struct Paths {
    /// Only for animations. `None`: the one near each file
    #[cfg_attr(not(feature = "animation"), expect(dead_code))]
    skeleton: Option<PathBuf>,
    input: PathBuf,
    output: Option<PathBuf>,
}

impl Paths {
    /// `None`: there is no input.
    fn new(options: &Options, needs_skeleton: bool) -> Option<Self> {
        let mut paths = options.paths.iter().cloned();
        // A folder alone has the skeletons in it.
        let is_folder = matches!(options.paths.as_slice(), [path] if path.is_dir());
        let skeleton = match needs_skeleton && !is_folder {
            true => Some(paths.next()?),
            false => None,
        };
        let input = options.input.clone().or_else(|| paths.next())?;
        let output = options.output.clone().or_else(|| paths.next());
        for path in paths {
            eprintln!("Unknown argument specified '{}'", path.display());
        }
        Some(Self {
            skeleton,
            input,
            output,
        })
    }
}

/// The files of a path, a directory (`*.<extension>`), or a pattern like `dir/*.xml`, and the directory they are in.
fn find(input: &Path, extension: &str) -> io::Result<(PathBuf, Vec<PathBuf>)> {
    if input.is_file() {
        let dir = input.parent().unwrap_or_else(|| Path::new(""));
        return Ok((dir.to_path_buf(), vec![input.to_path_buf()]));
    }
    let (dir, pattern) = match input.is_dir() {
        true => (input, format!("*.{extension}")),
        false => match (input.parent(), input.file_name()) {
            (Some(dir), Some(pattern)) => (dir, pattern.to_string_lossy().into_owned()),
            _ => return Ok((PathBuf::new(), Vec::new())),
        },
    };
    let dir = match dir.as_os_str().is_empty() {
        true => Path::new("."),
        false => dir,
    };
    if !dir.is_dir() || !pattern.contains(['*', '?']) {
        return Ok((PathBuf::new(), Vec::new()));
    }
    let mut found = files::find(dir, |_| true)?;
    found.retain(|path| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        matches(pattern.as_bytes(), name.as_bytes())
    });
    Ok((dir.to_path_buf(), found))
}

/// `*`: any text, `?`: any character
fn matches(pattern: &[u8], name: &[u8]) -> bool {
    match (pattern, name) {
        ([], []) => true,
        ([b'*', rest @ ..], _) => {
            (0..=name.len()).any(|skip| name.get(skip..).is_some_and(|name| matches(rest, name)))
        }
        ([b'?', pattern @ ..], [_, name @ ..]) => matches(pattern, name),
        ([a, pattern @ ..], [b, name @ ..]) => a.eq_ignore_ascii_case(b) && matches(pattern, name),
        _ => false,
    }
}

/// - no output: `x-out.hkx` next to the input
/// - an output with an extension: that file
/// - other outputs: a directory
fn output(paths: &Paths, input: &Path, inner: &Path, extension: &str) -> PathBuf {
    match &paths.output {
        None => {
            let stem = input.file_stem().unwrap_or_default().to_string_lossy();
            input.with_file_name(format!("{stem}-out.{extension}"))
        }
        Some(output) if output.is_dir() || output.extension().is_none() => {
            output.join(inner).with_extension(extension)
        }
        Some(output) => output.clone(),
    }
}

fn convert(options: &Options, paths: &Paths, input: &Path, inner: &Path) -> Result<()> {
    let (target, extension) = target(options, paths.output.as_deref());
    let contents = files::with_document(input, |document| contents::write(document, target))?;
    files::write(&output(paths, input, inner, extension), contents)
}

/// What to write, and the extension of the file.
fn target(options: &Options, output: Option<&Path>) -> (Target, &'static str) {
    let has_name = |extension: &str| {
        let name = output.and_then(Path::extension);
        name.is_some_and(|name| name.eq_ignore_ascii_case(extension))
    };
    let format = match options.format {
        Some(format) => format,
        None if has_name("xml") => Format::Xml,
        None if has_name("hkt") => Format::TagFile,
        None => Format::Win32,
    };
    let with_ignored = options.with_ignored;
    match format {
        Format::Win32 => (Target::Hkx(PointerSize::Four), "hkx"),
        Format::Amd64 => (Target::Hkx(PointerSize::Eight), "hkx"),
        Format::Xml => (Target::Xml { with_ignored }, "xml"),
        Format::TagFile => (Target::TagFile { with_ignored }, "hkt"),
        Format::TagXml => (Target::TagXml { with_ignored }, "xml"),
    }
}

/// Writes the names of the bones, one in each line.
fn dump_list(paths: &Paths, input: &Path, inner: &Path) -> Result<()> {
    let list = files::with_document(input, |document| Ok(bones(&document)))?;
    match list {
        Some(list) => files::write(&output(paths, input, inner, "txt"), list),
        None => Err(io::Error::other("the file has no hkaSkeleton").into()),
    }
}

fn bones(document: &Document<'_>) -> Option<String> {
    fn name<'d>(value: Option<&'d Value<'_>>) -> &'d str {
        match value {
            Some(Value::String(Some(name))) => name,
            _ => "",
        }
    }

    let (_, skeleton): (_, &Object<'_>) = document
        .objects()
        .find(|(_, object)| object.class.name == "hkaSkeleton")?;
    let (_, field) = skeleton.class.field("bones")?;
    let (name_index, _) = field.class?.field("name")?;
    let Some(Value::Array(bones)) = skeleton.get("bones") else {
        return None;
    };
    let mut list = String::new();
    for bone in bones {
        if let Value::Struct(fields) = bone {
            list.push_str(name(fields.get(name_index)));
            list.push_str("\r\n");
        }
    }
    println!(
        "Exporting skeleton '{}' with {} bones",
        name(skeleton.get("name")),
        bones.len()
    );
    Some(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns() {
        for (pattern, name, expected) in [
            ("*.hkx", "a.HKX", true),
            ("*.hkx", "a.hkx.bak", false),
            ("a?.*", "ab.xml", true),
            ("a?.*", "a.xml", false),
        ] {
            assert_eq!(
                matches(pattern.as_bytes(), name.as_bytes()),
                expected,
                "{pattern} {name}"
            );
        }
    }

    #[test]
    fn output_paths() {
        let path = |output: Option<&str>| {
            let paths = Paths {
                skeleton: None,
                input: "in".into(),
                output: output.map(PathBuf::from),
            };
            output_text(&super::output(
                &paths,
                Path::new("in/sub/x.hkx"),
                Path::new("sub/x.hkx"),
                "xml",
            ))
        };
        assert_eq!(path(None), "in/sub/x-out.xml");
        assert_eq!(path(Some("b.xml")), "b.xml");
        assert_eq!(path(Some("missing_dir")), "missing_dir/sub/x.xml");
    }

    #[test]
    fn formats() {
        for (format, output, extension) in [
            (None, None, "hkx"),
            (None, Some("a.XML"), "xml"),
            (None, Some("a.hkt"), "hkt"),
            (Some(Format::TagFile), Some("dir"), "hkt"),
            (Some(Format::TagXml), None, "xml"),
        ] {
            let options = Options {
                format,
                ..Options::default()
            };
            assert_eq!(target(&options, output.map(Path::new)).1, extension);
        }
    }

    fn output_text(path: &Path) -> String {
        path.to_string_lossy().replace('\\', "/")
    }
}
