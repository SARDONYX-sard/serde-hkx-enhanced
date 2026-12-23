//! Adds the icon and the version to the exe files.
use std::{env, error::Error};

const ICON: &str = "assets/icon.ico";
const MANIFEST: &str = "assets/manifest.xml";

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo::rerun-if-changed={ICON}");
    println!("cargo::rerun-if-changed={MANIFEST}");

    let is_windows = env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows");
    // The resource compiler is slow, so only releases have them.
    let is_release = env::var("PROFILE").is_ok_and(|profile| profile == "release");
    if !is_windows || !is_release {
        return Ok(());
    }

    winresource::WindowsResource::new()
        .set("ProductName", env!("CARGO_PKG_NAME"))
        .set("CompanyName", env!("CARGO_PKG_AUTHORS"))
        .set("FileDescription", env!("CARGO_PKG_DESCRIPTION"))
        .set("LegalCopyright", env!("CARGO_PKG_AUTHORS"))
        .set_icon(ICON)
        .set_language(0x0409)
        .set_manifest_file(MANIFEST)
        .compile()?;
    Ok(())
}
