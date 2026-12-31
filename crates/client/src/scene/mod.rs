//! Layer 3, presentation: what the world looks like (docs/CONVENTIONS.md, section 7.1).
//!
//! For now the test scene: a region of terrain streamed in cells (milestones 5 and 7), the
//! cubes of milestone 2 standing on its flat area, a spinning cube 8 km from the origin (the far-origin view),
//! the character walking on the ground and its chase camera (milestone 6), their debug
//! shapes, and the cameras that look at them. Later this is where the visual mirrors of
//! server entities live. No GPU types here: the scene hands plain render data
//! ([`MeshInstance`], and the terrain's nodes chosen by [`lod`]) to the renderer.
//!
//! Its shapes are a **mesh table**, like the material table: the cube (mesh 0), the
//! character's capsule (mesh 1) and the leaf card (mesh 2, milestone 11), registered by the
//! application layer in that order.
//!
//! The **leaf card** (milestone 11, build step 1) stands near the cubes, facing the main view:
//! one quad textured with the leaf texture, its material **masked** (the texture's alpha cuts
//! it at a cutoff), so it shows leaves with the ground behind them.
//!
//! What each object looks like is a row of the scene's **material table**: a
//! texture named by its asset key, a tint and a UV scale. An object names its
//! material by id, the row's index, so the scene is built without a renderer; at
//! startup the application layer loads the textures and registers the table with
//! the renderer in order, which gives every row exactly that id.
//!
//! Everything here is plain data driven by a time in seconds, so the window (clock
//! time) and the verification mode (fixed time step) show exactly the same scene
//! for the same time.

pub mod animated_actors;
pub mod animation;
pub mod batch;
pub mod camera;
pub mod character;
pub mod character_study;
pub mod effects;
pub mod far_props;
pub mod lod;
pub mod mirror;
pub mod predicted;
pub mod projectiles;
pub mod props;
pub mod shadows;
pub mod terrain;

use glam::{Mat4, Vec2, Vec3};
use rol_world::{CellCoord, CellRect, Heightmap, LoadedCells, RegionGrid};

pub use camera::{Cameras, ChaseCamera, OrbitCamera, ViewMode};
pub use character::OfflineCharacter;
pub use mirror::Mirrors;
pub use terrain::{CellShown, TerrainDescription};

use crate::debug::DebugLines;
use crate::render::shadow::{DepthBias, ShadowSettings};
use crate::render::{
    AlphaMode, Bounds, Fog, Lighting, MaterialId, MeshData, MeshId, MeshInstance, Sky,
    transformed_bounds,
};

// Indices into `Scene::objects`, and into `Scene::materials` (one material each). The
// slab of milestones 2 to 4 is gone: the terrain is the ground now.
pub const BURIED_CUBE: usize = 0;
pub const PILLAR: usize = 1;
pub const SPINNING_CUBE: usize = 2;
pub const FAR_CUBE: usize = 3;
const OBJECT_COUNT: usize = 4;
/// The character's material: the row after the objects'.
pub const CHARACTER_MATERIAL: usize = OBJECT_COUNT;
/// The leaf card's material (milestone 11): the row after the character's.
pub const LEAF_CARD_MATERIAL: usize = CHARACTER_MATERIAL + 1;
const RETALIATING_MATERIAL: usize = LEAF_CARD_MATERIAL + 1;
const AGGRESSIVE_MATERIAL: usize = RETALIATING_MATERIAL + 1;
const COIN_MATERIAL: usize = AGGRESSIVE_MATERIAL + 1;
const PROJECTILE_MATERIALS: usize = COIN_MATERIAL + 1;

fn projectile_material(visual: projectiles::ProjectileVisual) -> MaterialId {
    material_id(PROJECTILE_MATERIALS + visual as usize)
}

/// The mesh table's rows: the 2 m cube every test object is made of, and the character's
/// capsule.
pub const CUBE_MESH: MeshId = MeshId::from_index(0);
pub const CAPSULE_MESH: MeshId = MeshId::from_index(1);
/// The leaf card's quad (milestone 11).
pub const CARD_MESH: MeshId = MeshId::from_index(2);
pub const COIN_PICK_RADIUS: f32 = 0.22;
pub const COIN_PICK_HEIGHT: f32 = 0.18;

