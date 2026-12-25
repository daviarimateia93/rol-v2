//! Reading binary glTF (milestone 9, scope item 3; D3 (a) and (i)): a `.glb` in, a mesh with
//! submeshes and their materials out, in world units (glTF is right-handed, +Y up, in
//! meters: our convention, so no axis conversion, PLAN 2).
//!
//! What is read: the default scene's nodes, their transforms applied down the tree, every
//! triangle primitive's positions, normals, first texture coordinates and indices, and its
//! material's base color factor and `KHR_texture_transform` scale. Primitives sharing a
//! material become one **submesh** (D18 (a)), in the order their materials first appear.
//!
//! What the game does not use yet is **skipped with a line in the log** (naming the
//! animation, material or mesh) (textures and images
//! until milestone 10's cooked textures, other UV sets, vertex colors, skins, animations,
//! cameras, metallic-roughness, normal, occlusion and emissive textures, `alphaMode` and
//! `doubleSided`); what it cannot read is **refused** with an error naming the file: a
//! primitive that is not triangles, a primitive without normals (glTF asks a reader to
//! compute flat ones: refusing is this cooker's deliberate subset, D3 (i)), a buffer
//! outside the `.glb`.
//!
//! **A mirroring transform** (a negative determinant: an odd number of negative scales)
//! turns triangles inside out: glTF says their winding is then reversed, so the importer
//! swaps two corners of each, and transforms normals by the inverse transpose (which keeps
//! them perpendicular to the surface under any scale) and normalizes them.

use std::fmt;

use glam::{Mat3, Mat4, Vec3};
use gltf::Semantic;
use rol_cooked::MeshVertex;

/// A glTF file that cannot be imported, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportError {
    pub file: String,
    pub reason: String,
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "cannot import {}: {}", self.file, self.reason)
    }
}

impl std::error::Error for ImportError {}

/// A material as imported: its name (made into a key part) and what the game reads of it.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedMaterial {
    pub name: String,
    /// glTF's base color factor's RGB: linear, like ours.
    pub tint: [f32; 3],
    pub uv_scale: [f32; 2],
}

/// The submeshes' triangles over one vertex list: one per material.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedMesh {
    pub vertices: Vec<MeshVertex>,
    /// For each submesh, its material and its indices into `vertices`.
    pub submeshes: Vec<(ImportedMaterial, Vec<u32>)>,
}

impl ImportedMesh {
    pub fn triangle_count(&self) -> usize {
        self.submeshes
            .iter()
            .map(|(_, indices)| indices.len() / 3)
            .sum()
    }
}

