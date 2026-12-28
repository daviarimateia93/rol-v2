//! **Cascaded shadow maps** (milestone 12): the math, as plain data with no GPU. The GPU side
//! (the shadow maps, the depth-only passes) is `super::gpu_shadow`; the lookup is in
//! common.wgsl, and the functions here marked "CPU twin" give the same answers.
//!
//! - **Shadow mapping**: the scene's depth is drawn once more as the sun sees it, into a
//!   **shadow map** (a depth texture). A point on screen is in shadow when something nearer
//!   to the sun covers it there: its depth seen from the sun is behind the one stored. The sun
//!   is so far away that its rays are parallel, so the projection is **orthographic** (no
//!   perspective): a box along the sun's direction.
//! - **Cascades**: one map over everything in view would spread its texels over hundreds of
//!   meters, blurring the shadows near the camera. So the view is split by depth into slices
//!   ([`split_distances`], the practical split: a blend of the logarithmic and the uniform
//!   split), and each slice gets its own map, a layer of one texture array: small texels near
//!   the camera, larger ones far away, where a texel covers as few pixels.
//! - **The stable fit** (D2 (i)): each cascade's box bounds the **sphere** around its slice
//!   ([`slice_sphere`]), whose size does not change as the camera turns, and its position is
//!   **snapped to whole texels** in the light's space of the world. So turning or moving the
//!   camera never moves a map's grid of texels against the world, and shadow edges do not
//!   crawl. The texel's size is rounded up to a multiple of [`TEXEL_QUANTUM`] (exact in
//!   binary), so it never wobbles in its last bits either.
//! - **Casters in front of the box** (D4 (i)): each box is stretched toward the sun up to the
//!   highest ground plus the tallest caster, so a hill or a tree between the sun and the slice
//!   still casts into it.
//! - **Precision far from the origin**: the boxes are found in the light's space of the world
//!   in `f64`, and each cascade's matrix is built relative to the render origin
//!   ([`Cascade::view_proj_from`]), so the GPU only sees small numbers, as the main view's
//!   (milestone 8).
//! - **The lookup** (D3 (b), (ii), (2)): a point reads the finest cascade whose box, less a
//!   margin for the filter, holds it ([`ShadowUniform::choose`]); near the box's edge (the
//!   blend band) the next cascade is read too and the two are mixed; the map is read by
//!   **percentage-closer filtering** (PCF: [`filter_taps`]); the point is first moved along its
//!   normal by about a texel (the **normal offset**, against acne), and the shadows fade out by
//!   the point's distance from the eye toward the **reach** ([`fade`]).

use bytemuck::{Pod, Zeroable};
#[cfg(test)]
use glam::Vec4;
use glam::{DMat4, DVec2, DVec3, DVec4, Mat4, Vec2, Vec3};

use super::viewpoint::{NEAR, Viewpoint};

/// The most cascades a frame may use: the size of the shader's arrays.
pub const MAX_CASCADES: usize = 4;
/// A texel's size is rounded up to a multiple of this (2^-12 m, a quarter of a millimeter):
/// exact in binary, so the grid's size is the same bits every frame.
pub const TEXEL_QUANTUM: f64 = 1.0 / 4096.0;
/// The lowest the sun may be for the stretch toward it (the sine of its elevation, about
/// 3°): a sun on the horizon would stretch the boxes without end.
const MIN_SUN_HEIGHT: f64 = 0.05;
/// The most a box is stretched toward the sun, in meters.
const MAX_STRETCH: f64 = 20_000.0;

/// The rasterizer's depth bias in the shadow passes (D4): pushes what a caster writes away
/// from the sun, so a surface does not shadow itself in stripes (acne). Pipeline state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DepthBias {
    /// In the depth format's smallest steps (D4: zero or minimal).
    pub constant: i32,
    /// Times the surface's slope in depth per texel: it grows with each cascade's texel by
    /// itself.
    pub slope_scale: f32,
    /// The most bias any fragment gets, in depth; used only where the adapter supports a
    /// clamp (`DownlevelFlags::DEPTH_BIAS_CLAMP`), 0 elsewhere.
    pub clamp: f32,
}

