use super::{
    ROOT, Scene,
    output::{Output, Value},
    trs,
};
use rig::{Cluster, Mat4, Mesh, Skeleton, Texture, TextureSlot};
use std::collections::HashMap;

/// Index of each bone by its name in lower case, because NIF and hkx files differ in it.
pub(super) fn bone_names(skeleton: &Skeleton) -> HashMap<String, usize> {
    let bones = skeleton.bones.iter().zip(0..);
    bones
        .map(|(bone, index)| (bone.name.to_lowercase(), index))
        .collect()
}

/// Those with a bone in the skeleton, and the index of the bone.
pub(super) fn clusters<'m>(
    mesh: &'m Mesh,
    names: &HashMap<String, usize>,
) -> impl Iterator<Item = (&'m Cluster, usize)> {
    mesh.clusters.iter().filter_map(|cluster| {
        let bone = names.get(&cluster.bone.to_lowercase())?;
        Some((cluster, *bone))
    })
}

impl Scene {
    /// ```text
    /// Model "Mesh"                      where the mesh is
    /// ├─ Geometry                       vertices and triangles
    /// │  └─ Deformer "Skin"
    /// │     └─ Deformer "Cluster"       the vertices that one bone moves
    /// │        └─ Model "LimbNode"      the bone
    /// └─ Material
    ///    └─ Texture ("DiffuseColor", "NormalMap")
    ///       └─ Video                    the image file
    /// Pose "BindPose"                   where all bones and meshes were when they were bound
    /// ```
    ///
    /// Matrices are relative to the world.
    pub(super) fn meshes(&mut self, meshes: &[Mesh], skeleton: &Skeleton, bones: &[i64]) {
        if meshes.is_empty() {
            return;
        }
        let names = bone_names(skeleton);
        let mut pose: Vec<Mat4> = Vec::with_capacity(skeleton.bones.len());
        for bone in &skeleton.bones {
            let local = Mat4::from(&bone.rest);
            let parent = bone.parent.and_then(|parent| pose.get(parent));
            pose.push(parent.map_or(local, |parent| *parent * local));
        }

        let mut models = Vec::with_capacity(meshes.len());
        // The same image can be in many meshes.
        let mut images = HashMap::new();
        for mesh in meshes {
            let model = self.new_id();
            self.model(
                model,
                &mesh.name,
                "Mesh",
                trs(&mesh.world.to_transform(), None),
            );
            self.connect(model, ROOT);
            models.push((model, mesh.world));

            let geometry = self.new_id();
            write_geometry(&mut self.out, geometry, mesh);
            self.connect(geometry, model);
            if !mesh.textures.is_empty() {
                self.material(model, mesh, &mut images);
            }

            let mut skin = None;
            for (cluster, index) in clusters(mesh, &names) {
                let skin = *skin.get_or_insert_with(|| self.skin(geometry, &mesh.name));
                let id = self.new_id();
                write_cluster(&mut self.out, id, cluster, mesh);
                self.connect(id, skin);
                if let (Some(bone), Some(pose)) = (bones.get(index), pose.get_mut(index)) {
                    self.connect(*bone, id);
                    *pose = cluster.bind;
                }
            }
        }

        let id = self.new_id();
        let values = [
            Value::I64(id),
            Value::Name("BindPose", "Pose"),
            Value::Text("BindPose"),
        ];
        let count = bones.len().saturating_add(models.len());
        self.out.node("Pose", &values, |out| {
            out.value("Type", Value::Text("BindPose"));
            out.value("Version", Value::I32(100));
            out.value(
                "NbPoseNodes",
                Value::I32(i32::try_from(count).unwrap_or(i32::MAX)),
            );
            for (id, matrix) in bones.iter().copied().zip(pose).chain(models) {
                out.node("PoseNode", &[], |out| {
                    out.value("Node", Value::I64(id));
                    out.value("Matrix", Value::F64s(&matrix.columns()));
                });
            }
        });
    }

