//! Meshes that follow the bones of a skeleton.
use crate::{math::Vec3, matrix::Mat4};
use std::sync::Arc;

#[derive(Debug, Clone, Default)]
pub struct Mesh {
    pub name: String,
    /// Where the mesh is in the world, also when it was bound to the bones.
    pub world: Mat4,
    pub vertices: Vec<Vec3>,
    /// One for each vertex, or empty.
    pub normals: Vec<Vec3>,
    /// One for each vertex, or empty. `v` is 0 at the bottom of the image.
    pub uvs: Vec<[f32; 2]>,
    pub triangles: Vec<[u16; 3]>,
    pub clusters: Vec<Cluster>,
    pub textures: Vec<Texture>,
}

/// The vertices that one bone moves.
#[derive(Debug, Clone, Default)]
pub struct Cluster {
    /// Upper and lower case letters are the same.
    pub bone: String,
    /// Where the bone was in the world when the mesh was bound to it.
    pub bind: Mat4,
    /// Index of the vertex, and how much this bone moves it.
    pub weights: Vec<(u16, f32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureSlot {
    Diffuse,
    Normal,
}

#[derive(Debug, Clone)]
pub struct Texture {
    pub slot: TextureSlot,
    /// e.g. `textures/actors/cow/highlandcow.dds`
    pub path: String,
    /// The image file, to embed it.
    pub content: Option<Arc<[u8]>>,
}