/// The shadows' settings (milestone 12): the scene's choice (`scene::Scene::shadows`), the
/// seed of a quality setting. The renderer only applies them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShadowSettings {
    /// Cascades, 1 to [`MAX_CASCADES`] (D2 (a): 3).
    pub cascades: u32,
    /// Texels per side of each cascade's map (D2 (a): 2048).
    pub resolution: u32,
    /// The split's blend: 0 uniform, 1 logarithmic (D2: 0.75).
    pub split_lambda: f32,
    /// The filter (D3 (b)): Castaño's kernel of this many texels per side, 3 or 5 (9 taps),
    /// or 2 for one hardware tap (a 2 x 2 PCF).
    pub filter_size: u32,
    /// The blend band at a box's edge, as a share of its sphere's radius (D3 (ii)).
    pub blend_share: f32,
    /// How far a receiver is moved along its normal before the lookup, in texels of the
    /// cascade it reads, per texel of the filter's radius (D4).
    pub normal_offset: f32,
    pub depth_bias: DepthBias,
    /// A reach of the scene's own, below the impostor distance (D1: `None` follows it).
    pub reach: Option<f32>,
    /// The share of the reach over which the shadows fade out (D1: the props' 10%, so they end
    /// over the trees' cross-fade).
    pub fade_share: f32,
    /// The stable fit (D2 (i)): each box snapped to whole texels of the light's space. `false`
    /// only to show what it prevents (`acceptance_shadows_hold_still_as_the_camera_moves`).
    pub stable: bool,
}

impl ShadowSettings {
    /// Texels the lookup may read around a point, beyond its own: half the filter's footprint
    /// and one more, and the normal offset. A point is read from a cascade only that far
    /// inside its box.
    pub fn margin_texels(&self) -> f32 {
        self.filter_size as f32 / 2.0 + 1.0 + self.offset_texels()
    }

    /// The normal offset in texels of the cascade read: per texel of the filter's radius.
    pub fn offset_texels(&self) -> f32 {
        self.normal_offset * self.filter_size as f32 / 2.0
    }

    /// The cascades used, within 1 to [`MAX_CASCADES`].
    pub fn cascade_count(&self) -> usize {
        (self.cascades as usize).clamp(1, MAX_CASCADES)
    }
}

/// Where a frame's shadows are fitted from: the view, the sun, how far shadows reach and how
/// high a caster can stand.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShadowView {
    pub viewpoint: Viewpoint,
    /// The image's width over its height.
    pub aspect_ratio: f32,
    /// Unit vector from the surface toward the sun.
    pub direction_to_sun: Vec3,
    /// Where the last cascade ends, in meters from the eye.
    pub reach: f32,
    /// The highest point any caster can reach (world height): the highest ground plus the
    /// tallest caster (D4 (i)).
    pub highest_shadow_caster: f32,
}

/// The light's axes: x horizontal, y up the light's view, z toward the sun (`x x y = z`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LightBasis {
    pub x: DVec3,
    pub y: DVec3,
    pub z: DVec3,
}

impl LightBasis {
    pub fn toward(direction_to_sun: Vec3) -> Self {
        let z = direction_to_sun.as_dvec3().normalize();
        // horizontal: up x z; straight up or down, +x
        let horizontal = DVec3::new(z.z, 0.0, -z.x);
        let x = if horizontal.length() > 1e-9 {
            horizontal.normalize()
        } else {
            DVec3::X
        };
        let y = z.cross(x);
        Self { x, y, z }
    }

    /// A world point in the light's space.
    pub fn of(&self, world: DVec3) -> DVec3 {
        DVec3::new(self.x.dot(world), self.y.dot(world), self.z.dot(world))
    }
}