    fn skin(&mut self, geometry: i64, name: &str) -> i64 {
        let id = self.new_id();
        let values = [
            Value::I64(id),
            Value::Name(name, "Deformer"),
            Value::Text("Skin"),
        ];
        self.out.node("Deformer", &values, |out| {
            out.value("Version", Value::I32(101));
            out.value("Link_DeformAcuracy", Value::F64(50.0)); // The name has this mistake.
        });
        self.connect(id, geometry);
        id
    }

    /// `images`: ids by path
    fn material<'m>(&mut self, model: i64, mesh: &'m Mesh, images: &mut HashMap<&'m str, i64>) {
        let material = self.new_id();
        let values = [
            Value::I64(material),
            Value::Name(&mesh.name, "Material"),
            Value::Text(""),
        ];
        self.out.node("Material", &values, |out| {
            out.value("Version", Value::I32(102));
            out.value("ShadingModel", Value::Text("phong"));
            out.node("Properties70", &[], |out| {
                let white = [1.0; 3].map(Value::F64);
                out.property(["DiffuseColor", "Color", "", "A"], &white);
                out.property(["DiffuseFactor", "Number", "", "A"], &[Value::F64(1.0)]);
            });
        });
        self.connect(material, model);

        for texture in &mesh.textures {
            let id = self.new_id();
            write_texture(&mut self.out, id, texture);
            let property = match texture.slot {
                TextureSlot::Diffuse => "DiffuseColor",
                TextureSlot::Normal => "NormalMap",
            };
            self.connect_to(id, material, property);

            let image = match images.get(texture.path.as_str()) {
                Some(image) => *image,
                None => {
                    let image = self.new_id();
                    write_image(&mut self.out, image, texture);
                    images.insert(&texture.path, image);
                    image
                }
            };
            self.connect(image, id);
        }
    }
}

fn write_cluster(out: &mut Output, id: i64, cluster: &Cluster, mesh: &Mesh) {
    let values = [
        Value::I64(id),
        Value::Name(&cluster.bone, "SubDeformer"),
        Value::Text("Cluster"),
    ];
    let (vertices, weights): (Vec<i32>, Vec<f64>) = cluster
        .weights
        .iter()
        .map(|(vertex, weight)| (i32::from(*vertex), f64::from(*weight)))
        .unzip();
    out.node("Deformer", &values, |out| {
        out.value("Version", Value::I32(100));
        out.values("UserData", &[Value::Text(""), Value::Text("")]);
        out.value("Indexes", Value::I32s(&vertices));
        out.value("Weights", Value::F64s(&weights));
        // Of the mesh relative to the bone, as Blender writes it.
        let mesh = cluster.bind.inverse() * mesh.world;
        out.value("Transform", Value::F64s(&mesh.columns()));
        out.value("TransformLink", Value::F64s(&cluster.bind.columns()));
    });
}

