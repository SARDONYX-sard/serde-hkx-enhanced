#![allow(clippy::unwrap_used, clippy::panic, reason = "This is a test")]
use bsa::{Archive, DataDir, ErrorKind, Format, PackFile, files_in, pack};
use std::{borrow::Cow, fs, path::PathBuf};

/// Removed at the end
struct TestDir(PathBuf);

impl TestDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("bsa_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn write(&self, name: &str, content: &[u8]) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn sample(name: &str) -> (TestDir, Vec<PackFile>) {
    let dir = TestDir::new(name);
    dir.write("src/Meshes/A/b.NIF", "mesh ".repeat(100).as_bytes());
    dir.write("src/sound/fx/x.wav", "wave".repeat(50).as_bytes());
    dir.write("src/textures/empty.dds", b"");
    dir.write("src/small.txt", b"!");
    let files = files_in(&dir.0.join("src")).unwrap();
    (dir, files)
}

#[test]
fn all_formats() {
    for (format, extension) in [
        (Format::SkyrimLe, "bsa"),
        (Format::SkyrimSe, "bsa"),
        (Format::Fallout4, "ba2"),
    ] {
        for is_compressed in [true, false] {
            let (dir, files) = sample(&format!("{format:?}{is_compressed}"));
            let path = dir.0.join("out").with_extension(extension);
            let mut done = Vec::new();
            pack(&files, &path, format, is_compressed, |index| {
                done.push(index);
            })
            .unwrap();
            done.sort_unstable();
            assert_eq!(done, [0, 1, 2, 3]);

            let archive = Archive::open(&path).unwrap();
            let names: Vec<_> = archive.files().map(|(name, _)| name).collect();
            assert_eq!(
                names,
                [
                    "meshes/a/b.nif",
                    "small.txt",
                    "sound/fx/x.wav",
                    "textures/empty.dds"
                ]
            );
            let (_, size) = archive.files().next().unwrap();
            assert_eq!(size < 500, is_compressed);
            for file in &files {
                let content = archive.read(&file.name.to_uppercase()).unwrap().unwrap();
                assert_eq!(content, fs::read(&file.path).unwrap());
                assert!(is_compressed || matches!(content, Cow::Borrowed(_)));
            }
            assert!(archive.read("missing.txt").unwrap().is_none());
            assert!(!dir.0.join(format!("out.{extension}.tmp")).exists());
        }
    }
}

#[test]
fn folders_before_archives() {
    let (dir, files) = sample("data_dir");
    let data = dir.0.join("Data");
    dir.write("Data/meshes/a/b.nif", b"loose");
    dir.write("Data/meshes/c.nif", b"");
    dir.write("mod/meshes/a/b.nif", b"mod");
    pack(
        &files,
        &data.join("Skyrim - Meshes.bsa"),
        Format::SkyrimSe,
        true,
        |_| {},
    )
    .unwrap();

    let read = |data: &DataDir, name| data.read(name).unwrap().unwrap().into_owned();
    let data = DataDir::open(data).unwrap();
    assert_eq!(read(&data, "meshes/a/b.nif"), b"loose");
    assert_eq!(read(&data, "small.txt"), b"!");
    assert!(data.read("meshes").is_err() || data.read("meshes").unwrap().is_none());
    assert!(
        data.files_in("Meshes/")
            .iter()
            .eq(["meshes/a/b.nif", "meshes/c.nif"])
    );
    let data = data.with_folder(dir.0.join("mod"));
    assert_eq!(read(&data, "meshes/a/b.nif"), b"mod");
}

#[test]
fn errors() {
    let (dir, mut files) = sample("errors");
    dir.write("text.bsa", b"no");
    let error = Archive::open(dir.0.join("text.bsa")).unwrap_err();
    assert!(matches!(error.kind, ErrorKind::NotArchive));

    // The old archive stays if there is an error.
    dir.write("old.bsa", b"old");
    let path = dir.0.join("old.bsa");
    files.push(PackFile {
        name: "missing.txt".to_owned(),
        path: dir.0.join("missing.txt"),
    });
    let error = pack(&files, &path, Format::SkyrimSe, true, |_| {}).unwrap_err();
    assert!(matches!(error.kind, ErrorKind::Io(_)));
    assert_eq!(fs::read(&path).unwrap(), b"old");
    assert!(!dir.0.join("old.bsa.tmp").exists());
}
