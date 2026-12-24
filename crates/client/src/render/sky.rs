//! The sky and the fog (milestone 8, D9 (a), D10 (b) with (b2)): a stylized gradient
//! behind everything, and a haze that fades distant surfaces into it, as plain data the
//! scene chooses (the renderer has no default look: docs/CONVENTIONS.md, section 7.1,
//! rule 1) and their CPU twins, for tests. The sky is drawn by `render::gpu_sky`, the fog
//! by the terrain's and the meshes' fragment shaders (common.wgsl).
//!
//! - **A function of the view direction only**: the sky is infinitely far, so moving does
//!   not change it, only turning. Three colors (straight up, at the horizon, below it)
//!   blended by how high the direction points, plus a soft glow around the sun.
//! - **Drawn last of the opaque things**: one triangle covering the screen at depth 0
//!   (infinitely far, in reversed-Z), with a depth test of "equal": a pixel nothing else
//!   covered still holds the cleared depth 0, and only those are shaded. On tile-based GPUs
//!   (Apple's) the hidden pixels then cost almost nothing.
//! - **Colors in 0..1, linear RGB**: no HDR before milestone 16, so the glow is clamped. A
//!   physically based sky (an atmosphere model) waits for HDR and tonemapping, which can
//!   carry the sun's real brightness.
//! - **Exponential height fog**: air holds more haze low down, so the fog's density falls
//!   with height, `density x exp(-falloff x height)`: valleys are hazier than peaks, and
//!   looking up the fog thins out. Light crossing it keeps `exp(-optical depth)` of itself
//!   (the Beer-Lambert law), the optical depth being the density summed along the ray,
//!   which for this density has a closed form. Plus a **distance term**: the light left is
//!   multiplied by `1 - (distance / end)^4`, so beyond `end` nothing is left, whatever the
//!   height: the region's edge never cuts the sky until regions have designed edges.
//! - **The fog's color is the sky's** at the same direction, its elevation clamped to at
//!   least 0: fully fogged terrain matches the sky right above its silhouette.

use glam::Vec3;

/// How fast the sky turns from the horizon's color to the one below it, looking down: the
/// CPU twin of `SKY_BELOW_SHARPNESS` in common.wgsl.
#[cfg(test)]
pub const SKY_BELOW_SHARPNESS: f32 = 4.0;

/// The sky's look: the scene's choice (`scene::Scene::sky`). Colors are linear RGB.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sky {
    /// Straight up.
    pub zenith: Vec3,
    /// At the horizon (and the color distant terrain fades into, milestone 8's fog).
    pub horizon: Vec3,
    /// Below the horizon, looking down past the edge of the world.
    pub below: Vec3,
    /// Added around the sun's direction (`Lighting::direction_to_sun`).
    pub sun_glow: Vec3,
    /// How tight the glow is: the exponent of the cosine of the angle to the sun (a larger
    /// one is a smaller glow).
    pub glow_exponent: f32,
}

/// The sky's color looking along `direction` (unit length), with the sun towards
/// `direction_to_sun` (unit length): the CPU twin of `sky_color` in common.wgsl.
/// The fog (milestone 8): the scene's choice (`scene::Scene::fog`). Data, the seed of a
/// graphics option (expert review).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fog {
    /// The fog's density at height 0, per meter.
    pub density: f32,
    /// How fast the density falls with height, per meter: it is divided by `e` every
    /// `1 / falloff` meters up.
    pub falloff: f32,
    /// The distance from the eye, in meters, where the fog is complete whatever the height.
    pub end: f32,
}

/// Below this |falloff x rise|, the closed form's `(1 - exp(-x)) / x` comes from its series:
/// the CPU twin of `FOG_SERIES_BELOW` in common.wgsl.
#[cfg(test)]
pub const FOG_SERIES_BELOW: f32 = 0.01;

/// How much of a surface's color the fog replaces (0 to 1), for a point `distance` meters
/// from an eye `eye_height` meters above the world's 0, the point `rise` meters above the
/// eye: the CPU twin of `fog_factor` in common.wgsl.
#[cfg(test)]
pub fn fog_factor(fog: &Fog, eye_height: f32, distance: f32, rise: f32) -> f32 {
    let x = fog.falloff * rise;
    let shape = if x.abs() < FOG_SERIES_BELOW {
        1.0 - x * (0.5 - x * (1.0 / 6.0 - x / 24.0))
    } else {
        (1.0 - (-x).exp()) / x
    };
    let depth = fog.density * (-fog.falloff * eye_height).exp() * distance * shape;
    let ratio = distance / fog.end;
    let edge = (1.0 - ratio * ratio * ratio * ratio).clamp(0.0, 1.0);
    (1.0 - (-depth).exp() * edge).clamp(0.0, 1.0)
}

