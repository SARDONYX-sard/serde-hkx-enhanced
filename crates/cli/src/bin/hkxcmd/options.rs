//! Arguments of the commands. `clap` cannot read `-v:XML`.
use crate::Command;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Win32,
    Amd64,
    Xml,
    TagFile,
    TagXml,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// Without a switch, in their order
    pub paths: Vec<PathBuf>,
    /// `-i`
    pub input: Option<PathBuf>,
    /// `-o`
    pub output: Option<PathBuf>,
    /// `None`: by the extension of the output
    pub format: Option<Format>,
    pub with_ignored: bool,
    /// `-n`: not the files in sub folders
    pub is_flat: bool,
    /// `-a`
    pub is_additive: bool,
}

impl Options {
    /// Reads the arguments after the command.
    ///
    /// # Errors
    /// A format, flag or version is unknown.
    pub fn parse(command: Command, args: &[String]) -> Result<Self, String> {
        let mut options = Self::default();
        let has_kf = matches!(command, Command::ConvertKf | Command::ExportKf);
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let Some(switch) = arg.strip_prefix('-') else {
                options.paths.push(PathBuf::from(arg));
                continue;
            };
            // `-v:XML` or `-v XML`
            let (name, value) = match switch.split_once(':') {
                Some((name, value)) => (name, Some(value)),
                None => (switch, None),
            };
            let name = name.to_ascii_lowercase();
            match name.as_str() {
                "n" if has_kf => {
                    options.is_flat = true;
                    continue;
                }
                "a" if command == Command::ConvertKf => {
                    options.is_additive = true;
                    continue;
                }
                // The level of the messages
                "d" => continue,
                "i" | "o" | "v" | "f" => {}
                "u" | "u2" if command == Command::ExportKf => {}
                _ => {
                    eprintln!("Unknown argument specified '{arg}'");
                    continue;
                }
            }
            let Some(value) = value.or_else(|| args.next().map(String::as_str)) else {
                return Err(format!("'{arg}' needs a value"));
            };
            match (name.as_str(), command) {
                ("i", _) => options.input = Some(PathBuf::from(value)),
                ("o", _) => options.output = Some(PathBuf::from(value)),
                ("v" | "u" | "u2", Command::ExportKf) => {
                    if !["20.2.0.7", "12", "83"].contains(&value) {
                        return Err("only the version of Skyrim is supported: \
                             -v 20.2.0.7 -u 12 -u2 83"
                            .to_owned());
                    }
                }
                ("v", _) => options.format = Some(parse_format(value)?),
                _ => options.with_ignored = has_ignored(value)?,
            }
        }
        Ok(options)
    }
}

fn parse_format(text: &str) -> Result<Format, String> {
    Ok(match text.to_ascii_uppercase().as_str() {
        "WIN32" => Format::Win32,
        "AMD64" => Format::Amd64,
        "XML" => Format::Xml,
        "TAGFILE" => Format::TagFile,
        "TAGXML" => Format::TagXml,
        _ => return Err(format!("unknown format '{text}'")),
    })
}

/// Is `SAVE_SERIALIZE_IGNORED_MEMBERS` one of the flags?
fn has_ignored(flags: &str) -> Result<bool, String> {
    let mut with_ignored = false;
    for flag in flags.split('|') {
        match flag.trim().to_ascii_uppercase().as_str() {
            "SAVE_SERIALIZE_IGNORED_MEMBERS" => with_ignored = true,
            "SAVE_DEFAULT"
            | "SAVE_TEXT_FORMAT"
            | "SAVE_WRITE_ATTRIBUTES"
            | "SAVE_CONCISE"
            | "SAVE_TEXT_NUMBERS" => {}
            _ => return Err(format!("unknown flag '{flag}'")),
        }
    }
    Ok(with_ignored)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(command: Command, line: &str) -> Result<Options, String> {
        let args: Vec<_> = line.split_whitespace().map(ToOwned::to_owned).collect();
        Options::parse(command, &args)
    }

    #[test]
    fn all_ways_to_write_the_same() {
        let expected = Options {
            paths: vec!["a.hkx".into(), "b.xml".into()],
            format: Some(Format::Xml),
            with_ignored: true,
            ..Options::default()
        };
        for line in [
            "-v:XML -f SAVE_TEXT_FORMAT|SAVE_SERIALIZE_IGNORED_MEMBERS a.hkx b.xml",
            "a.hkx b.xml -v xml -f:SAVE_SERIALIZE_IGNORED_MEMBERS",
            "-zz a.hkx -V:Xml b.xml -d:INFO -F SAVE_SERIALIZE_IGNORED_MEMBERS",
        ] {
            assert_eq!(
                parse(Command::Convert, line).as_ref(),
                Ok(&expected),
                "{line}"
            );
        }
        let options = parse(Command::Convert, "-i a -O b").unwrap();
        assert_eq!(options.input.unwrap(), PathBuf::from("a"));
        assert_eq!(options.output.unwrap(), PathBuf::from("b"));
    }

    #[test]
    fn switches_of_kf_commands() {
        let options = parse(Command::ConvertKf, "-a -n -v:AMD64 s.hkx a.kf").unwrap();
        assert!(options.is_additive && options.is_flat);
        assert_eq!(options.format, Some(Format::Amd64));
        let options = parse(Command::ExportKf, "-v 20.2.0.7 -u 12 -u2 83 s.hkx a.hkx").unwrap();
        assert_eq!((options.format, options.paths.len()), (None, 2));
        assert!(parse(Command::ExportKf, "-v 20.0.0.5").is_err());
    }

    #[test]
    fn formats_of_tag_files() {
        let format = |line| parse(Command::Convert, line).unwrap().format;
        assert_eq!(format("a.hkx -v:TAGFILE"), Some(Format::TagFile));
        assert_eq!(format("a.hkx -v TagXml"), Some(Format::TagXml));
    }

    #[test]
    fn wrong_arguments() {
        let error = |line| parse(Command::Convert, line).unwrap_err();
        assert_eq!(error("a.hkx -v"), "'-v' needs a value");
        assert_eq!(error("a.hkx -v:XM"), "unknown format 'XM'");
        assert_eq!(error("a.hkx -f SAVE"), "unknown flag 'SAVE'");
    }
}