/// A provisional corpse rests low enough that the coin pile is visible above it.
pub fn corpse_instance(mut actor: MeshInstance, dead: bool) -> MeshInstance {
    if dead {
        actor.model *= Mat4::from_scale(Vec3::new(1.0, 0.08, 1.0));
    }
    actor
}

/// The provisional ground-drop representation until items have their own models.
pub fn coin_instance(at: Vec3) -> MeshInstance {
    MeshInstance {
        mesh: CUBE_MESH,
        model: Mat4::from_translation(at + Vec3::Y * (COIN_PICK_HEIGHT * 0.5))
            * Mat4::from_scale(Vec3::new(0.13, COIN_PICK_HEIGHT * 0.5, 0.13)),
        material: material_id(COIN_MATERIAL),
    }
}

/// A monster's provisional capsule, chosen by the kind's visual id (milestone 15, D3).
#[derive(Debug, Clone, Copy)]
pub struct MonsterLook {
    animated: animated_actors::Look,
    material: MaterialId,
    scale: Vec3,
}

impl MonsterLook {
    pub fn new(visual_id: u16, radius: f32) -> Option<Self> {
        let (animated, material) = match visual_id {
            1 => (animated_actors::Look::Mossback, RETALIATING_MATERIAL),
            2 => (animated_actors::Look::Guard, AGGRESSIVE_MATERIAL),
            _ => return None,
        };
        let width = radius / character::CHARACTER_RADIUS;
        Some(Self {
            animated,
            material: material_id(material),
            scale: Vec3::new(width, 1.2 / character::CHARACTER_HEIGHT, width),
        })
    }

    pub fn animated(self) -> animated_actors::Look {
        self.animated
    }

    pub fn shape(self) -> (f32, f32) {
        (
            self.scale.x * character::CHARACTER_RADIUS,
            self.scale.y * character::CHARACTER_HEIGHT,
        )
    }

    pub fn instance(self, at: Vec3) -> MeshInstance {
        MeshInstance {
            mesh: CAPSULE_MESH,
            model: Mat4::from_translation(at) * Mat4::from_scale(self.scale),
            material: self.material,
        }
    }
}

/// Entry distance of a ray into an upright selection cylinder, including its caps.
pub fn actor_hit(eye: Vec3, direction: Vec3, feet: Vec3, radius: f32, height: f32) -> Option<f32> {
    let relative = eye - feet;
    let horizontal = Vec2::new(relative.x, relative.z);
    let heading = Vec2::new(direction.x, direction.z);
    let a = heading.length_squared();
    let c = horizontal.length_squared() - radius * radius;
    let (near, far) = if a == 0.0 {
        if c > 0.0 {
            return None;
        }
        (f32::NEG_INFINITY, f32::INFINITY)
    } else {
        let b = horizontal.dot(heading);
        let discriminant = b * b - a * c;
        if discriminant < 0.0 {
            return None;
        }
        let root = discriminant.sqrt();
        ((-b - root) / a, (-b + root) / a)
    };
    let (bottom, top) = if direction.y == 0.0 {
        if !(0.0..=height).contains(&relative.y) {
            return None;
        }
        (f32::NEG_INFINITY, f32::INFINITY)
    } else {
        let bottom = -relative.y / direction.y;
        let top = (height - relative.y) / direction.y;
        (bottom.min(top), bottom.max(top))
    };
    let enter = near.max(bottom).max(0.0);
    (enter <= far.min(top)).then_some(enter)
}

// Texture asset keys: logical names, resolved to files by the application layer.
/// Milestone 4's ground texture: the terrain's first layer, named by the region's manifest
/// since milestone 9 (D17 (a)); the scene's tests and the texture generator still name it.
#[cfg(test)]
pub const GROUND_TEXTURE: &str = "textures/ground.png";
pub const TEST_TEXTURE: &str = "textures/test-quadrants.png";
pub const TILES_TEXTURE: &str = "textures/tiles.png";
/// The leaf texture (milestone 11): leaves on transparent texels.
pub const LEAVES_TEXTURE: &str = "textures/leaves.png";

