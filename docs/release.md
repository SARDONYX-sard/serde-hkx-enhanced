# serde-hkx enhanced

`hkxc` is the program, and `hkxcmd` is for tools that call hkxcmd. Run `hkxc help` for examples.

## New

- Animations, archives, plugins and all hkx files are in one program, with Fallout 4 too.
- `hkxc <FILE>...` converts dropped files to their other format.
- `hkxc convert` takes the format from the name of the output, and the skeleton from the path of the animation.
- `hkxc actor export cow` writes all animations of an actor of the game.
- `hkxc bsa` lists, unpacks and packs archives. `hkxc convert` changes esp to XML and back.
- `hkxc convert` compiles scripts (psc -> pex), and decompiles them.
- `hkxc convert -f hkt` and `-f tag-xml` write tag files of Havok, and all commands read them.
- `hkxc check` finds pointers to objects of the wrong class. They crash the game.
- `--edition 2014` writes the file for the Havok version of another game, if it has the same classes.
- XML always has the object IDs of hkxcmd, and is written as hkxcmd writes it.
- `hkxcmd` has `convert` (also with `TAGFILE` and `TAGXML`), `convertkf`, `exportkf`, `retarget` and `dumplist`.

## Removed

- The program with `extra_fmt`. JSON is now the format of animations only.
- The copy of the used game files in `<OUTPUT>/data`. Use `hkxc bsa unpack --only`, and `--data` to read them.
- The options of the log, `convert --runtime`, and the completions of nushell.
