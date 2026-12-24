//! The sky (milestone 8, D9 (a)): a stylized gradient behind everything, as plain data
//! the scene chooses (the renderer has no default look: docs/CONVENTIONS.md, section 7.1,
//! rule 1) and its CPU twin, for tests. Drawn by `render::gpu_sky`.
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