/// Where the leaf card's material cuts the leaf texture (milestone 11): glTF's default. The
/// cooker cooks the texture for this cutoff (`rol_assets::texture_cook::LEAF_CARD_CUTOFF`, a
/// test checks they agree).
pub const LEAF_CARD_CUTOFF: f32 = 0.5;
/// The leaf card's size (meters, square) and where it stands: on the flat area, its face
/// turned towards the main view's camera.
pub const LEAF_CARD_SIZE: f32 = 1.6;
pub const LEAF_CARD_POSITION: Vec3 = Vec3::new(-1.0, 0.0, 4.5);
const LEAF_CARD_YAW: f32 = 1.0;

/// The far-origin test object, 8 km from the origin. Neither coordinate is round,
/// so both carry the rounding of large floats.
pub const FAR_CUBE_CENTER: Vec3 = Vec3::new(5000.0, 2.0, -6245.0);
const SPINNING_CUBE_CENTER: Vec3 = Vec3::new(0.0, 2.2, 0.0);
const SPINNING_CUBE_SCALE: f32 = 0.8;

pub const AXES_LENGTH: f32 = 3.0;
// Colors, linear RGB.
pub const BOX_COLOR: Vec3 = Vec3::new(1.0, 0.85, 0.1);
pub const SPHERE_COLOR: Vec3 = Vec3::new(0.2, 0.9, 1.0);
// Material tints, linear RGB.
pub const BURIED_CUBE_COLOR: Vec3 = Vec3::new(0.80, 0.55, 0.30);
pub const FAR_CUBE_COLOR: Vec3 = Vec3::new(0.15, 0.65, 0.70);
pub const SPINNING_CUBE_TINT: Vec3 = Vec3::new(0.85, 0.25, 0.20);
/// The character's capsule: a violet no terrain layer, test object or debug shape has, so
/// the acceptance tests can find it.
pub const CHARACTER_COLOR: Vec3 = Vec3::new(0.45, 0.15, 0.95);

/// One row of the material table: what a surface is made of. The texture is named
/// by its asset key (the renderer never sees keys); `None` is a flat color, the tint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaterialDescription {
    pub texture: Option<&'static str>,
    /// Linear RGB, multiplies the texture.
    pub tint: Vec3,
    /// How many times the texture repeats across a face.
    pub uv_scale: Vec2,
    /// Whether the texture's alpha cuts the surface (milestone 11).
    pub alpha: AlphaMode,
    /// Whether its back faces show too, lit with the normal reversed (milestone 11).
    pub double_sided: bool,
}

impl MaterialDescription {
    const fn flat(tint: Vec3) -> Self {
        Self {
            texture: None,
            tint,
            uv_scale: Vec2::ONE,
            alpha: AlphaMode::Opaque,
            double_sided: false,
        }
    }

    const fn textured(texture: &'static str, tint: Vec3, uv_scale: f32) -> Self {
        Self {
            texture: Some(texture),
            tint,
            uv_scale: Vec2::splat(uv_scale),
            alpha: AlphaMode::Opaque,
            double_sided: false,
        }
    }

    /// A texture cut by its alpha at `cutoff`, both faces shown (milestone 11: a leaf card).
    const fn masked(texture: &'static str, cutoff: f32) -> Self {
        Self {
            texture: Some(texture),
            tint: Vec3::ONE,
            uv_scale: Vec2::ONE,
            alpha: AlphaMode::Mask { cutoff },
            double_sided: true,
        }
    }
}

/// The id of the `index`-th row of the material table.
pub fn material_id(index: usize) -> MaterialId {
    MaterialId::from_index(index as u32)
}

/// Every object is the 2 m cube reshaped by its model matrix (world space).
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    /// While the scene is this simple it holds render data directly, and the
    /// frame's extract step only borrows it (docs/CONVENTIONS.md, section 7.1). Only the
    /// test cubes: the character is not one of them (the debug boxes and the acceptance
    /// tests treat every object as a cube).
    pub objects: Vec<MeshInstance>,
    /// The leaf card (milestone 11): a masked material on a quad.
    pub leaf_card: MeshInstance,
    /// The material table: a `MaterialId` is an index into it.
    pub materials: Vec<MaterialDescription>,
    /// The mesh table: a `MeshId` is an index into it.
    pub meshes: Vec<MeshData>,
    /// The character walking on the ground (milestone 6).
    pub character: OfflineCharacter,
    /// The ground of the cells loaded now (milestone 7): what the character walks on, and
    /// what the mouse ray, the chase camera and the tests ask where the ground is. Until the
    /// application streams the region in (before the first frame), one flat placeholder
    /// cell under the spawn point.
    pub ground: LoadedCells,
    pub lighting: Lighting,
    /// The sky behind everything (milestone 8, D9 (a)): provisional values, tuned with the
    /// owner.
    pub sky: Sky,
    /// The haze fading distant terrain and meshes into the sky (milestone 8, D10 (b) with
    /// (b2)): provisional values, tuned with the owner.
    pub fog: Fog,
    /// The sun's cascaded shadows (milestone 12): the seed of a quality setting, as R0 and the
    /// fog are.
    pub shadows: ShadowSettings,
}

