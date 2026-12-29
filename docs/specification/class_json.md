# Class definitions

`crates/hkx_schema/src/{hk2010,hk2014}.rs` and the [inheritance trees](./inheritance_tree) are generated from one
JSON file for each class. The files are not needed to build, so they are not in this repository.
Those of Skyrim are in [`assets/classes` of serde-hkx](https://github.com/SARDONYX-sard/serde-hkx/tree/main/assets/classes).

To generate the tables again, put the files in `assets/classes/skyrim` and `assets/classes/fallout4`, then:

```sh
cargo run -p hkx_schema_gen
```

A version without files is skipped, and its tables stay as they are.

## Origin

| Information             | Source                                                                                                            |
| ----------------------- | ----------------------------------------------------------------------------------------------------------------- |
| Classes, 32bit offsets  | Output of `hkxcmd Report` ([hkxcmd](https://github.com/figment/hkxcmd))                                           |
| 64bit offsets           | SKSE dump in the comments of [HKX2Library](https://github.com/ret2end/HKX2Library)                                |
| Other 64bit offsets     | Computed from the 32bit ones with the layout rules of C++, so they may be wrong                                   |

Classes that start with `BS` or `BG` are extensions of Bethesda.

## Format

Keys of a class that are not obvious:

| Key         | Meaning                                                                                                     |
| ----------- | ----------------------------------------------------------------------------------------------------------- |
| `version`   | Version of the members of the class. Only [tag files](./tag_file_format.md) have it                         |
| `signature` | Hash of the class in hkx files. e.g. `"0x333b85b9"`                                                         |

Keys of a member:

| Key         | Meaning                                                                                                     |
| ----------- | ----------------------------------------------------------------------------------------------------------- |
| `name`      | Name of the C++ member                                                                                      |
| `class_ref` | Class of `TYPE_POINTER` and `TYPE_STRUCT`. Absent for others                                                |
| `vtype`     | [Type](./hkx_types.md), in upper case with `TYPE_`                                                          |
| `vsubtype`  | Type of the elements of an array, or the type that stores an enum                                           |
| `arrsize`   | Length of a C array: `hkBool[3]` is `TYPE_BOOL` with 3. Otherwise 0, also for `TYPE_ARRAY`                  |
| `flags`     | `FLAGS_NONE` = 0, `ALIGN_8` = 128, `ALIGN_16` = 256, `NOT_OWNED` = 512, `SERIALIZE_IGNORED` = 1024          |
| `default`   | Default value, mostly 0                                                                                     |

The math types (`Vector4`, `QsTransform`, ...) are described as classes too.

## What the reflection data does not tell

Only the first parent of a class is recorded. These have more:

- `hkpCollisionFilter`: `hkReferencedObject`, `hkpCollidableCollidableFilter`, `hkpShapeCollectionFilter`,
  `hkpRayShapeCollectionFilter`, `hkpRayCollidableFilter`
- `hkpShapeCollection`: `hkpShape`, `hkpShapeContainer`
- `hkpConvexListShape`: `hkpConvexShape`, `hkpShapeContainer`
- `hkpRemoveTerminalsMoppModifier`: `hkReferencedObject`, `hkpMoppModifier`
- `hkpTriggerVolume`: `hkReferencedObject`, `hkpContactListener`, `hkpWorldPostSimulationListener`, `hkpEntityListener`

Members that are not recorded move the 64bit offsets of the next ones:

- `BSRagdollContactListenerModifier`: member 0 is at 88, after 4 unknown bytes.
- `hkpWorld`: member 43 is at 1008, after `hkpWorldDynamicsStepInfo m_dynamicsStepInfo` at 328.

The signature of `hkpCompressedMeshShape` is `0xa62d5e6e` in hkxcmd (used here) and `0xe3d1dba` in HKX2Library.

## Licenses

The 64bit offsets come from the source code of HKX2Library:

```txt
SPDX-License-Identifier: MIT
SPDX-FileCopyrightText: 2021 kreny
```

The source code of hkxcmd is BSD, and the Havok SDK has its own license. Neither covers the text that
`hkxcmd Report` prints, just as a compiler does not put its license on its output. The same is true for
the type information in the `HavokBehaviorProcess.exe` of the game tools.