/// One cascade: the slice of the view it covers and its box in the light's space.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Cascade {
    /// The slice of the view, in meters along the view direction.
    pub near: f32,
    pub far: f32,
    /// The slice's bounding sphere: its center (world) and radius.
    pub center: DVec3,
    pub radius: f64,
    /// Meters per texel: a multiple of [`TEXEL_QUANTUM`].
    pub texel: f64,
    /// Half the box's side, in meters: `texel x resolution / 2`.
    pub half_size: f64,
    /// The box's center in the light's x and y: on the texel grid.
    pub light_center: DVec2,
    /// The box along the sun, in the light's z: its end toward the sun, then its far end.
    pub light_depth: (f64, f64),
    pub basis: LightBasis,
    /// The blend band and the margin, in the box's clip units (its half side is 1).
    pub band: f32,
    pub margin: f32,
}

impl Cascade {
    /// The box's corner of lowest light x and y (for the tests): a whole number of texels from the light's
    /// origin, wherever the view is.
    #[cfg(test)]
    pub fn grid_origin(&self) -> DVec2 {
        self.light_center - DVec2::splat(self.half_size)
    }

    /// Positions measured from `origin` (the render origin) to the cascade's clip space: x and
    /// y from -1 to 1 across the box (y up the light's view), z the depth from 0 at the end
    /// toward the sun to 1 at the far end. Built in `f64`, the world-sized terms cancelled
    /// before the matrix is rounded to `f32`.
    pub fn view_proj_from(&self, origin: Vec3) -> Mat4 {
        let origin = origin.as_dvec3();
        let LightBasis { x, y, z } = self.basis;
        let half = self.half_size;
        let (toward_sun, far) = self.light_depth;
        let range = toward_sun - far;
        let rows = [
            (x / half).extend((x.dot(origin) - self.light_center.x) / half),
            (y / half).extend((y.dot(origin) - self.light_center.y) / half),
            (-z / range).extend((toward_sun - z.dot(origin)) / range),
            DVec4::W,
        ];
        DMat4::from_cols(rows[0], rows[1], rows[2], rows[3])
            .transpose()
            .as_mat4()
    }

    /// The world point's texel coordinate in the map (x right, y down, in texels) and depth,
    /// computed in `f64` from the world position: what the GPU's lookup approximates.
    #[cfg(test)]
    pub fn texel_of(&self, world: DVec3) -> (DVec2, f64) {
        let light = self.basis.of(world);
        let top = self.light_center.y + self.half_size;
        let (toward_sun, far) = self.light_depth;
        (
            DVec2::new(light.x - self.grid_origin().x, top - light.y) / self.texel,
            (toward_sun - light.z) / (toward_sun - far),
        )
    }
}

/// Where each cascade's slice ends, in meters along the view: `count + 1` distances from the
/// near plane to the reach, by the practical split (each a blend of the logarithmic split,
/// `near x (reach / near)^(i / count)`, and the uniform one, weighted by `lambda`).
pub fn split_distances(
    near: f32,
    reach: f32,
    count: usize,
    lambda: f32,
) -> [f32; MAX_CASCADES + 1] {
    let mut splits = [reach; MAX_CASCADES + 1];
    let (near, reach) = (f64::from(near), f64::from(reach.max(near * 2.0)));
    let lambda = f64::from(lambda.clamp(0.0, 1.0));
    for (i, split) in splits.iter_mut().enumerate().take(count + 1) {
        let share = i as f64 / count as f64;
        let logarithmic = near * (reach / near).powf(share);
        let uniform = near + (reach - near) * share;
        *split = (lambda * logarithmic + (1.0 - lambda) * uniform) as f32;
    }
    splits[0] = near as f32;
    splits[count] = reach as f32;
    splits
}