/// The shadows' reach when no prop kind has an impostor (milestone 12, D1: otherwise the reach
/// follows the smallest impostor distance).
pub const SHADOW_REACH_WITHOUT_IMPOSTORS: f32 = 200.0;

impl Default for Scene {
    fn default() -> Self {
        // one material per object, at the same index
        let mut objects: [MeshInstance; OBJECT_COUNT] = std::array::from_fn(|index| MeshInstance {
            mesh: CUBE_MESH,
            model: Mat4::IDENTITY,
            material: material_id(index),
        });
        let mut materials = [MaterialDescription::flat(Vec3::ONE); OBJECT_COUNT];
        // `translation * rotation * scale` reads right to left: scale first, then
        // rotate, then move into place.

        // half sunk into the terrain's flat area: the depth buffer cuts it exactly at y = 0
        objects[BURIED_CUBE].model =
            Mat4::from_translation(Vec3::new(3.5, 0.4, -1.5)) * Mat4::from_rotation_y(0.5);
        materials[BURIED_CUBE] = MaterialDescription::flat(BURIED_CUBE_COLOR);
        // non-uniform scale: tests the normal matrix; the test texture shows
        // whether textures are upright, not mirrored and decoded from sRGB
        objects[PILLAR].model = Mat4::from_translation(Vec3::new(-3.0, 2.0, 1.0))
            * Mat4::from_scale(Vec3::new(0.5, 2.0, 0.5));
        materials[PILLAR] = MaterialDescription::textured(TEST_TEXTURE, Vec3::ONE, 1.0);
        // the spinning cubes get their transforms from `set_time`; a tinted pattern
        materials[SPINNING_CUBE] =
            MaterialDescription::textured(TILES_TEXTURE, SPINNING_CUBE_TINT, 1.0);
        materials[FAR_CUBE] = MaterialDescription::flat(FAR_CUBE_COLOR);

        let ground = placeholder_ground();
        let mut materials = materials.to_vec();
        materials.push(MaterialDescription::flat(CHARACTER_COLOR));
        materials.push(MaterialDescription::masked(
            LEAVES_TEXTURE,
            LEAF_CARD_CUTOFF,
        ));
        materials.push(MaterialDescription::flat(Vec3::new(0.36, 0.13, 0.085)));
        materials.push(MaterialDescription::flat(Vec3::new(0.54, 0.055, 0.035)));
        materials.push(MaterialDescription::flat(Vec3::new(0.83, 0.56, 0.11)));
        materials.push(MaterialDescription::flat(Vec3::new(1.0, 0.74, 0.20)));
        materials.push(MaterialDescription::flat(Vec3::new(0.26, 0.81, 1.0)));
        materials.push(MaterialDescription::flat(Vec3::new(1.0, 0.29, 0.10)));
        let mut scene = Self {
            objects: objects.to_vec(),
            leaf_card: MeshInstance {
                mesh: CARD_MESH,
                model: Mat4::from_translation(LEAF_CARD_POSITION)
                    * Mat4::from_rotation_y(LEAF_CARD_YAW),
                material: material_id(LEAF_CARD_MATERIAL),
            },
            materials,
            meshes: vec![
                MeshData::cube(),
                MeshData::capsule(character::CHARACTER_HEIGHT, character::CHARACTER_RADIUS),
                MeshData::card(LEAF_CARD_SIZE, LEAF_CARD_SIZE),
            ],
            character: OfflineCharacter::spawn(&ground)
                .expect("the placeholder is under the spawn"),
            ground,
            // a warm sun from above, a cool sky and a dark ground bounce
            lighting: Lighting {
                direction_to_sun: Vec3::new(0.5, 1.0, 0.35).normalize(),
                sun_color: Vec3::new(1.0, 0.95, 0.85),
                ambient_sky: Vec3::new(0.22, 0.26, 0.34),
                ambient_ground: Vec3::new(0.10, 0.08, 0.06),
            },
            // stylized and soft (DESIGN 14): a periwinkle zenith, a pale horizon, a muted
            // blue-gray below it, a warm glow around the sun; green kept above half of
            // blue so no sky pixel passes for the blue axis
            sky: Sky {
                zenith: Vec3::new(0.26, 0.42, 0.78),
                horizon: Vec3::new(0.50, 0.66, 0.82),
                below: Vec3::new(0.22, 0.27, 0.32),
                sun_glow: Vec3::new(0.45, 0.35, 0.20),
                glow_exponent: 12.0,
            },
            // a haze about 30% thick 1 km away at height 0, halving every 35 m up, and
            // complete 3.9 km away: the 8 km region's edge seen from its middle is fogged
            fog: Fog {
                density: 0.00035,
                falloff: 0.02,
                end: 3900.0,
            },
            // D2 (a): three cascades of 2048 texels, the practical split at 0.75; D3 (b): Castaño's
            // 5 x 5 kernel, a band of a tenth of each sphere; D4: a small slope-scaled bias,
            // clamped, and a normal offset; D1: the reach follows the impostor distance, the
            // shadows fading over the props' last tenth before it
            shadows: ShadowSettings {
                cascades: 3,
                resolution: 2048,
                split_lambda: 0.75,
                filter_size: 5,
                blend_share: 0.1,
                normal_offset: 0.6,
                depth_bias: DepthBias {
                    constant: 0,
                    slope_scale: 1.5,
                    clamp: 0.002,
                },
                reach: None,
                fade_share: props::FADE_SHARE,
                stable: true,
            },
        };
        scene.set_time(0.0);
        scene
    }
}

