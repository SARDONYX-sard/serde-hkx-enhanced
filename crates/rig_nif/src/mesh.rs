// SPDX-FileCopyrightText: SARDONYX
// SPDX-License-Identifier: GPL-3.0-only
//
// Reference (nifly is the library behind PyNifly):
// - https://github.com/ousnius/nifly/blob/6cb15fb5da71527b33cea8ff7913be8790e1c633/src/Objects.cpp
// - https://github.com/ousnius/nifly/blob/6cb15fb5da71527b33cea8ff7913be8790e1c633/src/Nodes.cpp
// - https://github.com/ousnius/nifly/blob/6cb15fb5da71527b33cea8ff7913be8790e1c633/src/NifFile.cpp
// - https://github.com/BadDogSkyrim/PyNifly/blob/ac3c1453a5efa44f580033205ecaf5be9a005eed/io_scene_nifly/nif/import_nif.py
// - https://github.com/BadDogSkyrim/PyNifly/blob/ac3c1453a5efa44f580033205ecaf5be9a005eed/io_scene_nifly/blender_defs.py

//! NIF files have a tree of nodes. The bones are nodes, too.
//!
//! ```text
//! BSFadeNode
//! ├─ NiNode "Pelvis" ─ NiNode "LFemur" ...
//! └─ BSTriShape (SE), NiTriShape (LE)
//!    ├─ NiSkinInstance              the bones
//!    │  ├─ NiSkinData               where the bones were when the mesh was bound to them
//!    │  └─ NiSkinPartition          SE: vertices, triangles
//!    ├─ BSLightingShaderProperty ─ BSShaderTextureSet
//!    └─ NiTriShapeData              LE: vertices, triangles
//! ```
mod geometry;
mod skin;

use crate::{
    error::{Error, ErrorKind},
    input::{Block, File, ReadNif, Result},
};
use geometry::Geometry;
use rig::{Cluster, Mat4, Mesh, Texture, TextureSlot};
use std::collections::HashSet;
use stdx::Reader;

/// All meshes of a NIF file.
///
/// Meshes without triangles are left out. Meshes without bones follow the node that they are in. The images of the textures are not loaded.
///
/// # Errors
/// The file is no NIF file of Skyrim LE or SE, or broken.
pub fn read_meshes(bytes: &[u8]) -> std::result::Result<Vec<Mesh>, Error> {
    let file = File::read(bytes)?;
    let mut meshes = Vec::new();
    // Prevents endless loops
    let mut visited = HashSet::new();
    let root = Parent {
        world: Mat4::IDENTITY,
        name: None,
    };
    let mut stack: Vec<_> = file
        .roots
        .iter()
        .rev()
        .map(|index| (*index, root))
        .collect();
    while let Some((index, parent)) = stack.pop() {
        let Some(block) = file
            .block(index)
            .filter(|block| visited.insert(block.index))
        else {
            continue;
        };
        match block.name {
            name if is_node(name) => {
                let (node, children) = read_node(block, parent)?;
                stack.extend(children.into_iter().rev().map(|child| (child, node)));
            }
            "BSTriShape" | "BSMeshLODTriShape" | "BSSubIndexTriShape" | "BSDynamicTriShape"
            | "NiTriShape" | "NiTriStrips" => {
                let mesh = read_mesh(&file, block, parent)?;
                if !mesh.triangles.is_empty() {
                    meshes.push(mesh);
                }
            }
            _ => {}
        }
    }
    Ok(meshes)
}

#[derive(Clone, Copy)]
struct Parent {
    world: Mat4,
    /// `None`: the root of the file is no bone.
    name: Option<usize>,
}

/// Types with the fields of `NiNode` at the start.
fn is_node(name: &str) -> bool {
    matches!(
        name,
        "NiNode"
            | "BSFadeNode"
            | "BSLeafAnimNode"
            | "BSTreeNode"
            | "BSMultiBoundNode"
            | "BSOrderedNode"
            | "BSValueNode"
            | "BSDamageStage"
            | "BSBlastNode"
            | "BSRangeNode"
            | "BSDebrisNode"
            | "NiBillboardNode"
            | "NiSwitchNode"
            | "NiLODNode"
            | "NiBone"
    )
}

fn read_node(
    block: Block<'_, '_>,
    parent: Parent,
) -> std::result::Result<(Parent, Vec<Option<usize>>), Error> {
    let read = |input: &mut Reader<'_>| {
        let (name, transform) = read_object(input)?;
        let node = Parent {
            world: parent.world * transform,
            name,
        };
        Ok((node, input.indices()?))
    };
    read(&mut block.reader()).map_err(|kind| block.error(kind))
}

/// `NiAVObject`: name, and the transform relative to the parent.
///
/// ```text
/// i32 string name, u32 number of extra data, i32 ref for each of them, i32 ref controller
/// u32 flags
/// transform
/// i32 ref collision
/// ```
fn read_object(input: &mut Reader<'_>) -> Result<(Option<usize>, Mat4)> {
    let name = skip_named(input)?;
    input.skip(4)?;
    let position = input.floats()?;
    let rotation = read_rotation(input)?;
    let [scale] = input.floats()?;
    input.index()?;
    Ok((name, matrix(position, rotation, scale)))
}

