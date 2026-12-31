//! Visual flight on the same server clock as the defender's combat feedback.

use std::collections::{BTreeMap, btree_map::Entry};

use glam::{Mat4, Quat, Vec3};
use rol_protocol::{Position, ProjectileEnd, ProjectileLaunch, ProjectileResult};

use super::effects::EffectAudience;
use super::lod::Frustum;
use super::{CUBE_MESH, projectile_material};
use crate::render::MeshInstance;

const VISIBLE_LIMIT: usize = 64;
const RETAIN_TERMINAL_TICKS: u64 = 40;

pub fn point(position: Position) -> Vec3 {
    Vec3::new(position.x, position.y, position.z)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectileVisual {
    Arrow,
    Bolt,
    Stone,
}

#[derive(Clone, Copy)]
struct Flight {
    shot: ProjectileLaunch,
    visual: ProjectileVisual,
    origin: Option<Vec3>,
    blocked_at: Option<Vec3>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProjectileCounts {
    pub requested: usize,
    pub drawn: usize,
}

#[derive(Default)]
pub struct Projectiles {
    flights: BTreeMap<u64, Flight>,
    ended: BTreeMap<u64, u64>,
    displayed: f64,
}

impl Projectiles {
    pub fn launch(&mut self, shot: ProjectileLaunch, visual: ProjectileVisual) -> bool {
        if shot.release >= shot.due
            || shot.due as f64 <= self.displayed
            || !point(shot.origin).is_finite()
            || !point(shot.aim).is_finite()
            || self.ended.contains_key(&shot.id)
        {
            return false;
        }
        if let Entry::Vacant(entry) = self.flights.entry(shot.id) {
            entry.insert(Flight {
                shot,
                visual,
                origin: None,
                blocked_at: None,
            });
            return true;
        }
        false
    }

    pub fn advance(&mut self, displayed: f64) {
        self.displayed = self.displayed.max(displayed);
        self.flights
            .retain(|_, flight| self.displayed < flight.shot.due as f64);
        self.ended
            .retain(|_, tick| self.displayed <= tick.saturating_add(RETAIN_TERMINAL_TICKS) as f64);
    }

    pub fn end(&mut self, end: ProjectileEnd) -> bool {
        self.flights.remove(&end.id);
        if self.displayed > end.tick.saturating_add(RETAIN_TERMINAL_TICKS) as f64
            || !point(end.position).is_finite()
        {
            return false;
        }
        if let Entry::Vacant(entry) = self.ended.entry(end.id) {
            entry.insert(end.tick);
            return true;
        }
        false
    }

    pub fn aim_at_block(&mut self, end: ProjectileEnd) {
        let at = point(end.position);
        if end.result == ProjectileResult::Blocked
            && at.is_finite()
            && let Some(flight) = self.flights.get_mut(&end.id)
            && (end.attacker, end.defender, end.tick)
                == (flight.shot.attacker, flight.shot.defender, flight.shot.due)
        {
            flight.blocked_at.get_or_insert(at);
        }
    }

    #[cfg(test)]
    pub fn flight_progress(&self, attacker: u64, defender: u64) -> Option<f64> {
        self.flights.values().find_map(|flight| {
            let shot = flight.shot;
            (shot.attacker == attacker
                && shot.defender == defender
                && (shot.release as f64..shot.due as f64).contains(&self.displayed))
            .then(|| (self.displayed - shot.release as f64) / (shot.due - shot.release) as f64)
        })
    }

    pub fn place_origins(&mut self, hand: impl Fn(u64) -> Option<Vec3>) {
        for flight in self.flights.values_mut().filter(|flight| {
            flight.origin.is_none() && flight.shot.release as f64 <= self.displayed
        }) {
            let origin = point(flight.shot.origin);
            flight.origin = Some(
                hand(flight.shot.attacker)
                    .filter(|hand| hand.distance_squared(origin) <= 2.25)
                    .unwrap_or(origin),
            );
        }
    }

    pub fn extract(
        &self,
        frustum: &Frustum,
        audience: EffectAudience,
        target: impl Fn(u64) -> Option<Vec3>,
        out: &mut Vec<MeshInstance>,
    ) -> ProjectileCounts {
        out.clear();
        let mut requested = 0;
        for priority in 0..3 {
            for flight in self.flights.values() {
                let shot = flight.shot;
                let age = self.displayed - shot.release as f64;
                if age < 0.0
                    || age >= (shot.due - shot.release) as f64
                    || audience.priority([Some(shot.attacker), Some(shot.defender)]) != priority
                {
                    continue;
                }
                requested += 1;
                if out.len() == VISIBLE_LIMIT {
                    continue;
                }
                let origin = flight.origin.unwrap_or_else(|| point(shot.origin));
                let aim = flight
                    .blocked_at
                    .or_else(|| target(shot.defender))
                    .unwrap_or_else(|| point(shot.aim));
                let position = origin.lerp(aim, (age / (shot.due - shot.release) as f64) as f32);
                if !frustum.intersects(position - Vec3::splat(0.35), position + Vec3::splat(0.35)) {
                    continue;
                }
                out.push(projectile(flight.visual, position, aim - origin));
            }
        }
        ProjectileCounts {
            requested,
            drawn: out.len(),
        }
    }
}

fn projectile(visual: ProjectileVisual, position: Vec3, direction: Vec3) -> MeshInstance {
    let direction = direction.try_normalize().unwrap_or(Vec3::Z);
    let rotation = Quat::from_rotation_arc(Vec3::Z, direction);
    let (size, roll) = match visual {
        ProjectileVisual::Arrow => (Vec3::new(0.046, 0.046, 0.58), 0.0),
        ProjectileVisual::Bolt => (Vec3::new(0.080, 0.065, 0.32), 0.0),
        ProjectileVisual::Stone => (Vec3::new(0.22, 0.22, 0.24), std::f32::consts::FRAC_PI_4),
    };
    MeshInstance {
        mesh: CUBE_MESH,
        model: Mat4::from_scale_rotation_translation(
            size * 0.5,
            rotation * Quat::from_rotation_z(roll),
            position,
        ),
        material: projectile_material(visual),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projectile_playback_handles_late_and_missing_events() {
        let origin = Position {
            x: 0.0,
            y: 1.0,
            z: 0.0,
        };
        let aim = Position { x: 1.0, ..origin };
        let shot = ProjectileLaunch {
            id: 1,
            attacker: 2,
            defender: 3,
            origin,
            aim,
            release: 10,
            due: 18,
            visual: 3,
            interval_ticks: 18,
        };
        let mut flights = Projectiles::default();
        flights.advance(14.0);
        assert!(flights.launch(shot, ProjectileVisual::Arrow));
        assert!(!flights.launch(shot, ProjectileVisual::Arrow));
        flights.place_origins(|_| None);
        assert_eq!(flights.flights[&1].origin, Some(point(origin)));
        let mut draws = Vec::new();
        flights.extract(
            &Frustum::everything(),
            EffectAudience {
                own: Some(shot.attacker),
                target: None,
            },
            |_| None,
            &mut draws,
        );
        assert_eq!(
            draws[0].model.transform_point3(Vec3::ZERO),
            point(origin).lerp(point(aim), 0.5)
        );
        flights.advance(18.0);
        assert!(flights.flights.is_empty());
        assert!(flights.ended.is_empty());
        assert!(!flights.launch(shot, ProjectileVisual::Arrow));

        let end = ProjectileEnd {
            id: 2,
            attacker: 2,
            defender: 3,
            position: aim,
            tick: 18,
            result: rol_protocol::ProjectileResult::Blocked,
        };
        assert!(flights.end(end));
        assert!(!flights.end(end));
        assert!(!flights.launch(ProjectileLaunch { id: 2, ..shot }, ProjectileVisual::Arrow));
        flights.advance(59.0);
        assert!(flights.ended.is_empty());
        assert!(!flights.end(end));
    }

    #[test]
    fn early_terrain_result_points_the_flight_at_the_cover_until_arrival() {
        let origin = Position {
            x: 0.0,
            y: 1.0,
            z: 0.0,
        };
        let aim = Position { x: 8.0, ..origin };
        let shot = ProjectileLaunch {
            id: 1,
            attacker: 2,
            defender: 3,
            origin,
            aim,
            release: 10,
            due: 18,
            visual: 3,
            interval_ticks: 18,
        };
        let cover = Position { x: 4.0, ..origin };
        let end = ProjectileEnd {
            id: shot.id,
            attacker: shot.attacker,
            defender: shot.defender,
            position: cover,
            tick: shot.due,
            result: ProjectileResult::Blocked,
        };
        let mut flights = Projectiles::default();
        assert!(flights.launch(shot, ProjectileVisual::Arrow));
        flights.aim_at_block(end);
        flights.advance(17.0);
        let mut draws = Vec::new();
        let counts = flights.extract(
            &Frustum::everything(),
            EffectAudience {
                own: Some(shot.attacker),
                target: None,
            },
            |_| Some(point(aim)),
            &mut draws,
        );
        assert_eq!(counts.drawn, 1);
        assert_eq!(
            draws[0].model.transform_point3(Vec3::ZERO),
            point(origin).lerp(point(cover), 0.875)
        );
        flights.advance(18.0);
        assert!(flights.flights.is_empty());
        assert!(flights.end(end));
    }
}
