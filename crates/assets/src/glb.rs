//! Writing binary glTF (`.glb`): what the test props' generator (milestone 9, D7 (a)) and the
//! importer's tests make glTF files with, through the `gltf` crate's JSON types.
//!
//! **glTF 2.0** in one paragraph: a JSON document describes **scenes** of **nodes** (a
//! tree of transforms), nodes point at **meshes**, a mesh is a list of **primitives** (a
//! set of triangles with one **material**), and a primitive's vertex attributes
//! (`POSITION`, `NORMAL`, `TEXCOORD_0`) and indices are **accessors**: typed views
//! (`VEC3` of `f32`...) into **buffer views**, byte ranges of **buffers**. A `.glb` packs
//! the JSON and one binary buffer into a single file: a 12-byte header, a JSON chunk and a
//! binary chunk, each padded to 4 bytes. A material's **base color texture** (milestone 10)
//! names a **texture**, which names an **image**: a file referenced by a URI (relative to the
//! `.glb`), or bytes inside the binary chunk (a buffer view with a MIME type), as a Blender
//! export writes them.
//!
//! The output is deterministic: the same scene gives the same bytes on every platform
//! (`serde_json` prints numbers by an exact algorithm; maps are ordered).

use gltf::json;
use gltf::json::validation::{Checked, USize64};

/// A primitive to write: its material (an index into the scene's materials), its vertices'
/// attributes and its triangles. `normals` may be empty, to make files without them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GlbPrimitive {
    pub material: usize,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

/// A mesh to write: a name and its primitives.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GlbMesh {
    pub name: String,
    pub primitives: Vec<GlbPrimitive>,
}

/// A node to write: its mesh (an index), its transform (translation, rotation as a
/// quaternion x, y, z, w, scale) and its children (indices).
#[derive(Debug, Clone, PartialEq)]
pub struct GlbNode {
    pub name: String,
    pub mesh: Option<usize>,
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
    pub children: Vec<usize>,
}

impl GlbNode {
    /// A node of `mesh` with no transform.
    pub fn of_mesh(name: &str, mesh: usize) -> Self {
        Self {
            name: name.to_owned(),
            mesh: Some(mesh),
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
            children: Vec::new(),
        }
    }
}

/// A material to write: a name, its base color factor (linear RGBA) and its base color
/// texture, if any.
#[derive(Debug, Clone, PartialEq)]
pub struct GlbMaterial {
    pub name: String,
    pub base_color: [f32; 4],
    pub base_color_texture: Option<GlbImage>,
    /// glTF's `MASK` with this cutoff (milestone 11); `None`: `OPAQUE`.
    pub alpha_cutoff: Option<f32>,
    pub double_sided: bool,
}

impl GlbMaterial {
    /// An opaque, single-sided material.
    pub fn opaque(name: &str, base_color: [f32; 4], base_color_texture: Option<GlbImage>) -> Self {
        Self {
            name: name.to_owned(),
            base_color,
            base_color_texture,
            alpha_cutoff: None,
            double_sided: false,
        }
    }
}

/// A texture's image to write (milestone 10).
#[derive(Debug, Clone, PartialEq)]
pub enum GlbImage {
    /// A file, by a URI relative to the `.glb` (`../textures/prop-bark.png`).
    Uri(String),
    /// A PNG's bytes inside the `.glb`, with the image's name.
    Embedded { name: String, png: Vec<u8> },
}

/// A whole scene to write as one `.glb`: its root nodes are `roots`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GlbScene {
    pub materials: Vec<GlbMaterial>,
    pub meshes: Vec<GlbMesh>,
    pub nodes: Vec<GlbNode>,
    pub roots: Vec<usize>,
}

/// Builds the binary buffer, its views and their accessors.
struct Buffers {
    bin: Vec<u8>,
    views: Vec<json::buffer::View>,
    accessors: Vec<json::Accessor>,
}

impl Buffers {
    /// Appends `bytes` as a buffer view (4-byte aligned) for `target` (none for an image);
    /// returns the view's index.
    fn push_view(
        &mut self,
        bytes: &[u8],
        target: Option<json::buffer::Target>,
    ) -> json::Index<json::buffer::View> {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let view = json::Index::new(self.views.len() as u32);
        self.views.push(json::buffer::View {
            buffer: json::Index::new(0),
            byte_length: USize64::from(bytes.len()),
            byte_offset: Some(USize64::from(self.bin.len())),
            byte_stride: None,
            name: None,
            target: target.map(Checked::Valid),
            extensions: None,
            extras: Default::default(),
        });
        self.bin.extend_from_slice(bytes);
        view
    }

