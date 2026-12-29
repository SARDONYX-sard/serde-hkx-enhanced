# serde-hkx enhanced

<div align="center">
  <a href="https://github.com/SARDONYX-sard/serde-hkx-enhanced/releases/latest">
    <img src="./crates/cli/assets/icon.svg" alt="serde hkx logo" width="150" height="150" />
  </a>

  <p>
    <a href="https://github.com/SARDONYX-sard/serde-hkx-enhanced/releases">
      <img src="https://img.shields.io/github/downloads/SARDONYX-sard/serde-hkx-enhanced/total?style=flat-square" alt="Total Downloads">
    </a>
    <a href="https://github.com/SARDONYX-sard/serde-hkx-enhanced/actions/workflows/release-cli.yaml">
      <img src="https://github.com/SARDONYX-sard/serde-hkx-enhanced/actions/workflows/release-cli.yaml/badge.svg" alt="Release (CLI)">
    </a>
    <a href="https://github.com/SARDONYX-sard/serde-hkx-enhanced/actions/workflows/build-cli.yaml">
      <img src="https://github.com/SARDONYX-sard/serde-hkx-enhanced/actions/workflows/build-cli.yaml/badge.svg" alt="Build (CLI)">
    </a>
    <a href="https://github.com/SARDONYX-sard/serde-hkx-enhanced/actions/workflows/test.yaml">
      <img src="https://github.com/SARDONYX-sard/serde-hkx-enhanced/actions/workflows/test.yaml/badge.svg" alt="Test (Cargo)">
    </a>
    <a href="./LICENSE">
      <img src="https://img.shields.io/badge/license-GPL--3.0--or--later-blue.svg" alt="GPL-3.0-or-later">
    </a>
  </p>
</div>

Converts Havok files, animations, plugins and archives of Skyrim LE/SE (`hk_2010.2.0-r1`) and Fallout 4
(`hk_2014.1.0-r1`, 64bit). It needs neither the Havok SDK nor other programs.

|            | Can do                                                                                         |
| ---------- | ---------------------------------------------------------------------------------------------- |
| hkx        | 32bit ⇔ 64bit ⇔ XML, with the object IDs of hkxcmd (`#0106`) that patches use                  |
| Tag files  | hkt ⇔ hkx, hkt ⇔ XML, as hkxcmd writes them (`TAGFILE`, `TAGXML`). Only of Skyrim               |
| Animations | hkx ⇔ FBX, KF, JSON. FBX files get the meshes and textures of the game                         |
| Archives   | List, unpack and pack bsa (LE, SE) and ba2 (Fallout 4)                                         |
| Plugins    | esp, esm, esl ⇔ XML                                                                            |
| Scripts    | psc → pex (compiler), pex → psc (decompiler), of Skyrim                                        |
| Analysis   | Pointers to objects of the wrong class (they crash the game), tree, diff, hexdump              |

