//! Finds the installed game.
use std::{env, fs, path::PathBuf, process::Command};

/// The `Data` folder of Skyrim SE, or of LE.
pub(crate) fn data_folder() -> Option<PathBuf> {
    const GAMES: [&str; 2] = ["Skyrim Special Edition", "Skyrim"];
    let mut folders = Vec::new();
    for game in GAMES {
        let key = format!(r"HKLM\SOFTWARE\WOW6432Node\Bethesda Softworks\{game}");
        folders.extend(registry(&key, "installed path").map(PathBuf::from));
    }

    let steam = match registry(r"HKCU\Software\Valve\Steam", "SteamPath") {
        Some(steam) => PathBuf::from(steam),
        None => env::home_dir()?.join(".steam/steam"),
    };
    let list = fs::read_to_string(steam.join("steamapps/libraryfolders.vdf"));
    let libraries = list.unwrap_or_default();
    // e.g. `"path"		"D:\\STEAM"`
    let libraries = libraries.lines().filter_map(|line| {
        let path = line
            .trim()
            .strip_prefix("\"path\"")?
            .trim()
            .trim_matches('"');
        Some(PathBuf::from(path.replace(r"\\", r"\")))
    });
    for library in std::iter::once(steam).chain(libraries) {
        folders.extend(GAMES.map(|game| library.join("steamapps/common").join(game)));
    }
    let mut data = folders.into_iter().map(|folder| folder.join("Data"));
    data.find(|folder| folder.is_dir())
}

/// A text in the registry of Windows.
fn registry(key: &str, name: &str) -> Option<String> {
    if !cfg!(windows) {
        return None;
    }
    let output = Command::new("reg")
        .args(["query", key, "/v", name])
        .output();
    let text = String::from_utf8_lossy(&output.ok()?.stdout).into_owned();
    let (_, value) = text.split_once("REG_SZ")?;
    Some(value.lines().next()?.trim().to_owned())
}