/// Flat ground at height 0 over the cell of the spawn point, before the region is loaded:
/// a region of that one cell, since the real region's grid comes from its manifest, which
/// the application reads (milestone 9, D17 (a)).
fn placeholder_ground() -> LoadedCells {
    let spawn = CellCoord::new(0, 0);
    let grid = RegionGrid {
        extent: CellRect::new(spawn, 1, 1),
        cell_size: terrain::CELL_SIZE,
    };
    let mut ground = LoadedCells::new(grid);
    let flat = Heightmap::flat(
        terrain::SAMPLES_PER_SIDE,
        terrain::SAMPLE_SPACING,
        grid.corner(spawn),
        0.0,
    )
    .expect("a valid cell");
    ground
        .insert(spawn, flat)
        .expect("the spawn's cell is in the region");
    ground
}

fn spinning(center: Vec3, scale: f32, seconds: f32) -> Mat4 {
    Mat4::from_translation(center)
        * Mat4::from_rotation_y(seconds * 0.8)
        * Mat4::from_rotation_x(seconds * 0.5)
        * Mat4::from_scale(Vec3::splat(scale))
}

impl Scene {
    /// Moves the animated objects to where they are `seconds` after the start.
    pub fn set_time(&mut self, seconds: f32) {
        self.objects[SPINNING_CUBE].model =
            spinning(SPINNING_CUBE_CENTER, SPINNING_CUBE_SCALE, seconds);
        self.objects[FAR_CUBE].model = spinning(FAR_CUBE_CENTER, 1.0, seconds);
    }

    /// The world-space bounding box of an instance of one of the scene's meshes.
    pub fn bounds(&self, instance: &MeshInstance) -> Bounds {
        transformed_bounds(instance.model, self.meshes[instance.mesh.index()].bounds())
    }

    /// This frame's debug shapes: axes at the origin, a box around each cube and a
    /// sphere around the spinning one.
    pub fn draw_debug(&self, lines: &mut DebugLines) {
        lines.axes(Vec3::ZERO, AXES_LENGTH);
        for object in &self.objects {
            let (min, max) = self.bounds(object);
            lines.aabb(min, max, BOX_COLOR);
        }
        // a cube's corners are sqrt(3) from its center
        lines.sphere(
            SPINNING_CUBE_CENTER,
            SPINNING_CUBE_SCALE * 3.0_f32.sqrt(),
            SPHERE_COLOR,
        );
    }
}

