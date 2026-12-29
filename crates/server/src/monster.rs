//! The monster aggregate owns its position, wander timing and spawn area (milestone 15, D3).

use glam::{Vec2, Vec3};
use rol_sim::{Movement, TICKS_PER_SECOND, Tick, Walk, is_walkable};
use rol_world::Ground;

use crate::area::Area;
use crate::combat::Combat;
use crate::combat::CombatProfile;
use crate::id::{MonsterId, PlayerId};
use crate::random::roll;

const SEARCH_ATTEMPTS: u64 = 64;
const SPAWN_POSITION: u64 = 0x100;
const WANDER_POSITION: u64 = 0x200;
const WANDER_INTERVAL: u64 = 0x300;
const MIN_WANDER_TICKS: u64 = 4 * TICKS_PER_SECOND as u64;
const MAX_WANDER_TICKS: u64 = 8 * TICKS_PER_SECOND as u64;

/// Initial values provided by infrastructure after reading the monster and spawn tables.
#[derive(Debug, Clone, Copy)]
pub struct MonsterFactory {
    pub kind: u16,
    pub combat: CombatProfile,
    pub walking_speed: f32,
    pub center: Vec2,
    pub radius: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpawnMonsterDenial {
    InvalidArea,
    InvalidSpeed,
    NoWalkablePoint,
}

/// A monster's state. The space advances it at the server's tick.
#[derive(Debug, Clone)]
pub struct Monster {
    id: MonsterId,
    kind: u16,
    combat: Combat,
    home: MonsterFactory,
    movement: Movement,
    seed: u64,
    wander_at: Tick,
    died_at: Option<Tick>,
    damage_by: std::collections::BTreeMap<PlayerId, u32>,
}

impl MonsterFactory {
    pub(crate) fn create(
        self,
        id: MonsterId,
        ground: &(impl Ground + ?Sized),
        region: Area,
        seed: u64,
        tick: Tick,
    ) -> Result<Monster, SpawnMonsterDenial> {
        if !self.center.is_finite() || !self.radius.is_finite() || self.radius <= 0.0 {
            return Err(SpawnMonsterDenial::InvalidArea);
        }
        if !self.walking_speed.is_finite() || self.walking_speed <= 0.0 {
            return Err(SpawnMonsterDenial::InvalidSpeed);
        }
        let point = self
            .walkable_point(ground, region, seed, id, tick, SPAWN_POSITION)
            .ok_or(SpawnMonsterDenial::NoWalkablePoint)?;
        let movement = Movement::standing(ground, point, self.walking_speed)
            .map_err(|_| SpawnMonsterDenial::NoWalkablePoint)?;
        Ok(Monster {
            id,
            kind: self.kind,
            combat: Combat::new(self.combat),
            home: self,
            movement,
            seed,
            wander_at: next_wander(seed, id, tick),
            died_at: None,
            damage_by: std::collections::BTreeMap::new(),
        })
    }

    fn walkable_point(
        &self,
        ground: &(impl Ground + ?Sized),
        region: Area,
        seed: u64,
        id: MonsterId,
        tick: Tick,
        purpose: u64,
    ) -> Option<Vec2> {
        let walkable = |point: Vec2| {
            region.contains(point)
                && ground.height(point.x, point.y).is_some()
                && ground.gradient(point.x, point.y).is_some_and(is_walkable)
        };
        (0..SEARCH_ATTEMPTS)
            .map(|attempt| {
                let x = unit(roll(
                    seed,
                    id.number(),
                    tick.number(),
                    purpose + attempt * 2,
                ));
                let z = unit(roll(
                    seed,
                    id.number(),
                    tick.number(),
                    purpose + attempt * 2 + 1,
                ));
                Vec2::new(x, z)
            })
            .filter(|offset| offset.length_squared() <= 1.0)
            .map(|offset| self.center + offset * self.radius)
            .chain([self.center])
            .find(|&point| walkable(point))
    }
}

fn unit(value: u64) -> f32 {
    let bits = (value >> 40) as u32;
    bits as f32 / (1 << 23) as f32 - 1.0
}

fn next_wander(seed: u64, id: MonsterId, tick: Tick) -> Tick {
    let duration = MIN_WANDER_TICKS
        + roll(seed, id.number(), tick.number(), WANDER_INTERVAL)
            % (MAX_WANDER_TICKS - MIN_WANDER_TICKS + 1);
    Tick::new(tick.number() + duration)
}

impl Monster {
    pub fn id(&self) -> MonsterId {
        self.id
    }

    pub fn kind(&self) -> u16 {
        self.kind
    }

    pub fn health(&self) -> u32 {
        self.combat.health()
    }

    pub fn radius(&self) -> f32 {
        self.combat.radius()
    }

    pub(crate) fn take_damage(&mut self, attacker: PlayerId, damage: u32, tick: Tick) -> u32 {
        let dealt = self.combat.take_damage(damage);
        *self.damage_by.entry(attacker).or_default() += dealt;
        if !self.combat.alive() {
            let at = self.position();
            self.movement = self.movement.walk_to(Vec2::new(at.x, at.z));
            self.died_at = Some(tick);
        }
        dealt
    }

    pub fn position(&self) -> Vec3 {
        self.movement.position()
    }

    pub fn walk(&self, start: Tick) -> Walk {
        Walk {
            start,
            from: self.position(),
            move_goal: self.movement.move_goal(),
            speed: self.movement.speed(),
        }
    }

    pub(crate) fn step(
        &mut self,
        ground: &(impl Ground + ?Sized),
        region: Area,
        tick: Tick,
    ) -> Option<Walk> {
        if self.died_at.is_some() {
            return None;
        }
        let prior = self.movement.move_goal();
        if tick >= self.wander_at {
            self.wander_at = next_wander(self.seed, self.id, tick);
            if let Some(goal) =
                self.home
                    .walkable_point(ground, region, self.seed, self.id, tick, WANDER_POSITION)
            {
                self.movement = self.movement.walk_to(goal);
            }
        }
        let walk = self.walk(tick);
        self.movement = self.movement.step(ground);
        let at = self.position();
        let stopped = walk.move_goal.is_some_and(|goal| {
            self.movement.move_goal().is_none() && goal != Vec2::new(at.x, at.z)
        });
        if stopped {
            return Some(Walk {
                move_goal: None,
                ..walk
            });
        }
        (prior != walk.move_goal).then_some(walk)
    }
}
