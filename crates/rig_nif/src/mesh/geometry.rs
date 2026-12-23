// SPDX-FileCopyrightText: SARDONYX
// SPDX-License-Identifier: GPL-3.0-only
//
// Reference:
// - https://github.com/ousnius/nifly/blob/6cb15fb5da71527b33cea8ff7913be8790e1c633/src/Geometry.cpp
// - https://github.com/ousnius/nifly/blob/6cb15fb5da71527b33cea8ff7913be8790e1c633/include/VertexData.hpp
use super::{Parts, read_object};
use crate::{
    error::ErrorKind,
    input::{File, ReadNif, Result},
};
use rig::Vec3;
use stdx::{Reader, num};

/// Vertices and triangles
#[derive(Default)]
pub struct Geometry {
    pub vertices: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    /// `v` is 0 at the bottom of the image. In the file, it is at the top.
    pub uvs: Vec<[f32; 2]>,
    pub triangles: Vec<[u16; 3]>,
    /// The bones of each vertex. Only if the vertices are packed.
    pub weights: Vec<([f32; 4], [u8; 4])>,
}

/// `BSVertexDesc`: what a packed vertex has
///
/// ```text
/// bits  0..4   size of the vertex / 4
/// bits  8..16  size of the position / 4
/// bits 44..56  flags: 0 position, 1 uv, 3 normal, 4 tangent, 5 color, 6 bones, 8 eye, 10 position is `f32`
/// ```
#[derive(Clone, Copy)]
pub struct Layout(pub u64);

impl Layout {
    const fn has(self, flag: u32) -> bool {
        (self.0 >> 44) & (1 << flag) != 0
    }

    const fn quarter(self, shift: u32, mask: u64) -> usize {
        // At most 255 * 4
        let [low, ..] = ((self.0 >> shift) & mask).to_le_bytes();
        num::to_usize(u32::from_le_bytes([low, 0, 0, 0])).saturating_mul(4)
    }

    /// Bytes of a vertex
    pub const fn size(self) -> usize {
        self.quarter(0, 0xf)
    }
}

impl Geometry {
    /// Adds packed vertices of `size` bytes.
    ///
    /// ```text
    /// position   f32 x3 + f32 (or f16 x3 + f16)
    /// uv         f16 x2
    /// normal     u8 x3 + u8
    /// tangent    u8 x4
    /// color      u8 x4
    /// bones      f16 x4 weights, u8 x4 numbers of the bones
    /// ```
    pub fn read_packed(
        &mut self,
        input: &mut Reader<'_>,
        count: usize,
        size: usize,
        layout: Layout,
    ) -> Result<()> {
        if size == 0 {
            return Err(ErrorKind::Invalid("the size of the vertices is 0"));
        }
        let position_size = layout.quarter(8, 0xff);
        let has_position = layout.has(0) || position_size > 16;
        // Skyrim SE always has `f32` here, also without the flag.
        let is_half = position_size == 8 && !layout.has(10);
        for vertex in input.take_items(count, size)?.chunks_exact(size) {
            let mut input = Reader::new(vertex);
            let mut position = [0.0; 3];
            if has_position && is_half {
                position = [input.half()?, input.half()?, input.half()?];
                input.skip(2)?;
            } else if has_position {
                position = input.floats()?;
                input.skip(position_size.max(16).saturating_sub(12))?;
            }
            self.vertices.push(position);
            if layout.has(1) {
                let uv = [input.half()?, input.half()?];
                self.uvs.push(from_top(uv));
            }
            if layout.has(3) {
                let [x, y, z, _] = input.u32()?.to_le_bytes();
                let unit = |byte| f32::from(byte) / 255.0 * 2.0 - 1.0;
                self.normals.push([unit(x), unit(y), unit(z)]);
                if layout.has(4) {
                    input.skip(4)?;
                }
            }
            if layout.has(5) {
                input.skip(4)?;
            }
            if layout.has(6) {
                let weights = [input.half()?, input.half()?, input.half()?, input.half()?];
                self.weights.push((weights, input.u32()?.to_le_bytes()));
            }
        }
        Ok(())
    }

