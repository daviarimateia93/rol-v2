//! Reading binary glTF (milestone 9, scope item 3; D3 (a) and (i)): a `.glb` in, a mesh with
//! submeshes and their materials out, in world units (glTF is right-handed, +Y up, in
//! meters: our convention, so no axis conversion, PLAN 2).
//!
//! What is read: the default scene's nodes, their transforms applied down the tree, every
//! triangle primitive's positions, normals, first texture coordinates and indices, and its
//! material's base color factor, `KHR_texture_transform` scale and (milestone 10) **base
//! color texture**: an image file named by a URI relative to the `.glb` (resolved to an asset
//! key: the test props' way, D4 (ii)), or a PNG inside the `.glb` (a Blender export's way).
//! Primitives sharing a material become one **submesh** (D18 (a)), in the order their
//! materials first appear.
//!
//! Since milestone 11 (scope item 1, D1) a material's **alpha** is read too: `alphaMode`
//! (`OPAQUE`; `MASK` with its `alphaCutoff`, 0.5 when absent; `BLEND` drawn as `MASK` at 0.5,
//! logged: Blender exports a leaf whose texture's alpha is wired straight to the shader as
//! `BLEND`), `doubleSided`, and the base color factor's alpha.
//!
//! What the game does not use yet is **skipped with a line in the log** (naming the
//! animation, material or mesh) (other UV sets, vertex colors, skins, animations, cameras,
//! metallic-roughness, normal, occlusion and emissive textures, a base color texture on
//! another UV set); what it cannot read is **refused** with an error naming the file: a
//! primitive that is not triangles, a primitive without normals (glTF asks a reader to compute
//! flat ones: refusing is this cooker's deliberate subset, D3 (i)), an alpha cutoff outside 0
//! to 1 (glTF's schema allows one above 1, a fully transparent material: a content mistake far
//! more often than an intent, so this cooker's subset refuses it, D1 (x)), a base color
//! factor's alpha outside 0 to 1, a buffer outside the `.glb`, an image URI that is not a
//! relative path inside the asset root, an embedded image that is not PNG.
//!
//! **A mirroring transform** (a negative determinant: an odd number of negative scales)
//! turns triangles inside out: glTF says their winding is then reversed, so the importer
//! swaps two corners of each, and transforms normals by the inverse transpose (which keeps
//! them perpendicular to the surface under any scale) and normalizes them.

use std::fmt;

use glam::{Mat3, Mat4, Vec3};
use gltf::Semantic;
use rol_cooked::{CookedMaterial, MaterialAlpha, MeshVertex};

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
    /// Its base color texture's image (milestone 10).
    pub base_color_texture: Option<ImportedImage>,
    /// The base color factor's alpha (milestone 11).
    pub alpha_factor: f32,
    /// How its alpha is drawn (milestone 11).
    pub alpha: MaterialAlpha,
    pub double_sided: bool,
}

impl ImportedMaterial {
    pub(crate) fn cooked(&self, base_color: Option<String>, source: u64) -> CookedMaterial {
        CookedMaterial {
            tint: self.tint,
            uv_scale: self.uv_scale,
            base_color,
            alpha_factor: self.alpha_factor,
            alpha: self.alpha,
            double_sided: self.double_sided,
            source,
        }
    }
}

/// A base color texture's image as imported (milestone 10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportedImage {
    /// A file under the asset root, by its key: the image's URI resolved from the `.glb`'s
    /// folder (`../textures/prop-bark.png` from `props/tree.glb` is `textures/prop-bark.png`).
    File(String),
    /// A PNG inside the `.glb`: its name (a key part) and its bytes.
    Embedded { name: String, png: Vec<u8> },
}

