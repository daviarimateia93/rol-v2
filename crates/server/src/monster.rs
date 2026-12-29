//! The monster aggregate owns its position, wander timing and spawn area (milestone 15, D3).

use std::cmp::Reverse;
use std::collections::BTreeMap;

use glam::{Vec2, Vec3};
use rol_sim::{Chase, ChaseWalk, Movement, TICKS_PER_SECOND, Tick, Walk, is_walkable};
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
    pub chasing_speed: f32,
    /// An aggressive kind notices players nearby. Retaliating kinds have no notice radius.
    pub notice_distance: Option<f32>,
    pub leash: f32,
    pub respawn_ticks: Option<u64>,
    pub coins: [u64; 2],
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
    home_point: Vec2,
    movement: Movement,
    seed: u64,
    wander_at: Tick,
    died_at: Option<Tick>,
    damage_by: BTreeMap<PlayerId, u32>,
    melee: Option<(PlayerId, Chase)>,
    /// While evading, true once the return walk has been issued.
    returning: Option<bool>,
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
        if [self.walking_speed, self.chasing_speed]
            .into_iter()
            .any(|speed| !speed.is_finite() || speed <= 0.0)
        {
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
            home_point: point,
            movement,
            seed,
            wander_at: next_wander(seed, id, tick),
            died_at: None,
            damage_by: BTreeMap::new(),
            melee: None,
            returning: None,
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

    pub(crate) fn is_vulnerable(&self) -> bool {
        self.combat.alive() && self.returning.is_none()
    }

    pub(crate) fn corpse_since(&self) -> Option<Tick> {
        self.died_at
    }

    pub(crate) fn home(&self) -> MonsterFactory {
        self.home
    }

    pub(crate) fn notice_distance(&self) -> Option<f32> {
        self.home.notice_distance
    }

    pub(crate) fn melee_target(&self) -> Option<PlayerId> {
        self.melee.map(|(target, _)| target)
    }

    pub(crate) fn within_leash(&self, at: Vec2) -> bool {
        at.distance_squared(self.home.center) <= self.home.leash * self.home.leash
    }

    fn return_home(&mut self) {
        self.melee = None;
        self.returning = Some(false);
    }

    /// Keep a living target inside the leash. On loss, prefer a valid contributor before noticing
    /// someone else. The space supplies positions; the monster decides whom to fight.
    pub(crate) fn notice(
        &mut self,
        player_position: impl Fn(PlayerId) -> Option<Vec2>,
        nearby: impl IntoIterator<Item = PlayerId>,
    ) {
        if !self.is_vulnerable() {
            return;
        }
        let at = self.position();
        if !self.within_leash(Vec2::new(at.x, at.z)) {
            self.return_home();
            return;
        }
        let can_fight =
            |id| player_position(id).is_some_and(|position| self.within_leash(position));
        if self.melee_target().is_some_and(can_fight) {
            return;
        }
        let fallback = self
            .damage_by
            .iter()
            .filter(|(id, _)| can_fight(**id))
            .max_by_key(|(id, damage)| (**damage, Reverse(**id)))
            .map(|(&id, _)| id);
        let target = fallback.or_else(|| nearby.into_iter().find(|&id| can_fight(id)));
        if let Some(target) = target {
            self.melee = Some((target, Chase::default()));
        } else if self.melee.is_some() {
            self.return_home();
        }
    }

    pub(crate) fn strike(
        &mut self,
        target: PlayerId,
        tick: Tick,
        squared: f32,
        radius: f32,
    ) -> Option<u32> {
        if !self.is_vulnerable() || self.melee_target() != Some(target) {
            return None;
        }
        self.combat.strike(
            self.seed,
            self.id.number(),
            target.number(),
            tick,
            squared,
            radius,
        )
    }

    pub(crate) fn forget_attacker(&mut self, player: PlayerId) {
        self.damage_by.remove(&player);
    }

    pub(crate) fn top_contributor(&self) -> Option<PlayerId> {
        self.damage_by
            .iter()
            .max_by_key(|(id, damage)| (**damage, Reverse(**id)))
            .map(|(&id, _)| id)
    }

    pub(crate) fn take_damage(&mut self, attacker: PlayerId, damage: u32, tick: Tick) -> u32 {
        if !self.is_vulnerable() {
            return 0;
        }
        let dealt = self.combat.take_damage(damage);
        *self.damage_by.entry(attacker).or_default() += dealt;
        self.melee.get_or_insert((attacker, Chase::default()));
        if !self.combat.alive() {
            let at = self.position();
            self.movement = self.movement.walk_to(Vec2::new(at.x, at.z));
            self.died_at = Some(tick);
            self.melee = None;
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
        target: Option<(Vec2, f32)>,
    ) -> Option<Walk> {
        if self.died_at.is_some() {
            return None;
        }
        let prior = self.walk(tick);
        if self.returning == Some(false) {
            self.returning = Some(true);
            self.movement = Movement::described(
                self.position(),
                Some(self.home_point),
                self.home.walking_speed,
            );
        } else if let (Some((_, chase)), Some((target, radius))) = (&mut self.melee, target) {
            let from = self.movement.position();
            let from_xz = Vec2::new(from.x, from.z);
            let goal = match chase.approach(tick, from_xz, target, self.combat.reach(radius)) {
                ChaseWalk::MoveTo(goal) => Some(goal),
                ChaseWalk::Stop => None,
                ChaseWalk::Hold => self.movement.move_goal(),
            };
            self.movement = Movement::described(from, goal, self.home.chasing_speed);
        } else if self.returning.is_none() && tick >= self.wander_at {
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
        if self.returning.is_some() && Vec2::new(at.x, at.z) == self.home_point {
            self.returning = None;
            self.damage_by.clear();
            self.combat.restore();
            self.wander_at = next_wander(self.seed, self.id, tick);
        }
        let stopped = walk.move_goal.is_some_and(|goal| {
            self.movement.move_goal().is_none() && goal != Vec2::new(at.x, at.z)
        });
        if stopped {
            if self.melee.is_some() {
                self.return_home();
            }
            return Some(Walk {
                move_goal: None,
                ..walk
            });
        }
        (prior != walk).then_some(walk)
    }
}
