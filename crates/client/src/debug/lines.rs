//! Immediate-mode debug lines: during a frame, any code calls `line`, `aabb`,
//! `axes` or `sphere` on a [`DebugLines`] collector; at the end of the frame all of
//! it is drawn in **one draw call** (by `render::LineRenderer`), then the collector
//! is cleared for the next frame. Nothing is kept between frames ("immediate
//! mode"): to keep a shape on screen, draw it again every frame. This makes debug
//! drawing trivial to use from anywhere, at the cost of rebuilding the list each
//! frame (cheap for debug use).

use std::f32::consts::TAU;

use glam::Vec3;

use crate::render::LineVertex;
use crate::render::lines::INITIAL_VERTICES;

/// Segments per circle of a wireframe sphere.
pub const SPHERE_SEGMENTS: usize = 32;

pub const AXIS_X_COLOR: Vec3 = Vec3::new(1.0, 0.0, 0.0);
pub const AXIS_Y_COLOR: Vec3 = Vec3::new(0.0, 1.0, 0.0);
pub const AXIS_Z_COLOR: Vec3 = Vec3::new(0.0, 0.0, 1.0);

/// Collects the debug lines of one frame, in world space.
pub struct DebugLines {
    vertices: Vec<LineVertex>,
}

impl Default for DebugLines {
    fn default() -> Self {
        Self {
            vertices: Vec::with_capacity(INITIAL_VERTICES),
        }
    }
}

impl DebugLines {
    pub fn line(&mut self, from: Vec3, to: Vec3, color: Vec3) {
        let color = color.to_array();
        self.vertices.push(LineVertex {
            position: from.to_array(),
            color,
        });
        self.vertices.push(LineVertex {
            position: to.to_array(),
            color,
        });
    }

    /// The 12 edges of an axis-aligned box.
    pub fn aabb(&mut self, min: Vec3, max: Vec3, color: Vec3) {
        let corner = |i: usize| {
            Vec3::new(
                if i & 1 == 0 { min.x } else { max.x },
                if i & 2 == 0 { min.y } else { max.y },
                if i & 4 == 0 { min.z } else { max.z },
            )
        };
        // corners whose index differs in exactly one bit share an edge
        for i in 0..8 {
            for bit in [1, 2, 4] {
                if i & bit == 0 {
                    self.line(corner(i), corner(i | bit), color);
                }
            }
        }
    }

    /// X, Y and Z from `origin`, in red, green and blue.
    pub fn axes(&mut self, origin: Vec3, length: f32) {
        self.line(origin, origin + Vec3::X * length, AXIS_X_COLOR);
        self.line(origin, origin + Vec3::Y * length, AXIS_Y_COLOR);
        self.line(origin, origin + Vec3::Z * length, AXIS_Z_COLOR);
    }

    /// A wireframe sphere: three circles, one around each axis.
    pub fn sphere(&mut self, center: Vec3, radius: f32, color: Vec3) {
        let circles: [fn(f32, f32) -> Vec3; 3] = [
            |cos, sin| Vec3::new(cos, sin, 0.0),
            |cos, sin| Vec3::new(0.0, cos, sin),
            |cos, sin| Vec3::new(sin, 0.0, cos),
        ];
        for circle in circles {
            let point = |segment: usize| {
                let (sin, cos) = (segment as f32 * TAU / SPHERE_SEGMENTS as f32).sin_cos();
                center + circle(cos, sin) * radius
            };
            for segment in 0..SPHERE_SEGMENTS {
                self.line(point(segment), point(segment + 1), color);
            }
        }
    }

    /// Forgets this frame's lines but keeps the memory for the next frame.
    pub fn clear(&mut self) {
        self.vertices.clear();
    }

    pub fn vertices(&self) -> &[LineVertex] {
        &self.vertices
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aabb_produces_12_edges() {
        let mut lines = DebugLines::default();
        let (min, max) = (Vec3::new(-1.0, 0.0, 2.0), Vec3::new(3.0, 1.0, 5.0));
        lines.aabb(min, max, Vec3::ONE);
        let vertices = lines.vertices();
        assert_eq!(vertices.len(), 24);
        for edge in vertices.chunks(2) {
            let delta = Vec3::from(edge[1].position) - Vec3::from(edge[0].position);
            // every edge runs along exactly one axis, the full length of the box
            let moved = delta.to_array().iter().filter(|&&d| d != 0.0).count();
            assert_eq!(moved, 1, "edge {edge:?} is not axis-aligned");
            assert!(
                delta == Vec3::X * 4.0 || delta == Vec3::Y || delta == Vec3::Z * 3.0,
                "edge {edge:?}"
            );
        }
        // every corner is used by 3 edges
        for vertex in vertices {
            let shared = vertices
                .iter()
                .filter(|other| other.position == vertex.position);
            assert_eq!(shared.count(), 3);
        }
    }

    #[test]
    fn axes_produce_3_lines_in_red_green_and_blue() {
        let mut lines = DebugLines::default();
        lines.axes(Vec3::ZERO, 2.0);
        let vertices = lines.vertices();
        assert_eq!(vertices.len(), 6);
        let expected = [
            (Vec3::X, AXIS_X_COLOR),
            (Vec3::Y, AXIS_Y_COLOR),
            (Vec3::Z, AXIS_Z_COLOR),
        ];
        for (edge, (direction, color)) in vertices.chunks(2).zip(expected) {
            assert_eq!(Vec3::from(edge[0].position), Vec3::ZERO);
            assert_eq!(Vec3::from(edge[1].position), direction * 2.0);
            assert_eq!(edge[0].color, color.to_array());
            assert_eq!(edge[1].color, color.to_array());
        }
    }

    #[test]
    fn sphere_points_lie_on_the_sphere() {
        let mut lines = DebugLines::default();
        let center = Vec3::new(1.0, 2.0, 3.0);
        lines.sphere(center, 0.5, Vec3::ONE);
        assert_eq!(lines.vertices().len(), 3 * SPHERE_SEGMENTS * 2);
        for vertex in lines.vertices() {
            let distance = Vec3::from(vertex.position).distance(center);
            assert!((distance - 0.5).abs() < 1e-5);
        }
    }

    #[test]
    fn clearing_keeps_the_capacity() {
        let mut lines = DebugLines::default();
        for _ in 0..1000 {
            lines.aabb(Vec3::ZERO, Vec3::ONE, Vec3::ONE);
        }
        let capacity = lines.vertices.capacity();
        let buffer = lines.vertices.as_ptr();
        lines.clear();
        assert!(lines.vertices().is_empty());
        assert_eq!(lines.vertices.capacity(), capacity);

        // the next frame reuses the same memory: no reallocation
        lines.aabb(Vec3::ZERO, Vec3::ONE, Vec3::ONE);
        assert_eq!(lines.vertices.as_ptr(), buffer);
    }
}