/// The smallest sphere around the slice of a perspective view from `near` to `far` meters,
/// whose corners are `k` times their distance away from the view's axis (`k^2 = tan^2 of
/// half the vertical field of view x (1 + aspect^2)`): its center's distance along the axis
/// and its radius. A function of the slice alone: the same as the camera turns.
pub fn slice_sphere(near: f64, far: f64, k_squared: f64) -> (f64, f64) {
    // equidistant from the near and far corners, unless that lies beyond the far plane:
    // then the far corners alone set it
    let center = ((far + near) * (1.0 + k_squared) / 2.0).min(far);
    let radius = ((far - center).powi(2) + far * far * k_squared).sqrt();
    (center, radius)
}

/// The cascades of a view, fitted and snapped (D2 (i)), written into `out` (kept between
/// frames).
pub fn fit_cascades(view: &ShadowView, settings: &ShadowSettings, out: &mut Vec<Cascade>) {
    out.clear();
    let count = settings.cascade_count();
    let splits = split_distances(NEAR, view.reach, count, settings.split_lambda);
    let tan = f64::from(view.viewpoint.vertical_fov * 0.5).tan();
    let k_squared = tan * tan * (1.0 + f64::from(view.aspect_ratio).powi(2));
    let basis = LightBasis::toward(view.direction_to_sun);
    let resolution = f64::from(settings.resolution);
    let margin = f64::from(settings.margin_texels());
    let eye = view.viewpoint.eye.as_dvec3();
    let forward = view.viewpoint.forward.as_dvec3().normalize();
    // the sun's height, floored so a low sun stretches the boxes a bounded amount
    let sun_height = basis.z.y.max(MIN_SUN_HEIGHT);
    for i in 0..count {
        let (near, far) = (f64::from(splits[i]), f64::from(splits[i + 1]));
        let (along, radius) = slice_sphere(near, far, k_squared);
        let band = f64::from(settings.blend_share) * radius;
        // the box holds the sphere, the band beyond it, the margin and one texel for the
        // snapping of its center; solved for the half side, the margin being in texels of the
        // box itself. So every point of the slice is read from this cascade, outside its band
        let wanted = (radius + band) / (1.0 - 2.0 * (margin + 1.0) / resolution);
        let texel = (2.0 * wanted / resolution / TEXEL_QUANTUM).ceil() * TEXEL_QUANTUM;
        let half_size = texel * resolution / 2.0;
        let center = eye + forward * along;
        let light = basis.of(center);
        let light_center = if settings.stable {
            DVec2::new(
                (light.x / texel).floor() * texel,
                (light.y / texel).floor() * texel,
            )
        } else {
            DVec2::new(light.x, light.y)
        };
        // toward the sun: as far as a caster at the highest point over the box can be. A
        // world point a x + b y + c z has the height a x.y + b y.y + c z.y (x is horizontal)
        let far_end = light.z - half_size;
        let highest = f64::from(view.highest_shadow_caster);
        let shadow_caster_end = [light_center.y - half_size, light_center.y + half_size]
            .map(|b| (highest - b * basis.y.y) / sun_height)
            .into_iter()
            .fold(f64::NEG_INFINITY, f64::max);
        let toward_sun = shadow_caster_end
            .max(light.z + half_size)
            .min(far_end + MAX_STRETCH);
        out.push(Cascade {
            near: near as f32,
            far: far as f32,
            center,
            radius,
            texel,
            half_size,
            light_center,
            light_depth: (toward_sun, far_end),
            basis,
            band: (band / half_size) as f32,
            margin: (margin * 2.0 / resolution) as f32,
        });
    }
}

/// How much of the shadow has faded at `distance` meters from the eye (D1): 0 (none) before the
/// fade starts, 1 (all) from the reach on, linear between. CPU twin of the shader's fade.
#[cfg(test)]
pub fn fade(distance: f32, start: f32, reach: f32) -> f32 {
    if reach <= start {
        return if distance < reach { 0.0 } else { 1.0 };
    }
    ((distance - start) / (reach - start)).clamp(0.0, 1.0)
}

