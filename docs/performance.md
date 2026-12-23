# Performance notes

Things that were measured, so that nobody has to try them again.

Measured on x86-64 Windows with rustc 1.100, `--release`, without `target-cpu`, one thread, best of 7 runs.
"Bit for bit" means that the results are the same as before the change.

## SIMD in spline animations (`rig`, `rig_hkx`)

614,750 transforms of Skyrim SE animations (cow, bear, canine, dragon, draugr, troll):

| Step                                                                  | Decode      | Encode      |
| --------------------------------------------------------------------- | ----------- | ----------- |
| Before                                                                | 34 ms       | 17 ms       |
| Go on from the last knot instead of a binary search for each frame    | 30 ms       |             |
| `dot` in pairs: `(x + z) + (y + w)`                                   | 28 ms       |             |
| Degree of the curve as a const generic, so that the loops are unrolled | 21 ms       |             |
| No copy if the tracks already have the order of the bones             | 19 ms       |             |
| `(x + 0.5) as u16` instead of `x.round() as u16`                      |             | 14 ms       |
| **Now**                                                               | **19 ms**   | **14 ms**   |

Only `dot` changes results, in the last bit. Everything else is bit for bit the same.

### `__m128` is not faster than arrays

x86-64 always has SSE2, so LLVM already uses `mulps` and `addps` for `[f32; 4]`, if the code lets it.
Intrinsics need `unsafe` and a second version for other CPUs, so the code has only arrays.

One operation:

| Operation                   | Array   | `__m128` | `mul_add` |
| --------------------------- | ------- | -------- | --------- |
| `normalize`, sum in order   | 3.38 ns |          |           |
| `normalize`, sum in pairs   | 2.48 ns | 2.40 ns  |           |
| Weighted sum of 4 rotations | 3.85 ns | 4.45 ns  | 31.27 ns  |

Decoding with intrinsics, when it took 21 ms with arrays:

| Variant                                                                       | Decode |
| ----------------------------------------------------------------------------- | ------ |
| Sum and `normalize` with `__m128`                                             | 21 ms  |
| Also the weights, knots converted one by one and then loaded as a vector      | 29 ms  |
| Also the weights, knots converted with SIMD                                   | 22 ms  |
| All of it, with the reciprocals and points of a span in registers             | 21 ms  |

The rest of the time is memory, not arithmetic.

### What else does not help

- `mul_add` calls a function if the CPU is not known to have FMA. The whole decoder was 30% slower.
  With `target-cpu=native` it is not faster than `*` and `+` either.
- A table of `1 / n` for the knots instead of a division: the same.
- Comparisons instead of `f32::min` and `f32::max` for the range of a track: the same.

## Plugins (`esp`)

`Skyrim.esm` (238 MB) <-> XML (873 MB), 12 threads:

- To XML: 13 s with `write!("{:02x}")`, 3 s with a table of the digits.
- Back: 12 s, and 5 s since all records are compressed in parallel at the end. The rest is reading the XML.