/// A name usable in an asset key: lowercase ASCII letters, digits and `-`, anything else a
/// `-`.
pub fn key_part(name: &str) -> String {
    let part: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = part.trim_matches('-');
    if trimmed.is_empty() {
        "unnamed".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Imports a `.glb` file's bytes; `file` names it in the errors and the log.
pub fn import_glb(bytes: &[u8], file: &str) -> Result<ImportedMesh, ImportError> {
    let refuse = |reason: String| ImportError {
        file: file.to_owned(),
        reason,
    };
    let gltf = gltf::Gltf::from_slice(bytes).map_err(|error| refuse(error.to_string()))?;
    let document = &gltf.document;
    let blob = gltf.blob.as_deref();
    for buffer in document.buffers() {
        if let gltf::buffer::Source::Uri(uri) = buffer.source() {
            return Err(refuse(format!(
                "buffer {} is outside the .glb ({uri:?}): only binary glTF with its data inside \
                 is read",
                buffer.index()
            )));
        }
    }
    for what in skipped(document) {
        log::info!("{file}: skipped {what} (not used by the game yet)");
    }
    let scene = document
        .default_scene()
        .or_else(|| document.scenes().next())
        .ok_or_else(|| refuse("the file has no scene".to_owned()))?;
    let mut imported = ImportedMesh {
        vertices: Vec::new(),
        submeshes: Vec::new(),
    };
    // material index (None: glTF's default material) -> submesh
    let mut submesh_of = Vec::<(Option<usize>, usize)>::new();
    let mut stack: Vec<(gltf::Node, Mat4)> =
        scene.nodes().map(|node| (node, Mat4::IDENTITY)).collect();
    stack.reverse();
    while let Some((node, parent)) = stack.pop() {
        let transform = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        let mut children: Vec<_> = node.children().map(|child| (child, transform)).collect();
        children.reverse();
        stack.extend(children);
        let Some(mesh) = node.mesh() else {
            continue;
        };
        let linear = Mat3::from_mat4(transform);
        let normal_matrix = linear.inverse().transpose();
        let mirrored = linear.determinant() < 0.0;
        let name = mesh.name().unwrap_or("unnamed").to_owned();
        for primitive in mesh.primitives() {
            if primitive.mode() != gltf::mesh::Mode::Triangles {
                return Err(refuse(format!(
                    "mesh {name:?} has a primitive of {:?}, not triangles",
                    primitive.mode()
                )));
            }
            let reader = primitive.reader(|buffer| match buffer.source() {
                gltf::buffer::Source::Bin => blob,
                gltf::buffer::Source::Uri(_) => None,
            });
            let positions: Vec<[f32; 3]> = reader
                .read_positions()
                .ok_or_else(|| refuse(format!("mesh {name:?} has a primitive without positions")))?
                .collect();
            let normals: Vec<[f32; 3]> = reader
                .read_normals()
                .ok_or_else(|| {
                    refuse(format!(
                        "mesh {name:?} has a primitive without normals (this cooker does not \
                         compute them)"
                    ))
                })?
                .collect();
            let uvs: Vec<[f32; 2]> = reader
                .read_tex_coords(0)
                .map(|uvs| uvs.into_f32().collect())
                .unwrap_or_else(|| vec![[0.0; 2]; positions.len()]);
            if normals.len() != positions.len() || uvs.len() != positions.len() {
                return Err(refuse(format!(
                    "mesh {name:?} has a primitive whose attributes have different counts"
                )));
            }
            let first = u32::try_from(imported.vertices.len())
                .map_err(|_| refuse("more than 2^32 vertices".to_owned()))?;
            let mut indices: Vec<u32> = match reader.read_indices() {
                Some(indices) => indices.into_u32().collect(),
                None => (0..positions.len() as u32).collect(),
            };
            if !indices.len().is_multiple_of(3) {
                return Err(refuse(format!(
                    "mesh {name:?} has a primitive of {} indices, not whole triangles",
                    indices.len()
                )));
            }
            if let Some(&bad) = indices.iter().find(|&&i| i as usize >= positions.len()) {
                return Err(refuse(format!(
                    "mesh {name:?} has index {bad} past its {} vertices",
                    positions.len()
                )));
            }
            if mirrored {
                for triangle in indices.as_chunks_mut::<3>().0 {
                    triangle.swap(1, 2);
                }
            }
            for ((position, normal), uv) in positions.iter().zip(&normals).zip(&uvs) {
                let position = transform.transform_point3(Vec3::from(*position));
                let normal = (normal_matrix * Vec3::from(*normal)).normalize_or_zero();
                imported.vertices.push(MeshVertex {
                    position: position.to_array(),
                    normal: normal.to_array(),
                    uv: *uv,
                });
            }
            let material = primitive.material();
            let submesh = match submesh_of.iter().find(|(key, _)| *key == material.index()) {
                Some(&(_, submesh)) => submesh,
                None => {
                    let submesh = imported.submeshes.len();
                    submesh_of.push((material.index(), submesh));
                    imported
                        .submeshes
                        .push((read_material(&material), Vec::new()));
                    submesh
                }
            };
            imported.submeshes[submesh]
                .1
                .extend(indices.iter().map(|&i| first + i));
        }
    }
    if imported.submeshes.is_empty() {
        return Err(refuse("the scene has no triangles".to_owned()));
    }
    Ok(imported)
}

fn read_material(material: &gltf::Material) -> ImportedMaterial {
    let pbr = material.pbr_metallic_roughness();
    let [r, g, b, _] = pbr.base_color_factor();
    let uv_scale = pbr
        .base_color_texture()
        .and_then(|texture| texture.texture_transform())
        .map_or([1.0; 2], |transform| transform.scale());
    let name = match (material.name(), material.index()) {
        (Some(name), _) => key_part(name),
        (None, Some(index)) => format!("material-{index}"),
        (None, None) => "default".to_owned(),
    };
    ImportedMaterial {
        name,
        tint: [r, g, b],
        uv_scale,
    }
}

/// What the game does not use yet in a document, as lines for the log.
pub fn skipped(document: &gltf::Document) -> Vec<String> {
    let mut skipped = Vec::new();
    for animation in document.animations() {
        let name = animation.name().unwrap_or("unnamed");
        skipped.push(format!("animation {name:?}"));
    }
    for (what, count) in [
        ("skins", document.skins().count()),
        ("cameras", document.cameras().count()),
        ("images", document.images().count()),
    ] {
        if count > 0 {
            skipped.push(format!("{count} {what}"));
        }
    }
    for material in document.materials() {
        let name = material.name().unwrap_or("unnamed");
        let pbr = material.pbr_metallic_roughness();
        for (what, present) in [
            ("base color texture", pbr.base_color_texture().is_some()),
            (
                "metallic-roughness texture",
                pbr.metallic_roughness_texture().is_some(),
            ),
            ("normal texture", material.normal_texture().is_some()),
            ("occlusion texture", material.occlusion_texture().is_some()),
            ("emissive texture", material.emissive_texture().is_some()),
            (
                "alpha mode (drawn opaque)",
                material.alpha_mode() != gltf::material::AlphaMode::Opaque,
            ),
            (
                "double-sidedness (drawn single-sided)",
                material.double_sided(),
            ),
        ] {
            if present {
                skipped.push(format!("material {name:?}'s {what}"));
            }
        }
    }
    for mesh in document.meshes() {
        let name = mesh.name().unwrap_or("unnamed");
        for primitive in mesh.primitives() {
            for (semantic, _) in primitive.attributes() {
                let what = match semantic {
                    Semantic::TexCoords(set) if set > 0 => format!("UV set {set}"),
                    Semantic::Colors(_) => "vertex colors".to_owned(),
                    Semantic::Joints(_) | Semantic::Weights(_) => "skinning".to_owned(),
                    Semantic::Tangents => "tangents".to_owned(),
                    _ => continue,
                };
                skipped.push(format!("mesh {name:?}'s {what}"));
            }
        }
    }
    skipped
}

#[cfg(test)]
mod tests {
    use gltf::json;

    use super::*;
    use crate::glb::{GlbMaterial, GlbMesh, GlbNode, GlbPrimitive, GlbScene, write_glb};

    /// One triangle in the xz plane facing up (+y), counter-clockwise seen from above.
    fn triangle(material: usize) -> GlbPrimitive {
        GlbPrimitive {
            material,
            positions: vec![[0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]],
            normals: vec![[0.0, 1.0, 0.0]; 3],
            uvs: vec![[0.0, 0.0], [0.0, 1.0], [1.0, 0.0]],
            indices: vec![0, 1, 2],
        }
    }

    fn materials() -> Vec<GlbMaterial> {
        ["Bark Brown", "leaves"]
            .iter()
            .map(|&name| GlbMaterial {
                name: name.to_owned(),
                base_color: [0.5, 0.25, 0.125, 1.0],
            })
            .collect()
    }

    /// A scene of one mesh of `primitives` under `nodes` (node 0 the root).
    fn scene(primitives: Vec<GlbPrimitive>, nodes: Vec<GlbNode>) -> Vec<u8> {
        write_glb(&GlbScene {
            materials: materials(),
            meshes: vec![GlbMesh {
                name: "thing".to_owned(),
                primitives,
            }],
            nodes,
            roots: vec![0],
        })
    }

    /// The same file with its JSON edited.
    fn with_json(bytes: &[u8], edit: impl FnOnce(&mut json::Root)) -> Vec<u8> {
        let glb = gltf::Glb::from_slice(bytes).expect("a glb");
        let mut root = json::Root::from_slice(&glb.json).expect("json");
        edit(&mut root);
        gltf::Glb {
            header: glb.header,
            json: root.to_vec().expect("serializes").into(),
            bin: glb.bin,
        }
        .to_vec()
        .expect("writes")
    }

    fn winding(mesh: &ImportedMesh, submesh: usize) -> Vec3 {
        let indices = &mesh.submeshes[submesh].1;
        let [a, b, c] = [0, 1, 2].map(|k| Vec3::from(mesh.vertices[indices[k] as usize].position));
        (b - a).cross(c - a)
    }

    /// `[check: gltf import tests]`: primitives sharing a material are one submesh, in the
    /// order their materials first appear; the node tree's transforms are applied, parent
    /// then child; the material's factor and name (as a key part) are read.
    #[test]
    fn nodes_transforms_and_materials_are_imported() {
        let mut parent = GlbNode::of_mesh("parent", 0);
        parent.mesh = None;
        parent.translation = [10.0, 0.0, 0.0];
        parent.children = vec![1];
        let mut child = GlbNode::of_mesh("child", 0);
        child.translation = [0.0, 2.0, 0.0];
        child.scale = [2.0, 2.0, 2.0];
        let bytes = scene(
            vec![triangle(1), triangle(0), triangle(1)],
            vec![parent, child],
        );
        let mesh = import_glb(&bytes, "thing.glb").expect("imports");
        assert_eq!(mesh.vertices.len(), 9);
        let names: Vec<&str> = mesh
            .submeshes
            .iter()
            .map(|(m, _)| m.name.as_str())
            .collect();
        assert_eq!(names, ["leaves", "bark-brown"]);
        assert_eq!(mesh.submeshes[0].1.len(), 6);
        assert_eq!(mesh.submeshes[1].0.tint, [0.5, 0.25, 0.125]);
        assert_eq!(mesh.submeshes[1].0.uv_scale, [1.0, 1.0]);
        // scaled by 2, moved by (0, 2, 0) then (10, 0, 0)
        assert_eq!(mesh.vertices[1].position, [10.0, 2.0, 2.0]);
        assert_eq!(mesh.vertices[2].position, [12.0, 2.0, 0.0]);
        assert_eq!(mesh.vertices[0].normal, [0.0, 1.0, 0.0]);
        assert!(winding(&mesh, 0).y > 0.0, "still facing up");
    }

    /// A mirroring node (a negative scale) reverses the winding, so the triangle still
    /// faces where its normal points, and its normals follow the inverse transpose.
    #[test]
    fn a_mirrored_node_reverses_the_winding() {
        let mut node = GlbNode::of_mesh("mirror", 0);
        node.scale = [1.0, -1.0, 1.0];
        let mut tilted = triangle(0);
        tilted.normals = vec![[0.6, 0.8, 0.0]; 3];
        let mesh = import_glb(&scene(vec![tilted], vec![node]), "mirror.glb").expect("imports");
        // the mirror turns the triangle upside down: its normal points down now
        let normal = Vec3::from(mesh.vertices[0].normal);
        assert!(
            normal.distance(Vec3::new(0.6, -0.8, 0.0)) < 1e-6,
            "{normal}"
        );
        // and the winding follows: counter-clockwise seen from below
        assert!(winding(&mesh, 0).y < 0.0);
    }

    #[test]
    fn what_cannot_be_read_is_refused_naming_the_file() {
        let refused = |bytes: &[u8], text: &str| {
            let message = import_glb(bytes, "props/bad.glb")
                .expect_err(text)
                .to_string();
            assert!(message.contains("props/bad.glb"), "{message}");
            assert!(message.contains(text), "{message} should mention {text:?}");
        };
        let node = || vec![GlbNode::of_mesh("n", 0)];
        let mut no_normals = triangle(0);
        no_normals.normals.clear();
        refused(&scene(vec![no_normals], node()), "without normals");
        let points = with_json(&scene(vec![triangle(0)], node()), |root| {
            root.meshes[0].primitives[0].mode =
                json::validation::Checked::Valid(json::mesh::Mode::Points);
        });
        refused(&points, "not triangles");
        let outside = with_json(&scene(vec![triangle(0)], node()), |root| {
            root.buffers[0].uri = Some("data.bin".to_owned());
        });
        refused(&outside, "outside the .glb");
        refused(b"not a glb at all", "props/bad.glb");
    }

    /// More vertices than 16-bit indices reach are read (the cooker writes 32-bit indices,
    /// D19 (a)).
    #[test]
    fn a_large_mesh_is_read() {
        let side = 260_u32;
        let mut grid = GlbPrimitive::default();
        for z in 0..side {
            for x in 0..side {
                grid.positions.push([x as f32, 0.0, z as f32]);
                grid.normals.push([0.0, 1.0, 0.0]);
            }
        }
        for z in 0..side - 1 {
            for x in 0..side - 1 {
                let at = z * side + x;
                grid.indices.extend_from_slice(&[
                    at,
                    at + side,
                    at + 1,
                    at + 1,
                    at + side,
                    at + side + 1,
                ]);
            }
        }
        let bytes = scene(vec![grid], vec![GlbNode::of_mesh("grid", 0)]);
        let mesh = import_glb(&bytes, "grid.glb").expect("imports");
        assert_eq!(mesh.vertices.len(), 67_600);
        assert_eq!(*mesh.submeshes[0].1.iter().max().expect("indices"), 67_599);
    }

    /// What the game does not use yet is listed for the log, not refused.
    #[test]
    fn skipped_features_are_listed() {
        let bytes = with_json(
            &scene(vec![triangle(0)], vec![GlbNode::of_mesh("n", 0)]),
            |root| {
                root.materials[0].double_sided = true;
                root.materials[0].alpha_mode =
                    json::validation::Checked::Valid(json::material::AlphaMode::Blend);
                let uv = root.meshes[0].primitives[0].attributes
                    [&json::validation::Checked::Valid(json::mesh::Semantic::TexCoords(0))];
                root.meshes[0].primitives[0].attributes.insert(
                    json::validation::Checked::Valid(json::mesh::Semantic::TexCoords(1)),
                    uv,
                );
            },
        );
        // a base color texture (its image outside the file: never read)
        let bytes = with_json(&bytes, |root| {
            root.images.push(json::Image {
                buffer_view: None,
                mime_type: None,
                name: None,
                uri: Some("bark.png".to_owned()),
                extensions: None,
                extras: Default::default(),
            });
            root.textures.push(json::Texture {
                name: None,
                sampler: None,
                source: json::Index::new(0),
                extensions: None,
                extras: Default::default(),
            });
            root.materials[1].pbr_metallic_roughness.base_color_texture =
                Some(json::texture::Info {
                    index: json::Index::new(0),
                    tex_coord: 0,
                    extensions: None,
                    extras: Default::default(),
                });
        });
        let gltf = gltf::Gltf::from_slice(&bytes).expect("valid");
        let skipped = skipped(&gltf.document);
        assert_eq!(
            skipped,
            [
                "1 images",
                "material \"Bark Brown\"'s alpha mode (drawn opaque)",
                "material \"Bark Brown\"'s double-sidedness (drawn single-sided)",
                "material \"leaves\"'s base color texture",
                "mesh \"thing\"'s UV set 1",
            ]
        );
        assert!(import_glb(&bytes, "n.glb").is_ok());
    }

    #[test]
    fn names_become_key_parts() {
        assert_eq!(key_part("Bark Brown"), "bark-brown");
        assert_eq!(key_part("  Leaves!! "), "leaves");
        assert_eq!(key_part("Écorce"), "corce");
        assert_eq!(key_part("***"), "unnamed");
    }
}