/// The asset key an image's `uri` names, relative to the file `file` (a key itself): its
/// folder's components, then the URI's, `.` dropped and `..` going up. Refused: a URI with a
/// scheme (`data:`, `http:`), absolute, percent-encoded or going above the root.
pub fn resolve_uri(file: &str, uri: &str) -> Result<String, String> {
    let refused = |why: &str| Err(format!("image URI {uri:?} {why}"));
    if uri.is_empty() || uri.starts_with(['/', '\\']) {
        return refused("is not a relative path");
    }
    if uri.contains(':') {
        return refused("has a scheme or a drive: only files next to the .glb are read");
    }
    if uri.contains(['%', '\\']) {
        return refused("is percent-encoded or has a '\\': not supported");
    }
    let mut parts: Vec<&str> = file.split('/').collect();
    parts.pop(); // the file's own name
    for part in uri.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return refused("goes above the asset root");
                }
            }
            part => parts.push(part),
        }
    }
    Ok(parts.join("/"))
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
            let (mut vertices, mut indices) =
                read_primitive_geometry(&primitive, blob, file, &name)?;
            let first = u32::try_from(imported.vertices.len())
                .map_err(|_| refuse("more than 2^32 vertices".to_owned()))?;
            if mirrored {
                for triangle in indices.as_chunks_mut::<3>().0 {
                    triangle.swap(1, 2);
                }
            }
            for vertex in &mut vertices {
                vertex.position = transform
                    .transform_point3(Vec3::from(vertex.position))
                    .to_array();
                vertex.normal = (normal_matrix * Vec3::from(vertex.normal))
                    .normalize_or_zero()
                    .to_array();
            }
            imported.vertices.extend(vertices);
            let material = primitive.material();
            let submesh = match submesh_of.iter().find(|(key, _)| *key == material.index()) {
                Some(&(_, submesh)) => submesh,
                None => {
                    let submesh = imported.submeshes.len();
                    submesh_of.push((material.index(), submesh));
                    imported
                        .submeshes
                        .push((read_material(&material, blob, file)?, Vec::new()));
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

/// Read the mesh-local attributes common to static and skinned primitives.
pub(crate) fn read_primitive_geometry(
    primitive: &gltf::Primitive<'_>,
    blob: Option<&[u8]>,
    file: &str,
    name: &str,
) -> Result<(Vec<MeshVertex>, Vec<u32>), ImportError> {
    let refuse = |reason: String| ImportError {
        file: file.to_owned(),
        reason,
    };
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
    let positions: Vec<_> = reader
        .read_positions()
        .ok_or_else(|| refuse(format!("mesh {name:?} has a primitive without positions")))?
        .collect();
    let normals: Vec<_> = reader
        .read_normals()
        .ok_or_else(|| {
            refuse(format!(
                "mesh {name:?} has a primitive without normals (this cooker does not compute them)"
            ))
        })?
        .collect();
    let uvs: Vec<_> = reader
        .read_tex_coords(0)
        .map(|uvs| uvs.into_f32().collect())
        .unwrap_or_else(|| vec![[0.0; 2]; positions.len()]);
    if normals.len() != positions.len() || uvs.len() != positions.len() {
        return Err(refuse(format!(
            "mesh {name:?} has a primitive whose attributes have different counts"
        )));
    }
    let indices: Vec<_> = match reader.read_indices() {
        Some(indices) => indices.into_u32().collect(),
        None => {
            let count = u32::try_from(positions.len())
                .map_err(|_| refuse("more than 2^32 vertices".to_owned()))?;
            (0..count).collect()
        }
    };
    if !indices.len().is_multiple_of(3) {
        return Err(refuse(format!(
            "mesh {name:?} has a primitive of {} indices, not whole triangles",
            indices.len()
        )));
    }
    if let Some(&bad) = indices
        .iter()
        .find(|&&index| index as usize >= positions.len())
    {
        return Err(refuse(format!(
            "mesh {name:?} has index {bad} past its {} vertices",
            positions.len()
        )));
    }
    let vertices = positions
        .into_iter()
        .zip(normals)
        .zip(uvs)
        .map(|((position, normal), uv)| MeshVertex {
            position,
            normal,
            uv,
        })
        .collect();
    Ok((vertices, indices))
}

pub(crate) fn read_material(
    material: &gltf::Material,
    blob: Option<&[u8]>,
    file: &str,
) -> Result<ImportedMaterial, ImportError> {
    let refuse = |reason: String| ImportError {
        file: file.to_owned(),
        reason,
    };
    let pbr = material.pbr_metallic_roughness();
    let [r, g, b, alpha_factor] = pbr.base_color_factor();
    let uv_scale = pbr
        .base_color_texture()
        .and_then(|texture| texture.texture_transform())
        .map_or([1.0; 2], |transform| transform.scale());
    let name = match (material.name(), material.index()) {
        (Some(name), _) => key_part(name),
        (None, Some(index)) => format!("material-{index}"),
        (None, None) => "default".to_owned(),
    };
    if !(0.0..=1.0).contains(&alpha_factor) {
        return Err(refuse(format!(
            "material {name:?}'s base color factor has an alpha of {alpha_factor}, not 0 to 1"
        )));
    }
    let alpha = match material.alpha_mode() {
        gltf::material::AlphaMode::Opaque => MaterialAlpha::Opaque,
        gltf::material::AlphaMode::Mask => {
            // glTF's default; `gltf` does not validate it
            let cutoff = material.alpha_cutoff().unwrap_or(0.5);
            if !(0.0..=1.0).contains(&cutoff) {
                return Err(refuse(format!(
                    "material {name:?} has an alpha cutoff of {cutoff}: outside 0 to 1 it draws \
                     everything or nothing (this cooker's subset of glTF refuses it)"
                )));
            }
            MaterialAlpha::Mask { cutoff }
        }
        gltf::material::AlphaMode::Blend => {
            log::warn!(
                "{file}: material {name:?} is BLEND: drawn as MASK at a cutoff of 0.5 (the game \
                 has no alpha blending for meshes)"
            );
            MaterialAlpha::Mask { cutoff: 0.5 }
        }
    };
    let base_color_texture = match pbr.base_color_texture() {
        // on another UV set: skipped (the log says so)
        Some(info) if info.tex_coord() == 0 => {
            Some(read_image(&info.texture().source(), blob, file)?)
        }
        _ => None,
    };
    Ok(ImportedMaterial {
        name,
        tint: [r, g, b],
        uv_scale,
        base_color_texture,
        alpha_factor,
        alpha,
        double_sided: material.double_sided(),
    })
}

/// A texture's image: a file by its URI, or a PNG inside the `.glb`.
fn read_image(
    image: &gltf::Image,
    blob: Option<&[u8]>,
    file: &str,
) -> Result<ImportedImage, ImportError> {
    let refuse = |reason: String| ImportError {
        file: file.to_owned(),
        reason,
    };
    match image.source() {
        gltf::image::Source::Uri { uri, .. } => resolve_uri(file, uri)
            .map(ImportedImage::File)
            .map_err(refuse),
        gltf::image::Source::View { view, mime_type } => {
            if mime_type != "image/png" {
                return Err(refuse(format!(
                    "image {} is {mime_type:?}: only PNG images are read",
                    image.index()
                )));
            }
            let bytes = blob
                .and_then(|blob| blob.get(view.offset()..view.offset() + view.length()))
                .ok_or_else(|| {
                    refuse(format!(
                        "image {}'s bytes are not in the .glb",
                        image.index()
                    ))
                })?;
            let name = image
                .name()
                .map_or_else(|| format!("image-{}", image.index()), key_part);
            Ok(ImportedImage::Embedded {
                name,
                png: bytes.to_vec(),
            })
        }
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
    ] {
        if count > 0 {
            skipped.push(format!("{count} {what}"));
        }
    }
    for material in document.materials() {
        let name = material.name().unwrap_or("unnamed");
        let pbr = material.pbr_metallic_roughness();
        for (what, present) in [
            (
                "base color texture on another UV set",
                pbr.base_color_texture()
                    .is_some_and(|info| info.tex_coord() != 0),
            ),
            (
                "metallic-roughness texture",
                pbr.metallic_roughness_texture().is_some(),
            ),
            ("normal texture", material.normal_texture().is_some()),
            ("occlusion texture", material.occlusion_texture().is_some()),
            ("emissive texture", material.emissive_texture().is_some()),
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
            .map(|&name| GlbMaterial::opaque(name, [0.5, 0.25, 0.125, 1.0], None))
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

    /// What the game does not use yet is listed for the log, not refused. Changed by design
    /// (milestone 11): the alpha mode and the double-sidedness are read now, no longer listed.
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
        // changed by design (milestone 10): a base color texture is read now, its image by its
        // URI; one on another UV set is skipped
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
                    tex_coord: 1,
                    extensions: None,
                    extras: Default::default(),
                });
        });
        let gltf = gltf::Gltf::from_slice(&bytes).expect("valid");
        let skipped = skipped(&gltf.document);
        assert_eq!(
            skipped,
            [
                "material \"leaves\"'s base color texture on another UV set",
                "mesh \"thing\"'s UV set 1",
            ]
        );
        let mesh = import_glb(&bytes, "n.glb").expect("imports");
        assert!(
            mesh.submeshes
                .iter()
                .all(|(material, _)| material.base_color_texture.is_none())
        );
    }

    /// `[check: gltf texture import tests]`: an image's URI is resolved from the `.glb`'s
    /// folder to an asset key; one that could leave the root, or is not a plain relative path,
    /// is refused.
    #[test]
    fn image_uris_resolve_to_keys_inside_the_root() {
        assert_eq!(
            resolve_uri("props/tree.glb", "../textures/prop-bark.png"),
            Ok("textures/prop-bark.png".to_owned())
        );
        assert_eq!(
            resolve_uri("props/tree.glb", "bark.png"),
            Ok("props/bark.png".to_owned())
        );
        assert_eq!(
            resolve_uri("a.glb", "./images/./b.png"),
            Ok("images/b.png".to_owned())
        );
        for (uri, why) in [
            ("../../x.png", "above the asset root"),
            ("data:image/png;base64,AAAA", "scheme"),
            ("C:/x.png", "scheme"),
            ("/etc/x.png", "relative"),
            ("bark%20a.png", "percent"),
            ("", "relative"),
        ] {
            let error = resolve_uri("props/tree.glb", uri).expect_err(uri);
            assert!(error.contains(why), "{uri}: {error}");
        }
    }

    /// `[check: gltf texture import tests]`: a base color texture by URI and one embedded as
    /// PNG are read into the material; an embedded image that is not PNG is refused naming
    /// the file.
    #[test]
    fn base_color_textures_are_read_by_uri_and_embedded() {
        let png = crate::png_image::encode_rgba_png(4, 4, &[9; 64]);
        let mut materials = materials();
        materials[0].base_color_texture =
            Some(crate::glb::GlbImage::Uri("../textures/b.png".into()));
        materials[1].base_color_texture = Some(crate::glb::GlbImage::Embedded {
            name: "Leaf Cluster".into(),
            png: png.clone(),
        });
        let bytes = write_glb(&GlbScene {
            materials,
            meshes: vec![GlbMesh {
                name: "thing".into(),
                primitives: vec![triangle(0), triangle(1)],
            }],
            nodes: vec![GlbNode::of_mesh("n", 0)],
            roots: vec![0],
        });
        let mesh = import_glb(&bytes, "props/thing.glb").expect("imports");
        assert_eq!(
            mesh.submeshes[0].0.base_color_texture,
            Some(ImportedImage::File("textures/b.png".into()))
        );
        assert_eq!(
            mesh.submeshes[1].0.base_color_texture,
            Some(ImportedImage::Embedded {
                name: "leaf-cluster".into(),
                png
            })
        );
        let gltf = gltf::Gltf::from_slice(&bytes).expect("valid");
        assert!(
            skipped(&gltf.document).is_empty(),
            "{:?}",
            skipped(&gltf.document)
        );
        let jpeg = with_json(&bytes, |root| {
            root.images[1].mime_type = Some(json::image::MimeType("image/jpeg".into()));
        });
        let error = import_glb(&jpeg, "props/thing.glb").expect_err("not PNG");
        assert!(
            error.to_string().contains("props/thing.glb") && error.reason.contains("only PNG"),
            "{error}"
        );
        let outside = with_json(&bytes, |root| {
            root.images[0].uri = Some("../../../x.png".into());
        });
        let error = import_glb(&outside, "props/thing.glb").expect_err("outside");
        assert!(error.reason.contains("above the asset root"), "{error}");
    }

    #[test]
    fn names_become_key_parts() {
        assert_eq!(key_part("Bark Brown"), "bark-brown");
        assert_eq!(key_part("  Leaves!! "), "leaves");
        assert_eq!(key_part("Écorce"), "corce");
        assert_eq!(key_part("***"), "unnamed");
    }

    /// `[check: gltf alpha import tests]` (milestone 11, D1): `MASK` with its cutoff and with
    /// glTF's default of 0.5, `OPAQUE`, `BLEND` drawn as `MASK` at 0.5, `doubleSided` and the
    /// base color factor's alpha are read; a cutoff above 1 or below 0, and a factor's alpha
    /// outside 0 to 1, are refused naming the file.
    #[test]
    fn alpha_modes_cutoffs_and_sides_are_read() {
        let bytes = scene(
            vec![triangle(0), triangle(1)],
            vec![GlbNode::of_mesh("n", 0)],
        );
        let edit = |edit: &dyn Fn(&mut json::Material)| {
            with_json(&bytes, |root| edit(&mut root.materials[1]))
        };
        let mode = |mode| json::validation::Checked::Valid(mode);
        let leaves = |bytes: &[u8]| {
            import_glb(bytes, "props/thing.glb")
                .expect("imports")
                .submeshes[1]
                .0
                .clone()
        };
        let opaque = leaves(&bytes);
        assert_eq!(
            (opaque.alpha, opaque.double_sided, opaque.alpha_factor),
            (MaterialAlpha::Opaque, false, 1.0)
        );
        let masked = leaves(&edit(&|material| {
            material.alpha_mode = mode(json::material::AlphaMode::Mask);
            material.alpha_cutoff = Some(json::material::AlphaCutoff(0.3));
            material.double_sided = true;
            material.pbr_metallic_roughness.base_color_factor.0[3] = 0.75;
        }));
        assert_eq!(masked.alpha, MaterialAlpha::Mask { cutoff: 0.3 });
        assert!(masked.double_sided);
        assert_eq!(masked.alpha_factor, 0.75);
        let default = leaves(&edit(&|material| {
            material.alpha_mode = mode(json::material::AlphaMode::Mask);
        }));
        assert_eq!(default.alpha, MaterialAlpha::Mask { cutoff: 0.5 });
        let blend = leaves(&edit(&|material| {
            material.alpha_mode = mode(json::material::AlphaMode::Blend);
        }));
        assert_eq!(blend.alpha, MaterialAlpha::Mask { cutoff: 0.5 });
        let refused = |bytes: Vec<u8>, text: &str| {
            let error = import_glb(&bytes, "props/thing.glb").expect_err(text);
            let message = error.to_string();
            assert!(
                message.contains("props/thing.glb") && message.contains(text),
                "{message}"
            );
        };
        refused(
            edit(&|material| {
                material.alpha_mode = mode(json::material::AlphaMode::Mask);
                material.alpha_cutoff = Some(json::material::AlphaCutoff(1.5));
            }),
            "alpha cutoff of 1.5",
        );
        refused(
            edit(&|material| {
                material.alpha_mode = mode(json::material::AlphaMode::Mask);
                material.alpha_cutoff = Some(json::material::AlphaCutoff(-0.5));
            }),
            "alpha cutoff of -0.5",
        );
        refused(
            edit(&|material| {
                material.pbr_metallic_roughness.base_color_factor.0[3] = 2.0;
            }),
            "an alpha of 2",
        );
    }
}