/// Rust twin of `Shadows` in common.wgsl: what the lookup reads.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct ShadowUniform {
    /// Each cascade's matrix: a position relative to the render origin to its clip space.
    pub cascades: [[[f32; 4]; 4]; MAX_CASCADES],
    /// Per cascade: meters per texel, the blend band and the margin (clip units); w unused.
    pub texels: [[f32; 4]; MAX_CASCADES],
    /// Cascades in use (0: no shadows), the filter's size, texels per side, 1 to tint by
    /// cascade (`K`).
    pub counts: [u32; 4],
    /// Where the fade starts and the reach (meters from the eye), the normal offset (texels of
    /// the cascade read); w unused.
    pub reach: [f32; 4],
}

/// What a point reads: the cascade, and how much of the next one is mixed in (the band).
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CascadeChoice {
    pub cascade: usize,
    /// 0 inside the cascade, rising to 1 at the box's edge less its margin. Toward the next
    /// cascade, or toward "lit" for the last one.
    pub blend: f32,
}

impl ShadowUniform {
    /// No shadows: the lookup answers "lit" everywhere.
    pub fn none() -> Self {
        Self::zeroed()
    }

    /// The frame's cascades, from `origin` (the render origin), with `settings`; shadows fade
    /// from `fade_start` to `reach` meters from the eye; `tint` tints receivers by cascade.
    pub fn new(
        cascades: &[Cascade],
        origin: Vec3,
        settings: &ShadowSettings,
        fade_start: f32,
        reach: f32,
        tint: bool,
    ) -> Self {
        let mut uniform = Self::zeroed();
        for (i, cascade) in cascades.iter().take(MAX_CASCADES).enumerate() {
            uniform.cascades[i] = cascade.view_proj_from(origin).to_cols_array_2d();
            uniform.texels[i] = [cascade.texel as f32, cascade.band, cascade.margin, 0.0];
        }
        uniform.counts = [
            cascades.len().min(MAX_CASCADES) as u32,
            settings.filter_size,
            settings.resolution,
            u32::from(tint),
        ];
        uniform.reach = [fade_start, reach, settings.offset_texels(), 0.0];
        uniform
    }
}

/// The CPU twins of the shader's lookup, for the tests.
#[cfg(test)]
impl ShadowUniform {
    fn matrix(&self, cascade: usize) -> Mat4 {
        Mat4::from_cols_array_2d(&self.cascades[cascade])
    }

    /// The cascade a point (relative to the render origin) reads: the finest whose box, less
    /// its margin, holds it (D3 (2)); `None` outside every box. CPU twin of the shader's
    /// choice.
    pub fn choose(&self, relative: Vec3) -> Option<CascadeChoice> {
        let count = self.counts[0] as usize;
        (0..count).find_map(|cascade| {
            let clip = self.matrix(cascade) * relative.extend(1.0);
            let edge = clip.x.abs().max(clip.y.abs());
            let [_, band, margin, _] = self.texels[cascade];
            let inside = edge <= 1.0 - margin && (0.0..=1.0).contains(&clip.z);
            inside.then(|| CascadeChoice {
                cascade,
                blend: ((edge - (1.0 - margin - band)) / band).clamp(0.0, 1.0),
            })
        })
    }

    /// The meters a point is moved along its normal before the lookup, reading `choice`: the
    /// offset in texels times the cascade's texel, mixed toward the next cascade's across the
    /// band. CPU twin.
    pub fn normal_offset(&self, choice: CascadeChoice) -> f32 {
        let count = self.counts[0] as usize;
        let next = (choice.cascade + 1).min(count.saturating_sub(1));
        let has_next = choice.cascade + 1 < count;
        let texel = self.texels[choice.cascade][0];
        let blend = if has_next { choice.blend } else { 0.0 };
        let texel = texel + (self.texels[next][0] - texel) * blend;
        texel * self.reach[2]
    }