    /// `NiTriShapeData`, `NiTriStripsData`
    ///
    /// ```text
    /// i32 group
    /// u16 number of vertices, u8 x2 flags
    /// u8  has vertices, f32 x3 for each vertex
    /// u16 flags. Bit 0: uv, bits 12..16: tangents
    /// u32 material
    /// u8  has normals, f32 x3 for each vertex, (tangents and bitangents)
    /// f32 x4 bounding sphere
    /// u8  has colors, f32 x4 for each vertex
    /// f32 x2 for each vertex, if it has uv
    /// u16 flags, i32 ref, u16 number of triangles
    /// ```
    pub fn of_data(mut input: Reader<'_>, is_strips: bool) -> Result<Self> {
        input.skip(4)?;
        let count = usize::from(input.u16()?);
        input.skip(2)?;
        let mut geometry = Self::default();
        if input.bool()? {
            geometry.vertices = read_floats(&mut input, count)?;
        }
        let flags = input.u16()?;
        input.skip(4)?;
        if input.bool()? {
            geometry.normals = read_floats(&mut input, count)?;
            if flags & 0xf000 != 0 {
                input.take_items(count, 24)?;
            }
        }
        input.skip(16)?;
        if input.bool()? {
            input.take_items(count, 16)?;
        }
        if flags & 1 != 0 {
            geometry.uvs = read_floats(&mut input, count)?;
            for uv in &mut geometry.uvs {
                *uv = from_top(*uv);
            }
        }
        input.skip(6)?;

        let count = usize::from(input.u16()?);
        if is_strips {
            let lengths = usize::from(input.u16()?);
            let lengths = input.arrays(lengths)?;
            if input.bool()? {
                for length in lengths {
                    let length = u16::from_le_bytes(*length).into();
                    geometry.push_strip(input.arrays(length)?);
                }
            }
        } else {
            input.skip(4)?; // number of points
            if input.bool()? {
                geometry.read_triangles(&mut input, count)?;
            }
        }
        Ok(geometry)
    }

    pub fn read_triangles(&mut self, input: &mut Reader<'_>, count: usize) -> Result<()> {
        let triangles = input.arrays::<6>(count)?;
        self.triangles.extend(triangles.iter().map(|triangle| {
            let [a, b, c, d, e, f] = *triangle;
            [[a, b], [c, d], [e, f]].map(u16::from_le_bytes)
        }));
        Ok(())
    }

    /// `a b c d e` are the triangles `a b c`, `b d c`, `c d e`
    fn push_strip(&mut self, points: &[[u8; 2]]) {
        let mut is_flipped = false;
        for triangle in points.array_windows::<3>() {
            let [a, b, c] = triangle.map(u16::from_le_bytes);
            // Triangles without an area connect two strips.
            if a != b && b != c && a != c {
                self.triangles.push(match is_flipped {
                    true => [a, c, b],
                    false => [a, b, c],
                });
            }
            is_flipped = !is_flipped;
        }
    }
}

/// `BSTriShape`
///
/// ```text
/// object
/// f32 x4 bounding sphere
/// i32 ref skin, shader, alpha
/// u64 layout
/// u16 number of triangles, vertices
/// u32 size of the vertices and triangles. 0 if they are in the skin.
/// vertices, triangles
/// SE only: u32 size of particles, f16 x6 for each vertex, triangles
/// `BSDynamicTriShape`: u32 size, f32 x4 for each vertex: the position
/// ```
pub fn read_shape(
    input: &mut Reader<'_>,
    file: &File<'_>,
    has_positions: bool,
) -> Result<(Parts, Geometry)> {
    let (name, transform) = read_object(input)?;
    input.skip(16)?;
    let skin = input.index()?;
    let shader = input.index()?;
    input.skip(4)?;
    let layout = Layout(input.u64()?);
    let triangles = usize::from(input.u16()?);
    let vertices = usize::from(input.u16()?);

    let mut geometry = Geometry::default();
    if input.u32()? > 0 {
        geometry.read_packed(input, vertices, layout.size(), layout)?;
        geometry.read_triangles(input, triangles)?;
    }
    if file.bethesda_version == 100 && input.u32()? > 0 {
        input.take_items(vertices, 12)?;
        input.take_items(triangles, 6)?;
    }
    if has_positions {
        input.skip(4)?;
        let positions: Vec<[f32; 4]> = read_floats(input, vertices)?;
        geometry.vertices = positions.iter().map(|[x, y, z, _]| [*x, *y, *z]).collect();
    }
    let parts = Parts {
        name,
        transform,
        skin,
        shader,
    };
    Ok((parts, geometry))
}

fn read_floats<const N: usize>(input: &mut Reader<'_>, count: usize) -> Result<Vec<[f32; N]>> {
    let size = N.saturating_mul(4);
    let mut input = Reader::new(input.take_items(count, size)?);
    (0..count).map(|_| Ok(input.floats()?)).collect()
}

const fn from_top([u, v]: [f32; 2]) -> [f32; 2] {
    [u, 1.0 - v]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_floats() {
        for (half, float) in [
            (0x3c00u16, 1.0),
            (0xc000, -2.0),
            (0x3555, 0.333_251_95),
            (0x0001, 5.960_464_5e-8),
            (0, 0.0),
        ] {
            assert_eq!(Reader::new(&half.to_le_bytes()).half().unwrap(), float);
        }
    }

    #[test]
    fn strips() {
        let mut geometry = Geometry::default();
        geometry.push_strip(&[0u16, 1, 2, 3, 3, 4].map(u16::to_le_bytes));
        assert_eq!(geometry.triangles, [[0, 1, 2], [1, 3, 2]]);
    }
}
