// SPDX-FileCopyrightText: SARDONYX
// SPDX-License-Identifier: GPL-3.0-only
//
// Reference:
// - https://github.com/ousnius/nifly/blob/6cb15fb5da71527b33cea8ff7913be8790e1c633/src/Skin.cpp
use super::{
    geometry::{Geometry, Layout},
    matrix, read_rotation,
};
use crate::{
    error::{Error, ErrorKind},
    input::{Block, File, ReadNif, Result},
};
use rig::{Cluster, Mat4};
use std::collections::HashSet;
use stdx::{Reader, num};

/// `NiSkinInstance`, `BSDismemberSkinInstance`
///
/// ```text
/// i32 ref data, partition, root of the skeleton
/// u32 number of bones, i32 ref for each of them
/// ```
///
/// `geometry` gets the vertices if they are in the skin.
pub fn read(
    file: &File<'_>,
    block: Block<'_, '_>,
    geometry: &mut Geometry,
    world: Mat4,
) -> std::result::Result<Vec<Cluster>, Error> {
    let read = |mut input: Reader<'_>| {
        let data = input.index()?;
        let partition = input.index()?;
        input.index()?;
        Ok((data, partition, input.indices()?))
    };
    let (data, partition, bones) = read(block.reader()).map_err(|kind| block.error(kind))?;
    let data = file
        .block(data)
        .ok_or_else(|| block.error(ErrorKind::Missing("`NiSkinData`")))?;

    let mut clusters = Vec::with_capacity(bones.len());
    for bone in bones {
        // All nodes start with their name.
        let name = match file.block(bone) {
            Some(bone) => bone.reader().index().map_err(|kind| bone.error(kind))?,
            None => None,
        };
        clusters.push(Cluster {
            bone: file.string(name).to_owned(),
            bind: world,
            weights: Vec::new(),
        });
    }

    let has_weights = read_data(data.reader(), &mut clusters).map_err(|kind| data.error(kind))?;
    if let Some(partition) = file.block(partition) {
        let is_se = file.bethesda_version == 100;
        read_partitions(
            partition.reader(),
            is_se,
            has_weights,
            geometry,
            &mut clusters,
        )
        .map_err(|kind| partition.error(kind))?;
    }

    if !geometry.weights.is_empty() {
        for cluster in &mut clusters {
            cluster.weights.clear();
        }
        for (vertex, (weights, bones)) in (0..=u16::MAX).zip(&geometry.weights) {
            for (weight, bone) in weights.iter().zip(bones) {
                push_weight(&mut clusters, usize::from(*bone), vertex, *weight);
            }
        }
    }
    clusters.retain(|cluster| !cluster.weights.is_empty());
    Ok(clusters)
}

fn push_weight(clusters: &mut [Cluster], bone: usize, vertex: u16, weight: f32) {
    if weight > 0.0
        && let Some(cluster) = clusters.get_mut(bone)
    {
        cluster.weights.push((vertex, weight));
    }
}

/// `NiSkinData`. The rotation of transforms is first here.
///
/// ```text
/// transform
/// u32 number of bones
/// u8  has weights
/// for each bone:
///   transform from the mesh to the bone when the mesh was bound to it
///   f32 x4 bounding sphere
///   u16 number of vertices, (u16 vertex, f32 weight) for each of them if there are weights
/// ```
///
/// Returns if there are weights.
fn read_data(mut input: Reader<'_>, clusters: &mut [Cluster]) -> Result<bool> {
    input.skip(52)?;
    let count = input.count()?;
    let has_weights = input.bool()?;
    for cluster in clusters.iter_mut().take(count) {
        let rotation = read_rotation(&mut input)?;
        let position = input.floats()?;
        let [scale] = input.floats()?;
        cluster.bind = cluster.bind * matrix(position, rotation, scale).inverse();
        input.skip(16)?;
        let vertices = usize::from(input.u16()?);
        if has_weights {
            for vertex in input.arrays::<6>(vertices)? {
                let mut vertex = Reader::new(vertex);
                let index = vertex.u16()?;
                let [weight] = vertex.floats()?;
                if weight > 0.0 {
                    cluster.weights.push((index, weight));
                }
            }
        }
    }
    Ok(has_weights)
}

