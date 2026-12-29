# Tag file format

A tag file has the same objects as an hkx file, but not the memory layout of the classes. So it has no pointer size,
no endian and no fixups, and each file describes the classes that it uses.

There are two kinds with the same content. `crates/hkt` reads and writes both, as `hkxcmd` does:

| Kind  | Extension | hkxcmd       | hkxc             |
| ----- | --------- | ------------ | ---------------- |
| Bytes | `.hkt`    | `-v:TAGFILE` | `-f tag-file`    |
| XML   | `.xml`    | `-v:TAGXML`  | `-f tag-xml`     |

The XML has the root `<hktagfile>`. It is not the XML of hkx files, whose root is `<hkpackfile>`.

This is version 3 of the bytes and version 1 of the XML, which `hk_2010.2.0-r1` writes. All of it was found out from the
output of hkxcmd. What hkxcmd never writes is unknown.

## Content

1. The definitions of the used classes: name, version, parent and own members. A parent is before its children.
2. The objects that the root reaches. The first one is the root (`hkRootLevelContainer`).

### Types of members

| Number | Name in XML | C++ types                                                       |
| ------ | ----------- | --------------------------------------------------------------- |
| 0      | `void`      | `SERIALIZE_IGNORED` members, which have no value                |
| 1      | `byte`      | `hkBool`, `hkChar`, `hkUint8`                                   |
| 2      | `int`       | All other integers, also `hkInt8`                               |
| 3      | `real`      | `hkReal`, `hkHalf`                                              |
| 4      | `vec4`      | `hkVector4`, `hkQuaternion`                                     |
| 5      | `vec8`      | -                                                               |
| 6      | `vec12`     | `hkMatrix3`, `hkRotation`, `hkQsTransform`                      |
| 7      | `vec16`     | `hkMatrix4`, `hkTransform`                                      |
| 8      | `ref`       | Pointers to objects, `hkVariant` (its class is lost)            |
| 9      | `struct`    | Structs                                                         |
| 10     | `string`    | Strings                                                         |

Each can also be an array, or a tuple (C array with a fixed length).

- The elements of these arrays of structs are objects of their own, so the members are arrays of `ref`:
  `hkClass.declaredEnums`, `hkIndexedTransformSet.indexMappings`, `hkaAnimation.annotationTracks`,
  `hkaMeshBinding.mappings`, `hkpCompressedMeshShape.chunks`, `hkpCompressedMeshShape.convexPieces`,
  `hkpExtendedMeshShape.shapesSubparts`, `hkxAttributeHolder.attributeGroups`
- `hkpEntity.motion` has the class `hkpMotion`, and not `hkpMaxSizeMotion`.

### Values that are left out

A member without a value is 0, also if it is an enum without the item 0.

| Value                                              | Bytes    | XML      |
| -------------------------------------------------- | -------- | -------- |
| 0, `-0.0`, null pointer, null string, empty array  | left out | left out |
| Tuple of numbers, pointers or strings, all of them 0 | written  | left out |
| Struct, vector                                     | written  | written  |

### Integers

hkxcmd writes the low 32 bits of all integers as a signed number: `0xffffffff` is -1. `hkt` does the same for up to 32
bits, but writes 64bit integers as they are. Some classes that are in no file of the game have them.

## Bytes

The file starts with `1e 0d b0 ca ce fa 11 d0`. After it, all numbers are integers with a variable length:

- First byte: bit 0 is the sign, bits 1-6 are the lowest bits of the number.
- Other bytes: bits 0-6 are the next bits of the number.
- Bit 7 of each byte: one more byte follows.

e.g. `06` is 3, `07` is -3, `80 01` is 64.

A **string** is its length and its UTF-8 bytes. If it was in the file before, it is a number ≤ 0 instead: `-index` in the
list of all strings so far. That list starts with the empty string (0) and null (1), so null is `03`.

Then there are items, each with a number in front:

| Number | Item                                                                                          |
| ------ | --------------------------------------------------------------------------------------------- |
| 1      | File info: the version 3                                                                      |
| 2      | Class                                                                                         |
| 4      | Object. They have the numbers 1, 2, 3, ... for pointers to them                               |
| 7      | End of the file                                                                               |

**Class**: name (string), version, number of the parent (from 1, 0: none), number of members, and for each member:

1. Name (string)
2. Type, + 16 for an array, + 32 for a tuple
3. Tuple: its length
4. `ref` and `struct`: name of the class (string)

**Object**: the number of the class (from 1), and its fields as a struct.

**Struct**: one bit for each member, those of the parents first (lowest bit first, filled up to whole bytes), and then the
values of the members whose bit is 1.

| Type     | One value                   | Elements of an array or tuple                                            |
| -------- | --------------------------- | ------------------------------------------------------------------------ |
| `byte`   | 1 byte                      | The bytes                                                                |
| `int`    | Integer                     | Size of the integers (4), and the integers                               |
| `real`   | 4 bytes, little endian      | The reals                                                                |
| `vec4`   | 4 reals                     | Reals for each vector, and the vectors. It is 3 if the last one is always 0, else 4 |
| Other vectors | The reals              | The reals                                                                |
| `ref`    | Number of the object, 0: null | The numbers                                                            |
| `string` | String                      | The strings                                                              |
| `struct` | Struct                      | See below                                                                |

An array has its length in front, and a tuple does not.

An **array of structs** has the bits only once: 1 if any of the structs has the member. Then it has all values of the
first member, all values of the second one, and so on. If the member is a single value, they are like the elements of an
array. If it is an array or tuple, it is written for each struct with its own length and sizes, also if it is empty.

### Order of objects

The last pointer of an object is the first one that is followed, with all that it reaches. The pointers are in the order
of the bytes, so those in arrays of structs are ordered by member. The order does not matter for reading.

## XML

Shortened:

```xml
<?xml version="1.0" encoding="ascii"?>
<hktagfile version="1">
  <class name="hkaBone" version="0">
    <member name="name" type="string"/>
    <member name="lockTranslation" type="byte"/>
  </class>

  <object id="#0001" type="hkaSkeleton">
    <string name="name">Root</string>
    <array name="bones" size="1">
      <struct>
        <string name="name">NPC Root [Root]</string>
      </struct>
    </array>
  </object>
</hktagfile>
```

- Members have `array="true"` for an array, `count="3"` for a tuple, and `class="..."` for `ref` and `struct`.
- Values have the name of their type as the tag, or `<array>` and `<tuple>` with `size`.
- Elements of `byte`, `int` and `real` arrays are text, separated by spaces. Others have tags without a name.
- Reals are their bits: `x3f800000 <!-- 1.0 -->`. The comment is for people. `hkt` also reads `1.0`.
- Null is `#0000` for pointers, and `<null/>` for strings. They are only in arrays.
- The text is UTF-8, though the first line says `ascii`.
- Objects are ordered by their pointers: the first one is followed first.

## Where hkxcmd is different

None of this changes the values:

- It defines the class of a motion (e.g. `hkpBoxMotion`) in front of an `hkpEntity`, only in bytes. Nothing uses it.
- It defines `hkpSerializedSubTrack1nInfo` twice in XML.

It also cannot write some classes, e.g. `hkClass`.