    /// Where a point (relative to the render origin) on a surface whose front faces
    /// `front_normal` is looked up, reading `choice`: moved by the normal offset along the normal
    /// it is lit by, the front's, or the reversed one on a double-sided material's back face
    /// (`front: false`). CPU twin of `shade` (mesh.wgsl) passing `normal * facing` to the lookup.
    pub fn lookup_point(
        &self,
        relative: Vec3,
        front_normal: Vec3,
        front: bool,
        choice: CascadeChoice,
    ) -> Vec3 {
        let normal = if front { front_normal } else { -front_normal };
        relative + normal * self.normal_offset(choice)
    }

    /// How much of a point's shadow has faded (0 none, 1 all), for a point and the eye both
    /// relative to the render origin: by its distance from the eye (D1: radial, the props'
    /// measure), whatever the camera's direction. CPU twin.
    pub fn fade_at(&self, relative: Vec3, eye: Vec3) -> f32 {
        fade(relative.distance(eye), self.reach[0], self.reach[1])
    }

    /// Where the point lands in cascade `cascade`'s map: its coordinate (0 to 1, y down) and
    /// depth. CPU twin.
    pub fn map_coordinate(&self, cascade: usize, relative: Vec3) -> (Vec2, f32) {
        let clip = self.matrix(cascade) * relative.extend(1.0);
        (Vec2::new(clip.x * 0.5 + 0.5, 0.5 - clip.y * 0.5), clip.z)
    }
}

/// One tap of a filter (for the tests): where (texels from the point's texel coordinate, the map's
/// coordinate being in texels) and how much it counts.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FilterTap {
    /// The tap's coordinate in texels (a hardware 2 x 2 comparison is taken around it).
    pub at: Vec2,
    pub weight: f32,
}

/// The taps of the PCF filter of `size` (D3 (b)) at a point whose coordinate in the map is
/// `texel` (in texels): Castaño's "optimized PCF" (The Witness; "Shadow Mapping Summary",
/// 2013), a kernel of `size x size` texels read with bilinear comparison taps (each compares
/// the 2 x 2 texels around it and blends the answers), their positions and weights chosen so
/// the sum is a smooth tent over the texels, continuous as the point moves: size 3 in 4 taps,
/// 5 in 9; size 2 (or anything else) is one tap at the point. CPU twin of the shader's.
#[cfg(test)]
pub fn filter_taps(size: u32, texel: Vec2) -> ([FilterTap; 9], usize) {
    let mut taps = [FilterTap {
        at: texel,
        weight: 1.0,
    }; 9];
    let base = (texel + 0.5).floor();
    let (s, t) = (texel.x + 0.5 - base.x, texel.y + 0.5 - base.y);
    // the corner between the four texels nearest the point
    let corner = base - 0.5;
    let (weights, offsets, total): ([[f32; 3]; 2], [[f32; 3]; 2], f32) = match size {
        3 => (
            [
                [3.0 - 2.0 * s, 1.0 + 2.0 * s, 0.0],
                [3.0 - 2.0 * t, 1.0 + 2.0 * t, 0.0],
            ],
            [
                [
                    (2.0 - s) / (3.0 - 2.0 * s) - 1.0,
                    s / (1.0 + 2.0 * s) + 1.0,
                    0.0,
                ],
                [
                    (2.0 - t) / (3.0 - 2.0 * t) - 1.0,
                    t / (1.0 + 2.0 * t) + 1.0,
                    0.0,
                ],
            ],
            16.0,
        ),
        5 => (
            [
                [4.0 - 3.0 * s, 7.0, 1.0 + 3.0 * s],
                [4.0 - 3.0 * t, 7.0, 1.0 + 3.0 * t],
            ],
            [
                [
                    (3.0 - 2.0 * s) / (4.0 - 3.0 * s) - 2.0,
                    (3.0 + s) / 7.0,
                    s / (1.0 + 3.0 * s) + 2.0,
                ],
                [
                    (3.0 - 2.0 * t) / (4.0 - 3.0 * t) - 2.0,
                    (3.0 + t) / 7.0,
                    t / (1.0 + 3.0 * t) + 2.0,
                ],
            ],
            144.0,
        ),
        _ => return (taps, 1),
    };
    let per_side = if size == 3 { 2 } else { 3 };
    let mut count = 0;
    for j in 0..per_side {
        for i in 0..per_side {
            taps[count] = FilterTap {
                at: corner + Vec2::new(offsets[0][i], offsets[1][j]),
                weight: weights[0][i] * weights[1][j] / total,
            };
            count += 1;
        }
    }
    (taps, count)
}