/// `NiObjectNET`: the start of all blocks with a name.
fn skip_named(input: &mut Reader<'_>) -> Result<Option<usize>> {
    let name = input.index()?;
    input.indices()?;
    input.index()?;
    Ok(name)
}

fn read_rotation(input: &mut Reader<'_>) -> Result<[[f32; 3]; 3]> {
    Ok([input.floats()?, input.floats()?, input.floats()?])
}

fn matrix(position: [f32; 3], rotation: [[f32; 3]; 3], scale: f32) -> Mat4 {
    Mat4::translation(position.map(f64::from))
        * Mat4::rotation(rotation.map(|row| row.map(f64::from)))
        * Mat4::scale([f64::from(scale); 3])
}

/// References of a mesh to other blocks
struct Parts {
    name: Option<usize>,
    transform: Mat4,
    skin: Option<usize>,
    shader: Option<usize>,
}

fn read_mesh(
    file: &File<'_>,
    block: Block<'_, '_>,
    parent: Parent,
) -> std::result::Result<Mesh, Error> {
    let error = |kind| block.error(kind);
    let mut input = block.reader();
    let (parts, mut geometry) = match block.name {
        "NiTriShape" | "NiTriStrips" => {
            let (parts, data) = read_geometry_links(&mut input).map_err(error)?;
            let data = file
                .block(data)
                .ok_or_else(|| error(ErrorKind::Missing("the block with the vertices")))?;
            let geometry = Geometry::of_data(data.reader(), data.name == "NiTriStripsData")
                .map_err(|kind| data.error(kind))?;
            (parts, geometry)
        }
        name => {
            let has_positions = name == "BSDynamicTriShape";
            geometry::read_shape(&mut input, file, has_positions).map_err(error)?
        }
    };

    let world = parent.world * parts.transform;
    let clusters = match file.block(parts.skin) {
        Some(skin) => skin::read(file, skin, &mut geometry, world)?,
        None => match parent.name {
            Some(name) => vec![Cluster {
                bone: file.string(Some(name)).to_owned(),
                bind: parent.world,
                weights: (0..=u16::MAX)
                    .take(geometry.vertices.len())
                    .map(|vertex| (vertex, 1.0))
                    .collect(),
            }],
            None => Vec::new(),
        },
    };
    Ok(Mesh {
        name: file.string(parts.name).to_owned(),
        world,
        vertices: geometry.vertices,
        normals: geometry.normals,
        uvs: geometry.uvs,
        triangles: geometry.triangles,
        clusters,
        textures: read_textures(file, parts.shader)?,
    })
}

/// `NiTriShape` and `NiTriStrips`. Also returns the reference to the vertices.
///
/// ```text
/// object
/// i32 ref vertices, skin
/// u32 number of materials, 2 i32 for each of them, i32 active one, u8 needs an update
/// i32 ref shader, alpha
/// ```
fn read_geometry_links(input: &mut Reader<'_>) -> Result<(Parts, Option<usize>)> {
    let (name, transform) = read_object(input)?;
    let data = input.index()?;
    let skin = input.index()?;
    let materials = input.count()?;
    input.take_items(materials, 8)?;
    input.skip(5)?;
    let shader = input.index()?;
    Ok((
        Parts {
            name,
            transform,
            skin,
            shader,
        },
        data,
    ))
}

/// The color and the normal map. The other ones have no place in FBX files.
fn read_textures(
    file: &File<'_>,
    shader: Option<usize>,
) -> std::result::Result<Vec<Texture>, Error> {
    let Some(shader) = file
        .block(shader)
        .filter(|block| block.name == "BSLightingShaderProperty")
    else {
        return Ok(Vec::new());
    };
    // u32 type, name, u32 flags x2, f32 offset x2, scale x2, i32 ref textures
    let read = |mut input: Reader<'_>| {
        input.skip(4)?;
        skip_named(&mut input)?;
        input.skip(24)?;
        input.index()
    };
    let set = read(shader.reader()).map_err(|kind| shader.error(kind))?;
    let Some(set) = file
        .block(set)
        .filter(|block| block.name == "BSShaderTextureSet")
    else {
        return Ok(Vec::new());
    };

    let read = |mut input: Reader<'_>| {
        let count = input.count()?;
        let mut textures = Vec::new();
        for slot in [TextureSlot::Diffuse, TextureSlot::Normal]
            .into_iter()
            .take(count)
        {
            let path = input.text()?;
            if !path.is_empty() {
                textures.push(Texture {
                    slot,
                    path: texture_path(&path),
                    content: None,
                });
            }
        }
        Ok(textures)
    };
    read(set.reader()).map_err(|kind| set.error(kind))
}

/// `Textures\Actors\Cow\a.dds`, `actors\cow\a.dds` -> `textures/actors/cow/a.dds`
fn texture_path(path: &str) -> String {
    let path = path.replace('\\', "/").to_lowercase();
    let path = path.trim_start_matches('/');
    match path.strip_prefix("textures/") {
        Some(_) => path.to_owned(),
        None => format!("textures/{path}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texture_paths() {
        for path in [
            r"Textures\Actors\A.dds",
            r"actors\a.dds",
            r"\textures\actors\a.dds",
        ] {
            assert_eq!(texture_path(path), "textures/actors/a.dds");
        }
    }
}
