use std::sync::atomic::{AtomicU64, Ordering};

use rol_cooked::character::Role;

use super::*;
use crate::character_import::tests::{FILE, KIND, annotations, fixture_with_animations};
use crate::glb::{GlbImage, GlbMaterial, GlbMesh, GlbNode, GlbPrimitive, GlbScene, write_glb};
use crate::texture_cook::{cook_textures, plan_uses_for_materials};

fn setup() -> (PathBuf, PathBuf) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let root = std::env::temp_dir().join(format!(
        "rol-assets-characters-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let source = root.join("source");
    let cooked = root.join("cooked");
    let sample = std::fs::read(crate::asset_root().join("textures").join("leaves.png")).unwrap();
    write(&source, "textures/cape.png", &sample).unwrap();
    write(
        &source,
        FILE,
        &fixture_with_animations(&["First", "Second"], false),
    )
    .unwrap();
    write(
        &source,
        "characters/test-rig.character.json",
        annotations("First").as_bytes(),
    )
    .unwrap();
    (source, cooked)
}

#[test]
fn changing_only_annotations_recooks_the_character() {
    let (source, cooked) = setup();
    let load = || {
        cook_characters(&source, &cooked, false).unwrap();
        CookedCharacter::decode(&read(&cooked, &character_key(KIND)).unwrap()).unwrap()
    };
    let first = load();
    assert_eq!(first.clip(Role::Attack).source_name, "First");
    let changed = annotations("First")
        .replace(r#""attack": "First""#, r#""attack": "Second""#)
        .replace(r#""First": ["#, r#""Second": ["#);
    write(
        &source,
        "characters/test-rig.character.json",
        changed.as_bytes(),
    )
    .unwrap();
    let second = load();
    assert_ne!(first.mesh.source, second.mesh.source);
    assert_eq!(second.clip(Role::Attack).source_name, "Second");
    assert_eq!(
        second.clip(Role::Attack).markers,
        first.clip(Role::Attack).markers
    );
    assert_eq!(second.clip(Role::Idle).source_name, "First");
    assert_eq!(load().encode().unwrap(), second.encode().unwrap());
}

#[test]
fn character_materials_preserve_masked_texture_coverage() {
    let (source, cooked) = setup();
    let png = read(&source, "textures/cape.png").unwrap();
    write(&source, "textures/strap.png", &png).unwrap();
    let mut material = GlbMaterial::opaque(
        "Strap",
        [1.0; 4],
        Some(GlbImage::Uri("../../textures/strap.png".to_owned())),
    );
    material.alpha_cutoff = Some(0.45);
    let item = GlbScene {
        materials: vec![material],
        meshes: vec![GlbMesh {
            name: "Strap".to_owned(),
            primitives: vec![GlbPrimitive {
                material: 0,
                positions: vec![[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]],
                normals: vec![[0.0, 0.0, 1.0]; 3],
                uvs: vec![[0.0, 0.0], [0.0, 1.0], [1.0, 0.0]],
                indices: vec![0, 1, 2],
            }],
        }],
        nodes: vec![GlbNode::of_mesh("Strap", 0)],
        roots: vec![0],
    };
    write(&source, "characters/items/strap.glb", &write_glb(&item)).unwrap();
    let keys = cook_characters(&source, &cooked, false).unwrap();
    let planned = plan_uses_for_materials(&cooked, &[], &keys).unwrap();
    assert_eq!(
        planned["textures/cape.png"],
        TextureUse::Masked { cutoff: 0.5 }
    );
    assert_eq!(
        planned["textures/strap.png"],
        TextureUse::Masked { cutoff: 0.45 }
    );
    cook_textures(&source, &cooked, &planned, false).unwrap();
    for key in ["textures/cape.png", "textures/strap.png"] {
        let bytes = read(&cooked, &cooked_texture_key(key)).unwrap();
        assert_eq!(
            CookedTexture::decode(&bytes).unwrap().source,
            texture_stamp(&png, planned[key])
        );
    }
}