/// `NiSkinPartition`: parts of the mesh with a limited number of bones
///
/// ```text
/// u32 number of parts
/// SE: u32 size of all vertices, u32 size of a vertex, u64 layout, vertices
/// for each part:
///   u16 number of vertices, triangles, bones, strips, weights of a vertex
///   u16 for each bone: its number in the skin
///   u8 has a map,          u16 for each vertex: its number in the mesh
///   u8 has weights,        f32 for each vertex and weight
///   u16 for each strip:    its length
///   u8 has triangles,      u16 for each point of the strips, or u16 x3 for each triangle
///   u8 has bones,          u8 for each vertex and weight: the bone of the part
///   u8 x2
///   SE: u64 layout, u16 x3 for each triangle: numbers of the vertices in the mesh
/// ```
fn read_partitions(
    mut input: Reader<'_>,
    is_se: bool,
    has_weights: bool,
    geometry: &mut Geometry,
    clusters: &mut [Cluster],
) -> Result<()> {
    let count = input.count()?;
    let is_empty = geometry.triangles.is_empty();
    if is_se {
        let size = input.count()?;
        let vertex_size = input.count()?;
        let layout = Layout(input.u64()?);
        let mut data = Reader::new(input.take(size)?);
        if is_empty && size > 0 {
            // The positions of `BSDynamicTriShape` are the right ones.
            let positions = std::mem::take(&mut geometry.vertices);
            let vertices = size.checked_div(vertex_size).unwrap_or_default();
            geometry.read_packed(&mut data, vertices, vertex_size, layout)?;
            if positions.len() == geometry.vertices.len() {
                geometry.vertices = positions;
            }
        }
    }

    // Parts share vertices.
    let mut done = HashSet::new();
    for _ in 0..count {
        let vertices = usize::from(input.u16()?);
        let triangles = usize::from(input.u16()?);
        let bones = usize::from(input.u16()?);
        let strips = usize::from(input.u16()?);
        let influences = usize::from(input.u16()?);
        let bones = input.arrays(bones)?;
        let map = if input.bool()? { vertices } else { 0 };
        let map = input.arrays(map)?;
        let items = vertices.saturating_mul(influences);
        let weights = if input.bool()? { items } else { 0 };
        let weights = input.arrays(weights)?;
        let strips = input.arrays(strips)?;
        if input.bool()? {
            let points = match strips {
                [] => triangles.saturating_mul(3),
                _ => strips
                    .iter()
                    .map(|length| usize::from(u16::from_le_bytes(*length)))
                    .sum(),
            };
            input.take_items(points, 2)?;
        }
        let indices = if input.bool()? { items } else { 0 };
        let indices = input.take(indices)?;
        input.skip(2)?;
        if is_se {
            input.skip(8)?;
            match is_empty {
                true => geometry.read_triangles(&mut input, triangles)?,
                false => input.take_items(triangles, 6).map(drop)?,
            }
        }

        if !has_weights && influences > 0 {
            let weights = weights.chunks_exact(influences);
            let indices = indices.chunks_exact(influences);
            for ((vertex, weights), indices) in map.iter().zip(weights).zip(indices) {
                let vertex = u16::from_le_bytes(*vertex);
                if !done.insert(vertex) {
                    continue;
                }
                for (weight, index) in weights.iter().zip(indices) {
                    if let Some(bone) = bones.get(num::to_usize(u32::from(*index))) {
                        let bone = usize::from(u16::from_le_bytes(*bone));
                        push_weight(clusters, bone, vertex, f32::from_le_bytes(*weight));
                    }
                }
            }
        }
    }
    Ok(())
}