![cow_kf](https://github.com/user-attachments/assets/5519e2f4-170c-4489-807e-a302752180e8)
![cow_fbx](https://github.com/user-attachments/assets/8b5a961a-26ef-40cf-a68b-adec854503b7)

## CLI

Download it from the [releases](https://github.com/SARDONYX-sard/serde-hkx-enhanced/releases), and drop files on
`hkxc.exe`. Or in a terminal:

```sh
hkxc defaultmale.hkx                          # hkx -> XML. XML -> hkx is the same
hkxc convert ./LeMod -o ./SeMod -f amd64      # All files of a mod, 32bit -> 64bit
hkxc convert defaultmale.hkx -f hkt           # Tag file. Its XML: `-f tag-xml`

hkxc actor export cow                         # All animations of the cow in the game -> FBX
hkxc convert idle.hkx -o idle.fbx -s cow      # One animation -> FBX
hkxc convert idle.fbx -s cow                  # FBX of Blender -> hkx

hkxc bsa unpack ./MyMod.bsa
hkxc bsa pack ./MyMod
hkxc convert MyMod.esp                        # esp -> XML. XML -> esp is the same

hkxc convert MyScript.pex                     # pex -> psc. psc -> pex is the same
hkxc convert ./Source/Scripts -o ./Scripts -f pex

hkxc check ./meshes                           # Find out why the game crashes
```

`hkxc help` and `hkxc convert --help` show the rest.

`hkxcmd.exe` is for tools that call hkxcmd. It has the same options for `convert`, `convertkf`, `exportkf`,
`retarget` and `dumplist`, and also reads 64bit hkx.

### Build

```sh
git clone https://github.com/SARDONYX-sard/serde-hkx-enhanced
cd serde-hkx-enhanced
cargo build --release
```

The features `animation`, `bsa`, `esp`, `papyrus` and `hk2014` (Fallout 4) can be turned off with `--no-default-features`.

## Library

```toml
[dependencies]
hkx = { git = "https://github.com/SARDONYX-sard/serde-hkx-enhanced" } # features = ["hk2014"] for Fallout 4
```

```rust
use hkx::{IdMaps, Value};

fn rename(bytes: &[u8]) -> Result<(String, Vec<u8>), Box<dyn std::error::Error>> {
    let (mut document, header) = hkx::from_bytes_with_header(bytes)?;

    // Find an object, and edit a field.
    let id = document.ids_by_name()["#0002"];
    if let Some(object) = document.get_mut(id)
        && let Some(name) = object.get_mut("name")
    {
        *name = Value::String(Some("New name".into()));
    }
    // Pointers to objects of the wrong class would crash the game.
    for problem in document.check() {
        println!("{problem}");
    }

    document.sort_for_xml();
    let xml = hkx::to_xml(&document)?;
    document.sort_for_bytes();
    let bytes = hkx::to_bytes(&document, &header, &IdMaps::of(&document))?;
    Ok((xml, bytes))
}
```

| Crate          | Contents                                                               |
| -------------- | ---------------------------------------------------------------------- |
| `havok_document` | The objects of Havok files: edit, sort, check                        |
| `hkx`          | Reads and writes hkx and its XML                                       |
| `hkt`          | Reads and writes tag files (hkt, XML)                                  |
| `hkx_schema`   | Class tables, written by `hkx_schema_gen`                              |
| `hkxcmd_ids`   | Object IDs of hkxcmd: `assign_ids(&mut document)`                      |
| `rig`          | Skeletons, animations and meshes without a file format                 |
| `rig_hkx`      | `rig` ⇔ `hkx`, spline compression                                      |
| `rig_fbx`      | `rig` ⇔ FBX                                                            |
| `rig_nif`      | `rig` ⇔ KF, NIF → `rig`                                                |
| `bsa`, `esp`   | Archives and plugins                                                   |
| `auto_charset`, `stdx`, `winnow_ext` | Text encodings, numbers, error messages          |

## Documentation

- [hkx format](./docs/specification/hkx_binary_format.md), [types](./docs/specification/hkx_types.md),
  [example with a hexdump](./docs/handson_hex_dump/defaultmale/readme.md)
- [Tag file format (hkt)](./docs/specification/tag_file_format.md)
- [Spline animation format](./docs/specification/spline_animation.md)
- [Class definitions: origin, format, exceptions](./docs/specification/class_json.md)
- [Performance](./docs/performance.md)

## License

[GPL-3.0-or-later](./LICENSE), because these parts come from GPL programs:

- Spline decompression: [HavokLib](https://github.com/PredatorCZ/HavokLib)
  ([hpp](https://github.com/PredatorCZ/HavokLib/blob/master/source/hka_spline_decompressor.hpp),
  [cpp](https://github.com/PredatorCZ/HavokLib/blob/master/source/hka_spline_decompressor.cpp))
- `hkxcmd_ids`: © 2020 ShikyoKira

The compiler and decompiler of scripts are from [papyrus_analyzer](https://github.com/SARDONYX-sard/papyrus_analyzer)
(MIT OR Apache-2.0).

Parts under other licenses: 64bit offsets of the classes from
[HKX2Library](https://github.com/ret2end/HKX2Library) ([MIT](./LICENSES/MIT.txt), © 2021 kreny),
error messages from [winnow](https://github.com/winnow-rs/winnow) ([MIT](./LICENSES/MIT.txt)),
diff output from [imara-diff](https://github.com/pascalkuthe/imara-diff) ([Apache-2.0](./LICENSES/Apache-2.0.txt)).
