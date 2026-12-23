//! Generates files from the class json files in `assets/classes` (see `docs/specification/class_json.md`):
//! - the class tables of `hkx_schema`
//! - the inheritance tree in `docs`
mod classes;
mod tables;

use classes::Classes;
use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> Result<()> {
    for (path, text) in generate()? {
        std::fs::write(path, text)?;
    }
    Ok(())
}

/// Directory of the json files, name of the module, name of the inheritance tree
const VERSIONS: [(&str, &str, &str); 2] = [
    ("skyrim", "hk2010", "hk_2010_2_0_r1"),
    ("fallout4", "hk2014", "hk_2014_1_0_r1"),
];

/// Paths and texts
fn generate() -> Result<Vec<(PathBuf, String)>> {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for (json, module, tree) in VERSIONS {
        let json = repository.join("assets/classes").join(json);
        // They are not in the repository.
        if !json.is_dir() {
            println!("skipped {module}: there is no {}", json.display());
            continue;
        }
        let classes = classes::read(&json)?;
        files.push((
            repository.join(format!("crates/hkx_schema/src/{module}.rs")),
            tables::generate(&classes)?,
        ));
        files.push((
            repository.join(format!("docs/specification/inheritance_tree/{tree}.md")),
            inheritance_tree(&classes),
        ));
    }
    Ok(files)
}

fn inheritance_tree(classes: &Classes) -> String {
    let mut out = String::from(
        "# Inheritance tree for havok classes\n\n\
         This file was automatically created from json by `crates/hkx_schema_gen`.\n\n\
         ```mermaid\nflowchart LR\n",
    );
    for class in classes.values() {
        // Writing to a `String` cannot fail.
        let _ = match &class.parent {
            Some(parent) => writeln!(out, "    {} --> {parent}", class.name),
            None => writeln!(out, "    {}", class.name),
        };
    }
    out.push_str("```\n");
    out
}

#[test]
fn generated_files_are_current() -> Result<()> {
    for (path, text) in generate()? {
        let current = std::fs::read_to_string(&path)?.replace("\r\n", "\n");
        assert!(
            current == text,
            "{} is old: cargo run -p hkx_schema_gen",
            path.display()
        );
    }
    Ok(())
}