/// The 8 corners of the 2 m cube in object space.
#[cfg(test)]
pub fn cube_corners() -> [Vec3; 8] {
    std::array::from_fn(|i| {
        Vec3::new(
            if i & 1 == 0 { -1.0 } else { 1.0 },
            if i & 2 == 0 { -1.0 } else { 1.0 },
            if i & 4 == 0 { -1.0 } else { 1.0 },
        )
    })
}

/// The axis-aligned bounding box (min, max) of the cube transformed by `model`: the
/// cube mesh's own bounds, moved ([`Scene::bounds`] for any mesh).
#[cfg(test)]
pub fn cube_bounds(model: Mat4) -> (Vec3, Vec3) {
    transformed_bounds(model, (Vec3::NEG_ONE, Vec3::ONE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_of_an_untransformed_cube_are_minus_one_to_one() {
        assert_eq!(cube_bounds(Mat4::IDENTITY), (Vec3::NEG_ONE, Vec3::ONE));
    }

    #[test]
    fn bounds_contain_a_rotated_cube() {
        let model = Mat4::from_translation(Vec3::new(5.0, 0.0, 0.0)) * Mat4::from_rotation_y(0.7);
        let (min, max) = cube_bounds(model);
        for corner in cube_corners() {
            let point = model.transform_point3(corner);
            assert!(point.cmpge(min - 1e-5).all() && point.cmple(max + 1e-5).all());
        }
        // a rotated cube's box is wider than the cube
        assert!(max.x - min.x > 2.0);
    }

    #[test]
    fn far_cube_is_8_km_from_the_origin() {
        let scene = Scene::default();
        let center = scene.objects[FAR_CUBE].model.transform_point3(Vec3::ZERO);
        assert!((center.length() - 8000.0).abs() < 1.0, "{center}");
    }

    #[test]
    fn every_object_names_a_material_of_the_table() {
        let scene = Scene::default();
        for (index, object) in scene.objects.iter().enumerate() {
            assert!(
                object.material.index() < scene.materials.len(),
                "object {index} has material {:?}, the table has {}",
                object.material,
                scene.materials.len()
            );
        }
        // the ids are the indices of the table
        assert_eq!(material_id(PILLAR).index(), PILLAR);
        assert_eq!(scene.objects[PILLAR].material, material_id(PILLAR));
    }

    /// Changed by design (milestone 5): the slab and its material left the table, so two
    /// materials have textures; the terrain's layers are textures named the same way. Changed
    /// by design (milestone 11): the leaf card's material is a third.
    #[test]
    fn textures_are_named_by_relative_keys_under_textures() {
        let scene = Scene::default();
        let keys: Vec<&str> = scene.materials.iter().filter_map(|m| m.texture).collect();
        assert_eq!(keys.len(), 3);
        for key in keys {
            assert!(
                key.starts_with("textures/") && key.ends_with(".png"),
                "{key}"
            );
        }
        // the cubes that milestone 3's tests check keep flat colors
        assert_eq!(scene.materials[BURIED_CUBE].texture, None);
        assert_eq!(scene.materials[FAR_CUBE].texture, None);
        assert_eq!(scene.materials[FAR_CUBE].tint, FAR_CUBE_COLOR);
    }

    /// Changed by design (milestone 7): the ground is the region's loaded cells; before they
    /// are streamed in, one flat placeholder cell under the spawn point.
    #[test]
    fn the_ground_is_a_flat_placeholder_until_the_region_is_loaded() {
        let scene = Scene::default();
        assert_eq!(scene.ground.len(), 1);
        assert_eq!(scene.ground.height(9.0, 13.0), Some(0.0));
        assert_eq!(scene.ground.height(-1.0, 13.0), None);
        // changed by design (milestone 9, D17 (a)): the region's grid is the manifest's, so
        // the placeholder is a region of its one cell
        assert_eq!(
            scene.ground.grid().extent,
            CellRect::new(CellCoord::new(0, 0), 1, 1)
        );
        // the test objects stand around the origin, on the flat area
        for index in [BURIED_CUBE, PILLAR, SPINNING_CUBE] {
            let center = scene.objects[index].model.transform_point3(Vec3::ZERO);
            assert!(
                center.x.abs() < 12.0 && center.z.abs() < 12.0,
                "{index}: {center}"
            );
        }
    }

    /// Changed by design (milestone 6): the character's flat material follows the objects'.
    /// The mesh table is the cube then the capsule, every object names a mesh of it, and a
    /// mesh's bounds are the box of its vertices. Changed by design (milestone 11): the leaf
    /// card's quad is the third mesh and its masked material the last row.
    #[test]
    fn meshes_are_the_cube_then_the_capsule() {
        let scene = Scene::default();
        assert_eq!(scene.meshes.len(), 3);
        assert_eq!(scene.meshes[CUBE_MESH.index()], MeshData::cube());
        assert!(scene.objects.iter().all(|object| object.mesh == CUBE_MESH));
        for object in &scene.objects {
            assert_eq!(scene.bounds(object), cube_bounds(object.model));
        }
        let (min, max) = scene.meshes[CAPSULE_MESH.index()].bounds();
        let size = max - min;
        assert!(
            (size - Vec3::new(0.7, 1.8, 0.7)).abs().max_element() < 1e-5,
            "{size}"
        );
        assert!(min.y.abs() < 1e-6, "its base is at the origin");
        assert_eq!(
            scene.materials[CHARACTER_MATERIAL],
            MaterialDescription::flat(CHARACTER_COLOR)
        );
        assert_eq!(scene.materials.len(), PROJECTILE_MATERIALS + 3);
    }

    /// The leaf card (milestone 11, build step 1): the card mesh with the leaf texture's
    /// masked material, at the cutoff the cooker cooks the texture for, standing on the flat
    /// area and facing the main view's camera.
    #[test]
    fn the_leaf_card_is_a_masked_quad_facing_the_main_view() {
        let scene = Scene::default();
        let card = scene.leaf_card;
        assert_eq!(card.mesh, CARD_MESH);
        assert_eq!(scene.meshes[CARD_MESH.index()], MeshData::card(1.6, 1.6));
        let material = scene.materials[card.material.index()];
        assert_eq!(material.texture, Some(LEAVES_TEXTURE));
        assert_eq!(
            material.alpha,
            AlphaMode::Mask {
                cutoff: rol_assets::texture_cook::LEAF_CARD_CUTOFF
            }
        );
        assert_eq!(LEAVES_TEXTURE, rol_assets::textures::LEAVES_TEXTURE);
        assert!(
            rol_assets::texture_cook::texture_uses().contains_key(LEAVES_TEXTURE),
            "the cooker cooks the leaf texture masked"
        );
        // facing the main camera: its front (+z turned) points towards the eye
        let eye = Cameras::default().main.eye();
        let front = card.model.transform_vector3(Vec3::Z);
        let to_eye = (eye - LEAF_CARD_POSITION).normalize();
        assert!(front.dot(to_eye) > 0.6, "{front} {to_eye}");
    }

    #[test]
    fn same_time_gives_the_same_scene() {
        let mut first = Scene::default();
        let mut second = Scene::default();
        first.set_time(1.5);
        second.set_time(0.3);
        second.set_time(1.5);
        assert_eq!(first, second);
    }

    /// `[check: sky and fog tests]` with the scene's own fog (review of PR #18): the region's
    /// edge seen from the spawn, at its nearest (about 4 083 m), is fully fogged whatever
    /// its height, so the edge never cuts the sky.
    #[test]
    fn the_scenes_fog_hides_the_regions_edge_from_the_spawn() {
        use crate::render::sky::fog_factor;
        let scene = Scene::default();
        let (low, high) = rol_assets::region::TEST_REGION.bounds();
        let spawn = character::SPAWN;
        let nearest = [
            spawn.x - low.x,
            high.x - spawn.x,
            spawn.y - low.y,
            high.y - spawn.y,
        ]
        .into_iter()
        .fold(f32::INFINITY, f32::min);
        assert!(nearest > 4000.0, "{nearest}");
        for eye_height in [2.0, 16.6, 60.0] {
            for rise in [-80.0, 0.0, 50.0, 300.0, 1000.0] {
                let factor = fog_factor(&scene.fog, eye_height, nearest, rise);
                assert!(
                    factor >= 0.99,
                    "eye {eye_height} m, rise {rise} m: the edge is only {factor} fogged"
                );
            }
        }
    }
}