/// A bilinear comparison tap, as the GPU's comparison sampler takes it (CPU twin, for the
/// tests): the 2 x 2 texels around `at` (texel centers at `n + 0.5`) compared with
/// `compare(x, y)`, blended by how near `at` is to each.
#[cfg(test)]
pub fn compare_tap(at: Vec2, compare: impl Fn(i32, i32) -> f32) -> f32 {
    let p = at - 0.5;
    let low = p.floor();
    let f = p - low;
    let (x, y) = (low.x as i32, low.y as i32);
    let row = |y| compare(x, y) * (1.0 - f.x) + compare(x + 1, y) * f.x;
    row(y) * (1.0 - f.y) + row(y + 1) * f.y
}

/// The light's view of the sun at `elevation` degrees above the horizon, keeping the
/// horizontal direction of `direction_to_sun` (`--sun-elevation`, D8).
pub fn sun_at_elevation(direction_to_sun: Vec3, elevation_degrees: f32) -> Vec3 {
    let horizontal = Vec2::new(direction_to_sun.x, direction_to_sun.z);
    let horizontal = if horizontal.length() > 1e-6 {
        horizontal.normalize()
    } else {
        Vec2::X
    };
    let (sin, cos) = elevation_degrees.to_radians().sin_cos();
    Vec3::new(horizontal.x * cos, sin, horizontal.y * cos)
}

/// The tint of a cascade for `K`: one color per cascade, blended toward the next across the
/// band (`cascade` = index plus the blend). CPU twin of `cascade_tint`.
#[cfg(test)]
pub fn cascade_tint(cascade: f32) -> Vec3 {
    let index = (cascade.floor().clamp(0.0, (MAX_CASCADES - 1) as f32)) as usize;
    let next = (index + 1).min(MAX_CASCADES - 1);
    let blend = (cascade - index as f32).clamp(0.0, 1.0);
    CASCADE_TINTS[index].lerp(CASCADE_TINTS[next], blend)
}

/// The cascades' colors under `K`: red, green, blue, yellow (linear RGB).
#[cfg(test)]
pub const CASCADE_TINTS: [Vec3; MAX_CASCADES] = [
    Vec3::new(0.9, 0.15, 0.1),
    Vec3::new(0.15, 0.85, 0.2),
    Vec3::new(0.15, 0.35, 0.95),
    Vec3::new(0.95, 0.9, 0.15),
];

/// How strongly the cascade's tint covers a receiver's color (as `L`'s).
#[cfg(test)]
pub const CASCADE_TINT_AMOUNT: f32 = 0.5;

/// The light-space position of `world` in `cascade`'s map in texels and its depth, through the
/// `f32` matrix relative to `origin`, as the GPU computes it (for tests).
#[cfg(test)]
pub fn gpu_texel_of(cascade: &Cascade, origin: Vec3, world: DVec3, resolution: u32) -> (Vec2, f32) {
    let relative = (world - origin.as_dvec3()).as_vec3();
    let clip: Vec4 = cascade.view_proj_from(origin) * relative.extend(1.0);
    (
        Vec2::new(clip.x * 0.5 + 0.5, 0.5 - clip.y * 0.5) * resolution as f32,
        clip.z,
    )
}

#[cfg(test)]
mod tests;
