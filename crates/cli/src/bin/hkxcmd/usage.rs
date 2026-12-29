//! Help texts.

pub const COMMANDS: &str = "\
Usage: hkxcmd <command> [options]

Commands:
  convert    Convert between hkx, XML and tag files
  convertkf  Convert KF animations to hkx
  exportkf   Convert hkx animations to KF
  retarget   Convert hkx animations for another skeleton
  dumplist   Write the names of the bones of a skeleton
  about      What this program is
  help       Show this text. `help <command>` shows the options of a command
";

pub const ABOUT: &str = "\
A small program for tools that call hkxcmd. It has the same options, but does not need the Havok SDK.
It also reads 64bit and big endian files. `hkxc` has more commands.
";

pub const CONVERT: &str = "\
Usage: hkxcmd convert [options] [input] [output]

Options:
  -i <path>      A file, a directory (its hkx files), or a pattern like `dir/*.xml`
  -o <path>      A file or directory. Without it, `-out` is added to the name of the input
  -v:<format>    What to write. Without it: by the extension of the output, else WIN32
      WIN32      hkx of Skyrim LE
      AMD64      hkx of Skyrim SE
      XML        XML with the object IDs of hkxcmd
      TAGFILE    Tag file (hkt)
      TAGXML     XML of a tag file
  -f <flags>     Joined with `|`
      SAVE_SERIALIZE_IGNORED_MEMBERS
                 Also write the values that XML usually leaves out
      Other SAVE_ flags of hkxcmd can be given, but do nothing.
";

pub const DUMP_LIST: &str = "\
Usage: hkxcmd dumplist [options] [input] [output]

Options:
  -i <path>      A file, a directory (its hkx files), or a pattern like `dir/*.hkx`
  -o <path>      A file or directory. Without it, `-out` is added to the name of the input
";

pub const CONVERT_KF: &str = "\
Usage: hkxcmd convertkf [options] [skeleton.hkx] [anim.kf] [anim.hkx]
       hkxcmd convertkf [options] [folder]

  skeleton.hkx   The skeleton of the animation
  anim.kf        A file, a folder (its kf files), or a pattern like `dir/*.kf`
  anim.hkx       A file or folder. Without it, the new file is next to the old one
  folder         Each file uses the skeleton in `character assets` near it

Options:
  -v:<format>    What to write: WIN32 (without -v), AMD64 or XML
  -n             Not the files in sub folders
  -a             The animation is additive
";

pub const EXPORT_KF: &str = "\
Usage: hkxcmd exportkf [options] [skeleton.hkx] [anim.hkx] [anim.kf]
       hkxcmd exportkf [options] [folder]

  skeleton.hkx   The skeleton of the animation
  anim.hkx       A file, a folder (its hkx files), or a pattern like `dir/*.hkx`
  anim.kf        A file or folder. Without it, the new file is next to the old one
  folder         Each file uses the skeleton in `character assets` near it

Options:
  -n             Not the files in sub folders
";

pub const RETARGET: &str = "\
Usage: hkxcmd retarget [options] [skeleton.hkx] [anim.hkx] [output.hkx]

  skeleton.hkx   The new skeleton. Bones with the same name move in the same way
  anim.hkx       A file, a folder (its hkx files), or a pattern like `dir/*.hkx`.
                 The old skeleton is the one in `character assets` near it
  output.hkx     A file or folder. Without it, `-out` is added to the name of the input

Options:
  -v:<format>    What to write: WIN32 (without -v), AMD64 or XML
";
