//! Reads files, writes them again, and compares.
//!
//! XML cannot hold everything (see [`Precision::Xml`]), so hkx -> XML -> hkx has other bytes. Checks for XML:
//!
//! 1. `xml_fixed_point`: the document of the XML gives the same XML. Finds what is written, but not read.
//! 2. `xml_semantic`: the document of the XML is the one of the hkx. Finds what is not written.
//! 3. `xml_to_bytes`: the document of the XML is the same after it was hkx again.
use super::{
    color::{SUCCESS, is_color_enabled},
    diff,
};
use crate::{
    error::{Error, Result},
    files::{self, FileKind},
    hexdump, progress,
};
use hkx::{
    Document, Header, IdMaps,
    compare::{Precision, compare},
};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// Command examples.
pub fn examples() -> String {
    use super::color::{Example, examples};
    examples(
        Some(
            "If a file is not the same:
    - dir: shows the paths of all of them
    - file: also shows the diff",
        ),
        &[
            Example::new(
                "Test the reproducibility of hkx",
                "hkxc verify ./defaultmale.hkx",
            ),
            Example::new(
                "Test the reproducibility of hkx files",
                r#"hkxc verify ./input"#,
            ),
            Example::new(
                "Test hkx -> XML -> hkx round trip & write a report to compare with the previous run",
                "hkxc verify ./input --mode xml --report ./test_results/xml.tsv",
            ),
        ],
    )
}