/// The fog's color looking along `direction` (unit length): the sky's at the direction with
/// its elevation clamped to at least 0. The CPU twin of `fog_color` in common.wgsl.
#[cfg(test)]
pub fn fog_color(sky: &Sky, direction_to_sun: Vec3, direction: Vec3) -> Vec3 {
    let level = Vec3::new(direction.x, direction.y.max(0.0), direction.z);
    let length = level.length();
    if length > 1e-4 {
        sky_color(sky, direction_to_sun, level / length)
    } else {
        sky.horizon
    }
}

/// A surface's `color` at `point`, seen from `eye`, with the fog applied: the CPU twin of
/// `fogged` in common.wgsl.
#[cfg(test)]
pub fn fogged(
    color: Vec3,
    point: Vec3,
    eye: Vec3,
    sky: &Sky,
    fog: &Fog,
    direction_to_sun: Vec3,
) -> Vec3 {
    let to_point = point - eye;
    let distance = to_point.length();
    let direction = to_point / distance.max(1e-6);
    let fog_amount = fog_factor(fog, eye.y, distance, to_point.y);
    color.lerp(fog_color(sky, direction_to_sun, direction), fog_amount)
}

#[cfg(test)]
pub fn sky_color(sky: &Sky, direction_to_sun: Vec3, direction: Vec3) -> Vec3 {
    let up = direction.y;
    let above = sky.horizon.lerp(sky.zenith, up.clamp(0.0, 1.0).sqrt());
    let below = sky
        .horizon
        .lerp(sky.below, (-up * SKY_BELOW_SHARPNESS).clamp(0.0, 1.0));
    let towards_sun = direction.dot(direction_to_sun).max(0.0);
    let glow = sky.sun_glow * towards_sun.powf(sky.glow_exponent);
    let base = if up >= 0.0 { above } else { below };
    (base + glow).min(Vec3::ONE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fog() -> Fog {
        Fog {
            density: 0.0004,
            falloff: 0.02,
            end: 4000.0,
        }
    }

    /// The fog's optical depth summed numerically along the ray (a fine midpoint rule over
    /// the density at each height), without the distance term: what the closed form must
    /// give.
    fn integrated(fog: &Fog, eye_height: f64, distance: f64, rise: f64) -> f64 {
        let steps = 20_000;
        let step = distance / f64::from(steps);
        (0..steps)
            .map(|k| {
                let t = (f64::from(k) + 0.5) / f64::from(steps);
                let height = eye_height + rise * t;
                f64::from(fog.density) * (-f64::from(fog.falloff) * height).exp() * step
            })
            .sum()
    }

    /// `[check: sky and fog tests]`: the closed form of the height fog matches a numerical
    /// integration of its density along rays rising, falling and horizontal (the series
    /// branch), from eyes high and low.
    #[test]
    fn the_fogs_closed_form_matches_its_integral_along_the_ray() {
        let fog = Fog {
            end: f32::INFINITY,
            ..fog()
        };
        for eye_height in [-30.0, 0.0, 16.6, 120.0] {
            for distance in [10.0, 300.0, 1500.0, 4000.0] {
                for rise in [-200.0, -40.0, -1.0, -0.2, 0.0, 0.1, 0.4, 3.0, 60.0, 400.0] {
                    let found = fog_factor(&fog, eye_height, distance, rise);
                    let depth = integrated(
                        &fog,
                        f64::from(eye_height),
                        f64::from(distance),
                        f64::from(rise),
                    );
                    let expected = 1.0 - (-depth).exp();
                    assert!(
                        (f64::from(found) - expected).abs() < 2e-5,
                        "eye {eye_height}, distance {distance}, rise {rise}: {found} vs {expected}"
                    );
                }
            }
        }
        // the series branch joins the closed form smoothly on both sides of its limit
        let limit = FOG_SERIES_BELOW / fog.falloff;
        let below = fog_factor(&fog, 0.0, 2000.0, limit * 0.999);
        let above = fog_factor(&fog, 0.0, 2000.0, limit * 1.001);
        assert!((below - above).abs() < 1e-5, "{below} vs {above}");
    }

    /// 0 at the eye, growing with distance, towards 1 far away; thinner looking up than
    /// down; complete at the distance term's end whatever the height.
    #[test]
    fn the_fog_grows_with_distance_and_is_complete_at_its_end() {
        let fog = fog();
        assert_eq!(fog_factor(&fog, 16.6, 0.0, 0.0), 0.0);
        let mut last = 0.0;
        for distance in [1.0, 10.0, 100.0, 500.0, 1000.0, 2000.0, 3000.0, 3900.0] {
            let factor = fog_factor(&fog, 16.6, distance, -10.0);
            assert!(factor > last, "{distance} m: {factor} after {last}");
            last = factor;
        }
        assert!(last > 0.95, "{last}");
        // valleys hazier than peaks: a point below the eye is foggier than one above
        assert!(fog_factor(&fog, 16.6, 800.0, -30.0) > fog_factor(&fog, 16.6, 800.0, 60.0));
        // the region's edge: complete at `end`, even for a peak far above the eye
        for rise in [-50.0, 0.0, 100.0, 2000.0] {
            assert_eq!(fog_factor(&fog, 16.6, fog.end, rise), 1.0, "rise {rise}");
        }
    }

    /// The fog's color is the sky's above the horizon, and the horizon's looking down.
    #[test]
    fn the_fogs_color_is_the_sky_at_the_clamped_direction() {
        let (sky, sun) = (sky(), Vec3::new(0.5, 1.0, 0.35).normalize());
        let up = Vec3::new(0.6, 0.3, 0.2).normalize();
        assert_eq!(fog_color(&sky, sun, up), sky_color(&sky, sun, up));
        let down = Vec3::new(0.6, -0.3, 0.2).normalize();
        let level = Vec3::new(0.6, 0.0, 0.2).normalize();
        assert_eq!(fog_color(&sky, sun, down), sky_color(&sky, sun, level));
        assert_eq!(fog_color(&sky, sun, Vec3::NEG_Y), sky.horizon);
        // fully fogged, a surface is its fog's color
        let far = Vec3::new(5000.0, 0.0, 0.0);
        let eye = Vec3::new(0.0, 16.0, 0.0);
        let shown = fogged(Vec3::ZERO, far, eye, &sky, &fog(), sun);
        let toward = (far - eye).normalize();
        assert!(shown.distance(fog_color(&sky, sun, toward)) < 1e-6);
    }

    fn sky() -> Sky {
        Sky {
            zenith: Vec3::new(0.1, 0.3, 0.8),
            horizon: Vec3::new(0.5, 0.7, 0.85),
            below: Vec3::new(0.2, 0.25, 0.3),
            sun_glow: Vec3::new(0.4, 0.3, 0.2),
            glow_exponent: 16.0,
        }
    }

    /// `[check: sky and fog tests]`: the sky is continuous across the horizon (both sides
    /// tend to the horizon's color), the zenith's straight up, the color below further
    /// down, and the glow only towards the sun.
    #[test]
    fn the_sky_is_continuous_across_the_horizon() {
        let sky = sky();
        let sun = Vec3::new(0.5, 1.0, 0.35).normalize();
        let away = Vec3::new(-sun.x, 0.0, -sun.z).normalize();
        let at = |up: f32| sky_color(&sky, sun, (away + Vec3::Y * up).normalize());
        let horizon = at(0.0);
        assert!(horizon.distance(sky.horizon) < 1e-6, "{horizon}");
        for small in [1e-4, 1e-3] {
            assert!(at(small).distance(horizon) < 0.05, "just above");
            assert!(at(-small).distance(horizon) < 0.01, "just below");
        }
        assert!(sky_color(&sky, sun, Vec3::NEG_Y).distance(sky.below) < 1e-6);
        // straight up the zenith, and the glow of a sun 59° high (31° away)
        let up = sky_color(&sky, sun, Vec3::Y);
        let glow = sky.sun_glow * sun.y.powf(sky.glow_exponent);
        assert!(up.distance(sky.zenith + glow) < 1e-6, "{up}");
        // looking at the sun: its glow added, clamped to 1
        let at_sun = sky_color(&sky, sun, sun);
        let base = sky.horizon.lerp(sky.zenith, sun.y.sqrt());
        assert!(at_sun.distance((base + sky.sun_glow).min(Vec3::ONE)) < 1e-6);
        // the gradient: higher is closer to the zenith's color
        assert!(at(0.5).distance(sky.zenith) < at(0.1).distance(sky.zenith));
    }
}