/// The last index of each polygon is written as `!index`.
///
/// `LayerElement...`: what all vertices, corners or triangles have
fn write_geometry(out: &mut Output, id: i64, mesh: &Mesh) {
    let flat = |vectors: &[[f32; 3]]| -> Vec<f64> {
        let numbers = vectors.iter().flatten();
        numbers.map(|n| f64::from(*n)).collect()
    };
    let corners = |last: fn(i32) -> i32| -> Vec<i32> {
        let triangles = mesh.triangles.iter().map(|corners| corners.map(i32::from));
        triangles.flat_map(|[a, b, c]| [a, b, last(c)]).collect()
    };
    let has = |count: usize| count > 0 && count == mesh.vertices.len();

    let layers = [
        ("LayerElementMaterial", !mesh.textures.is_empty()),
        ("LayerElementNormal", has(mesh.normals.len())),
        ("LayerElementUV", has(mesh.uvs.len())),
    ];
    let values = [
        Value::I64(id),
        Value::Name(&mesh.name, "Geometry"),
        Value::Text("Mesh"),
    ];
    out.node("Geometry", &values, |out| {
        out.value("GeometryVersion", Value::I32(124));
        out.value("Vertices", Value::F64s(&flat(&mesh.vertices)));
        out.value("PolygonVertexIndex", Value::I32s(&corners(|index| !index)));

        for (layer, _) in layers.iter().filter(|(_, exists)| *exists) {
            let (name, mapping, reference) = match *layer {
                "LayerElementMaterial" => ("", "AllSame", "IndexToDirect"),
                "LayerElementNormal" => ("", "ByVertice", "Direct"),
                _ => (UV_MAP, "ByPolygonVertex", "IndexToDirect"),
            };
            out.node(layer, &[Value::I32(0)], |out| {
                out.value("Version", Value::I32(101));
                out.value("Name", Value::Text(name));
                out.value("MappingInformationType", Value::Text(mapping));
                out.value("ReferenceInformationType", Value::Text(reference));
                match *layer {
                    "LayerElementMaterial" => out.value("Materials", Value::I32s(&[0])),
                    "LayerElementNormal" => {
                        out.value("Normals", Value::F64s(&flat(&mesh.normals)));
                    }
                    _ => {
                        let uvs = mesh.uvs.iter().flatten().map(|n| f64::from(*n));
                        out.value("UV", Value::F64s(&uvs.collect::<Vec<_>>()));
                        out.value("UVIndex", Value::I32s(&corners(|index| index)));
                    }
                }
            });
        }
        out.node("Layer", &[Value::I32(0)], |out| {
            out.value("Version", Value::I32(100));
            for (layer, _) in layers.iter().filter(|(_, exists)| *exists) {
                out.node("LayerElement", &[], |out| {
                    out.value("Type", Value::Text(layer));
                    out.value("TypedIndex", Value::I32(0));
                });
            }
        });
    });
}

/// Name of the texture coordinates
const UV_MAP: &str = "UVMap";

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn write_texture(out: &mut Output, id: i64, texture: &Texture) {
    let path = Value::Text(&texture.path);
    let name = file_name(&texture.path);
    let values = [
        Value::I64(id),
        Value::Name(name, "Texture"),
        Value::Text(""),
    ];
    out.node("Texture", &values, |out| {
        out.value("Type", Value::Text("TextureVideoClip"));
        out.value("Version", Value::I32(202));
        out.value("TextureName", Value::Name(name, "Texture"));
        out.node("Properties70", &[], |out| {
            out.property(["UVSet", "KString", "", ""], &[Value::Text(UV_MAP)]);
            out.property(["UseMaterial", "bool", "", ""], &[Value::I32(1)]);
        });
        out.value("Media", Value::Name(name, "Video"));
        out.value("FileName", path);
        out.value("RelativeFilename", path);
        out.values("ModelUVTranslation", &[0.0; 2].map(Value::F64));
        out.values("ModelUVScaling", &[1.0; 2].map(Value::F64));
        out.value("Texture_Alpha_Source", Value::Text("None"));
        out.values("Cropping", &[0; 4].map(Value::I32));
    });
}

fn write_image(out: &mut Output, id: i64, texture: &Texture) {
    let path = Value::Text(&texture.path);
    let values = [
        Value::I64(id),
        Value::Name(file_name(&texture.path), "Video"),
        Value::Text("Clip"),
    ];
    out.node("Video", &values, |out| {
        out.value("Type", Value::Text("Clip"));
        out.node("Properties70", &[], |out| {
            out.property(["Path", "KString", "XRefUrl", ""], &[path]);
        });
        out.value("UseMipMap", Value::I32(0));
        out.value("Filename", path);
        out.value("RelativeFilename", path);
        if let Some(content) = &texture.content {
            out.value("Content", Value::Bytes(content));
        }
    });
}