#[derive(Debug, clap::Args)]
#[clap(arg_required_else_help = true, after_long_help = examples())]
pub(crate) struct Args {
    /// hkx file path or dir for which you want to verify reproducibility.
    pub path: PathBuf,
    /// Verification mode.
    #[clap(long, value_enum, default_value_t = Mode::Bytes)]
    pub mode: Mode,
    /// (dir only) Write `OK|NG<TAB>relative path[<TAB>error kind]` lines sorted by path.
    #[clap(long)]
    pub report: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Mode {
    /// hkx -> hkx must be the same bytes.
    Bytes,
    /// hkx -> XML -> hkx must have the same values, as far as XML can hold them.
    Xml,
}

pub fn verify(args: &Args) -> Result<()> {
    let path = args.path.as_path();
    let with_path = |error: Error| error.with_path(path);
    let paths = files::find(path, |kind| kind == FileKind::Hkx);
    let paths = paths.map_err(|error| with_path(error.into()))?;
    if !path.is_dir() {
        let has_color = is_color_enabled(&io::stderr()); // The difference is in the error.
        verify_file(path, args.mode, Some(has_color)).map_err(with_path)?;
        anstream::println!(
            "{SUCCESS}The file is the same: {}{SUCCESS:#}",
            path.display()
        );
        return Ok(());
    }
    if paths.is_empty() {
        println!("There are no hkx files in the directory.");
        return Ok(());
    }
    let verify = |path: &Path| verify_file(path, args.mode, None);
    let results = progress::for_each(&paths, |path| verify(path));
    if let Some(report) = &args.report {
        files::write(report, report_text(path, &paths, &results))?;
    }
    progress::failures(paths.iter().map(PathBuf::as_path), results)
}

/// `diff`: whether the diff has color. `None`: there is no diff, because it is long.
fn verify_file(path: &Path, mode: Mode, diff: Option<bool>) -> Result<()> {
    let bytes = fs::read(path)?;
    let (document, header) = read(&bytes)?;
    match mode {
        Mode::Bytes => {
            let again = write(&document, &header)?;
            match (again == bytes, diff) {
                (true, _) => Ok(()),
                (false, None) => Err(Error::BytesDiffer {
                    diff: String::new(),
                }),
                (false, Some(has_color)) => {
                    let (old, new) = (hexdump::from_bytes(&bytes), hexdump::from_bytes(&again));
                    let diff = diff::show(&old, &new, has_color);
                    Err(Error::BytesDiffer { diff })
                }
            }
        }
        Mode::Xml => verify_xml(document, &header, diff.unwrap_or_default()),
    }
}

fn verify_xml(mut document: Document<'_>, header: &Header, has_color: bool) -> Result<()> {
    document.sort_for_xml();
    let xml = to_xml(&document)?;
    let mut of_xml = match hkx::from_xml(&xml) {
        Ok(of_xml) => of_xml,
        Err(error) => return Err(Error::ReadXml(error)),
    };
    of_xml.sort_for_xml();
    let again = to_xml(&of_xml)?;
    if xml != again {
        return Err(Error::XmlDiffers {
            check: "xml_fixed_point",
            detail: diff::show(&xml, &again, has_color),
        });
    }
    same("xml_semantic", &document, &of_xml, Precision::Xml)?;

    of_xml.sort_for_bytes();
    let bytes = write(&of_xml, header)?;
    same("xml_to_bytes", &of_xml, &read(&bytes)?.0, Precision::Exact)
}

fn same(
    check: &'static str,
    left: &Document<'_>,
    right: &Document<'_>,
    precision: Precision,
) -> Result<()> {
    match compare(left, right, precision) {
        None => Ok(()),
        Some(difference) => Err(Error::XmlDiffers {
            check,
            detail: difference.to_string(),
        }),
    }
}

fn read(bytes: &[u8]) -> Result<(Document<'_>, Header)> {
    hkx::from_bytes_with_header(bytes).map_err(Error::ReadHkx)
}

fn write(document: &Document<'_>, header: &Header) -> Result<Vec<u8>> {
    hkx::to_bytes(document, header, &IdMaps::default()).map_err(Error::WriteHkx)
}

fn to_xml(document: &Document<'_>) -> Result<String> {
    hkx::to_xml(document).map_err(Error::WriteXml)
}

/// One line for each file, to compare it with an older report.
fn report_text(dir: &Path, paths: &[PathBuf], results: &[Result<()>]) -> String {
    let lines: Vec<_> = paths
        .iter()
        .zip(results)
        .map(|(path, result)| {
            let path = path.strip_prefix(dir).unwrap_or(path);
            let path = path.to_string_lossy().replace('\\', "/");
            match result {
                Ok(()) => format!("OK\t{path}\n"),
                Err(error) => format!("NG\t{path}\t{}\n", error_kind(error)),
            }
        })
        .collect();
    lines.concat()
}

const fn error_kind(error: &Error) -> &'static str {
    match error {
        Error::BytesDiffer { .. } => "bytes_mismatch",
        Error::XmlDiffers { check, .. } => check,
        Error::ReadHkx(_) => "hkx_de",
        Error::WriteHkx(_) => "hkx_ser",
        Error::ReadXml(_) => "xml_de",
        Error::WriteXml(_) => "xml_ser",
        Error::Io(_) => "io",
        _ => "other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TempDir;

    const HKX: &[u8] =
        include_bytes!("../../../../docs/handson_hex_dump/defaultmale/defaultmale_x86.hkx");

    #[test]
    fn a_report_has_all_files() {
        let dir = TempDir::new("verify");
        let mut broken = HKX.to_vec();
        broken.push(0);
        files::write(&dir.0.join("inner/a.hkx"), HKX).unwrap();
        files::write(&dir.0.join("b.hkx"), broken).unwrap();
        files::write(&dir.0.join("c.hkx"), "text").unwrap();

        let report = dir.0.join("report.tsv");
        for (mode, expected) in [
            (
                Mode::Bytes,
                "NG\tb.hkx\tbytes_mismatch\nNG\tc.hkx\thkx_de\nOK\tinner/a.hkx\n",
            ),
            (Mode::Xml, "OK\tb.hkx\nNG\tc.hkx\thkx_de\nOK\tinner/a.hkx\n"),
        ] {
            let args = Args {
                path: dir.0.clone(),
                mode,
                report: Some(report.clone()),
            };
            assert!(verify(&args).is_err());
            assert_eq!(files::read_text(&report).unwrap(), expected);
        }
    }
}