    /// Appends `bytes` as a buffer view and an accessor of `count` elements of `type_` made
    /// of `component`; returns the accessor's index.
    fn push(
        &mut self,
        bytes: &[u8],
        count: usize,
        component: json::accessor::ComponentType,
        type_: json::accessor::Type,
        target: json::buffer::Target,
        bounds: Option<(Vec<f32>, Vec<f32>)>,
    ) -> json::Index<json::Accessor> {
        let view = self.push_view(bytes, Some(target));
        let (min, max) = bounds.map_or((None, None), |(min, max)| {
            (Some(json::Value::from(min)), Some(json::Value::from(max)))
        });
        let accessor = json::Index::new(self.accessors.len() as u32);
        self.accessors.push(json::Accessor {
            buffer_view: Some(view),
            byte_offset: None,
            count: USize64::from(count),
            component_type: Checked::Valid(json::accessor::GenericComponentType(component)),
            extensions: None,
            extras: Default::default(),
            type_: Checked::Valid(type_),
            min,
            max,
            name: None,
            normalized: false,
            sparse: None,
        });
        accessor
    }
}

fn floats<const N: usize>(values: &[[f32; N]]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.iter().flat_map(|v| v.to_le_bytes()))
        .collect()
}

/// The `.glb` file of `scene`.
pub fn write_glb(scene: &GlbScene) -> Vec<u8> {
    use json::accessor::{ComponentType, Type};
    use json::buffer::Target;
    let mut buffers = Buffers {
        bin: Vec::new(),
        views: Vec::new(),
        accessors: Vec::new(),
    };
    let meshes = scene
        .meshes
        .iter()
        .map(|mesh| json::Mesh {
            extensions: None,
            extras: Default::default(),
            name: Some(mesh.name.clone()),
            primitives: mesh
                .primitives
                .iter()
                .map(|primitive| {
                    let mut attributes = std::collections::BTreeMap::new();
                    let (mut min, mut max) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
                    for position in &primitive.positions {
                        for axis in 0..3 {
                            min[axis] = min[axis].min(position[axis]);
                            max[axis] = max[axis].max(position[axis]);
                        }
                    }
                    let count = primitive.positions.len();
                    let position = buffers.push(
                        &floats(&primitive.positions),
                        count,
                        ComponentType::F32,
                        Type::Vec3,
                        Target::ArrayBuffer,
                        Some((min.to_vec(), max.to_vec())),
                    );
                    attributes.insert(Checked::Valid(json::mesh::Semantic::Positions), position);
                    if !primitive.normals.is_empty() {
                        let normal = buffers.push(
                            &floats(&primitive.normals),
                            count,
                            ComponentType::F32,
                            Type::Vec3,
                            Target::ArrayBuffer,
                            None,
                        );
                        attributes.insert(Checked::Valid(json::mesh::Semantic::Normals), normal);
                    }
                    if !primitive.uvs.is_empty() {
                        let uv = buffers.push(
                            &floats(&primitive.uvs),
                            count,
                            ComponentType::F32,
                            Type::Vec2,
                            Target::ArrayBuffer,
                            None,
                        );
                        attributes.insert(Checked::Valid(json::mesh::Semantic::TexCoords(0)), uv);
                    }
                    let (bytes, component) = if count <= 1 << 16 {
                        let narrow: Vec<u8> = primitive
                            .indices
                            .iter()
                            .flat_map(|&i| (i as u16).to_le_bytes())
                            .collect();
                        (narrow, ComponentType::U16)
                    } else {
                        let wide: Vec<u8> = primitive
                            .indices
                            .iter()
                            .flat_map(|i| i.to_le_bytes())
                            .collect();
                        (wide, ComponentType::U32)
                    };
                    let indices = buffers.push(
                        &bytes,
                        primitive.indices.len(),
                        component,
                        Type::Scalar,
                        Target::ElementArrayBuffer,
                        None,
                    );
                    json::mesh::Primitive {
                        attributes,
                        extensions: None,
                        extras: Default::default(),
                        indices: Some(indices),
                        material: Some(json::Index::new(primitive.material as u32)),
                        mode: Checked::Valid(json::mesh::Mode::Triangles),
                        targets: None,
                    }
                })
                .collect(),
            weights: None,
        })
        .collect();
    // each material's texture: an image and a texture of its own, in the materials' order
    let (mut images, mut textures) = (Vec::new(), Vec::new());
    let materials = scene
        .materials
        .iter()
        .map(|material| {
            let base_color_texture = material.base_color_texture.as_ref().map(|image| {
                let image = match image {
                    GlbImage::Uri(uri) => json::Image {
                        buffer_view: None,
                        mime_type: None,
                        name: None,
                        uri: Some(uri.clone()),
                        extensions: None,
                        extras: Default::default(),
                    },
                    GlbImage::Embedded { name, png } => json::Image {
                        buffer_view: Some(buffers.push_view(png, None)),
                        mime_type: Some(json::image::MimeType("image/png".to_owned())),
                        name: Some(name.clone()),
                        uri: None,
                        extensions: None,
                        extras: Default::default(),
                    },
                };
                images.push(image);
                textures.push(json::Texture {
                    name: None,
                    sampler: None,
                    source: json::Index::new(images.len() as u32 - 1),
                    extensions: None,
                    extras: Default::default(),
                });
                json::texture::Info {
                    index: json::Index::new(textures.len() as u32 - 1),
                    tex_coord: 0,
                    extensions: None,
                    extras: Default::default(),
                }
            });
            json::Material {
                name: Some(material.name.clone()),
                pbr_metallic_roughness: json::material::PbrMetallicRoughness {
                    base_color_factor: json::material::PbrBaseColorFactor(material.base_color),
                    base_color_texture,
                    metallic_factor: json::material::StrengthFactor(0.0),
                    ..Default::default()
                },
                alpha_mode: json::validation::Checked::Valid(if material.alpha_cutoff.is_some() {
                    json::material::AlphaMode::Mask
                } else {
                    json::material::AlphaMode::Opaque
                }),
                alpha_cutoff: material.alpha_cutoff.map(json::material::AlphaCutoff),
                double_sided: material.double_sided,
                ..Default::default()
            }
        })
        .collect();
    let nodes = scene
        .nodes
        .iter()
        .map(|node| json::Node {
            camera: None,
            children: (!node.children.is_empty()).then(|| {
                node.children
                    .iter()
                    .map(|&c| json::Index::new(c as u32))
                    .collect()
            }),
            extensions: None,
            extras: Default::default(),
            matrix: None,
            mesh: node.mesh.map(|mesh| json::Index::new(mesh as u32)),
            name: Some(node.name.clone()),
            rotation: (node.rotation != [0.0, 0.0, 0.0, 1.0])
                .then_some(json::scene::UnitQuaternion(node.rotation)),
            scale: (node.scale != [1.0; 3]).then_some(node.scale),
            translation: (node.translation != [0.0; 3]).then_some(node.translation),
            skin: None,
            weights: None,
        })
        .collect();
    while !buffers.bin.len().is_multiple_of(4) {
        buffers.bin.push(0);
    }
    let root = json::Root {
        accessors: buffers.accessors,
        asset: json::Asset {
            generator: Some("rol-assets".to_owned()),
            version: "2.0".to_owned(),
            ..Default::default()
        },
        buffers: vec![json::Buffer {
            byte_length: USize64::from(buffers.bin.len()),
            name: None,
            uri: None,
            extensions: None,
            extras: Default::default(),
        }],
        buffer_views: buffers.views,
        images,
        textures,
        materials,
        meshes,
        nodes,
        scene: Some(json::Index::new(0)),
        scenes: vec![json::Scene {
            extensions: None,
            extras: Default::default(),
            name: None,
            nodes: scene
                .roots
                .iter()
                .map(|&n| json::Index::new(n as u32))
                .collect(),
        }],
        ..Default::default()
    };
    let json = root.to_vec().expect("a glTF document serializes");
    gltf::Glb {
        header: gltf::binary::Header {
            magic: *b"glTF",
            version: 2,
            // written by `to_vec` from the chunks
            length: 0,
        },
        json: json.into(),
        bin: Some(buffers.bin.into()),
    }
    .to_vec()
    .expect("a glTF binary writes into memory")
}
