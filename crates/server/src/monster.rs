//! The monster aggregate owns its position, wander timing and spawn area (milestone 15, D3).

use std::cmp::Reverse;
use std::collections::{BTreeMap, VecDeque};

use glam::{Vec2, Vec3};
use rol_sim::{
    Chase, ChaseWalk, Movement, TICKS_PER_SECOND, Tick, Walk, is_walkable, monster_path,
};
use rol_world::Ground;

use crate::area::Area;
use crate::combat::Combat;
use crate::combat::{CombatProfile, MeleeDefence, MeleePresentation, Strike};
use crate::facing::Facing;
use crate::id::{MonsterId, PlayerId};
use crate::item::{Equipment, ItemStack};
use crate::random::roll;
use crate::skill::{TimedEffect, TimedEffects};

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
    pub magical_resistance: u16,
    pub walking_speed: f32,
    pub chasing_speed: f32,
    /// An aggressive kind notices players nearby. Retaliating kinds have no notice radius.
    pub notice_distance: Option<f32>,
    pub leash: f32,
    pub respawn_ticks: Option<u64>,
    pub coins: [u64; 2],
    pub experience: u32,
    pub equipment: Option<Equipment>,
    pub equipment_drop: crate::item::EquipmentDrop,
    pub supplies: [Option<ItemStack>; 2],
    pub center: Vec2,
    pub radius: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpawnMonsterDenial {
    InvalidArea,
    InvalidSpeed,
    NoWalkablePoint,
    OutsideRegion,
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
    facing: Facing,
    seed: u64,
    wander_at: Tick,
    died_at: Option<Tick>,
    damage_by: BTreeMap<PlayerId, u32>,
    melee: Option<(PlayerId, Chase)>,
    /// While evading, true once the return walk has been issued.
    returning: Option<bool>,
    legs: VecDeque<Vec2>,
    retry_chase_at: Tick,
    retry_return_at: Tick,
    effects: TimedEffects,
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
        let point = self
            .walkable_point(ground, region, seed, id, tick, SPAWN_POSITION)
            .ok_or(SpawnMonsterDenial::NoWalkablePoint)?;
        self.create_at(id, ground, region, point, seed, tick)
    }

    pub(crate) fn create_at(
        self,
        id: MonsterId,
        ground: &(impl Ground + ?Sized),
        region: Area,
        point: Vec2,
        seed: u64,
        tick: Tick,
    ) -> Result<Monster, SpawnMonsterDenial> {
        if !region.contains(point) {
            return Err(SpawnMonsterDenial::OutsideRegion);
        }
        if !ground.gradient(point.x, point.y).is_some_and(is_walkable) {
            return Err(SpawnMonsterDenial::NoWalkablePoint);
        }
        if [self.walking_speed, self.chasing_speed]
            .into_iter()
            .any(|speed| !speed.is_finite() || speed <= 0.0)
        {
            return Err(SpawnMonsterDenial::InvalidSpeed);
        }
        let movement = Movement::standing(ground, point, self.walking_speed)
            .map_err(|_| SpawnMonsterDenial::NoWalkablePoint)?;
        Ok(Monster {
            id,
            kind: self.kind,
            combat: Combat::new(self.combat),
            home: self,
            home_point: point,
            movement,
            facing: Facing::default(),
            seed,
            wander_at: next_wander(seed, id, tick),
            died_at: None,
            damage_by: BTreeMap::new(),
            melee: None,
            returning: None,
            legs: VecDeque::new(),
            retry_chase_at: Tick::ZERO,
            retry_return_at: Tick::ZERO,
            effects: TimedEffects::default(),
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

    pub(crate) fn melee_presentation(&self) -> MeleePresentation {
        MeleePresentation {
            visual: None,
            interval_ticks: self.combat.hand().interval_ticks,
        }
    }

    pub fn radius(&self) -> f32 {
        self.combat.radius()
    }

    pub fn active_effects(&self) -> impl Iterator<Item = TimedEffect> {
        self.effects.iter()
    }

    pub(crate) fn effects(&self) -> TimedEffects {
        self.effects
    }

    pub(crate) fn apply_effect(&mut self, effect: TimedEffect) -> TimedEffect {
        self.effects.apply(effect)
    }

    pub(crate) fn retain_effects(
        &mut self,
        keep: impl Fn(TimedEffect) -> bool,
    ) -> [Option<TimedEffect>; 3] {
        self.effects.retain(keep)
    }

    pub(crate) fn poison_due(&mut self, tick: Tick) -> Option<(PlayerId, u32)> {
        self.effects.due_poison(tick)
    }

    pub(crate) fn magical_damage(&self, amount: u32) -> u32 {
        amount
            .saturating_sub(u32::from(self.home.magical_resistance))
            .max(1)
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
        self.effects = TimedEffects::default();
        self.melee = None;
        self.legs.clear();
        self.returning = Some(false);
    }

    /// Keep a living target inside the leash. On loss, prefer a valid contributor before noticing
    /// someone else. The space supplies positions; the monster decides whom to fight.
    pub(crate) fn notice(
        &mut self,
        tick: Tick,
        player_position: impl Fn(PlayerId) -> Option<Vec2>,
        nearby: impl IntoIterator<Item = PlayerId>,
    ) {
        if !self.is_vulnerable() {
            return;
        }
        let at = self.position();
        if !self.within_leash(Vec2::new(at.x, at.z)) {
            if tick >= self.retry_return_at {
                self.return_home();
            }
            return;
        }
        if tick < self.retry_chase_at {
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
            self.legs.clear();
            self.melee = Some((target, Chase::default()));
        } else if self.melee.is_some() {
            self.return_home();
        }
    }

    pub fn maximum_health(&self) -> u32 {
        self.combat.maximum_health()
    }

    pub(crate) fn melee_defence(&self) -> MeleeDefence {
        self.combat.defence()
    }

    pub(crate) fn strike(
        &mut self,
        target: PlayerId,
        tick: Tick,
        squared: f32,
        defence: MeleeDefence,
    ) -> Option<Strike> {
        if !self.is_vulnerable() || self.melee_target() != Some(target) {
            return None;
        }
        self.combat.strike(
            self.seed,
            self.id.number(),
            target.number(),
            tick,
            squared,
            defence,
        )
    }

    pub(crate) fn forget_attacker(&mut self, player: PlayerId) {
        self.damage_by.remove(&player);
    }

    pub(crate) fn contributors(&self) -> impl Iterator<Item = (PlayerId, u32)> + Clone + '_ {
        self.damage_by
            .iter()
            .map(|(&player, &damage)| (player, damage))
    }

    pub(crate) fn top_contributor(&self) -> Option<PlayerId> {
        self.damage_by
            .iter()
            .max_by_key(|(id, damage)| (**damage, Reverse(**id)))
            .map(|(&id, _)| id)
    }

    pub(crate) fn take_damage(
        &mut self,
        attacker: PlayerId,
        damage: u64,
        tick: Tick,
        retaliate: bool,
    ) -> u32 {
        if !self.is_vulnerable() {
            return 0;
        }
        let dealt = self.combat.take_damage(damage);
        *self.damage_by.entry(attacker).or_default() += dealt;
        if retaliate && tick >= self.retry_return_at && tick >= self.retry_chase_at {
            self.melee.get_or_insert((attacker, Chase::default()));
        }
        if !self.combat.alive() {
            let at = self.position();
            self.movement = self.movement.walk_to(Vec2::new(at.x, at.z));
            self.died_at = Some(tick);
            self.effects = TimedEffects::default();
            self.melee = None;
        }
        dealt
    }

    pub fn position(&self) -> Vec3 {
        self.movement.position()
    }

    pub fn facing(&self) -> Vec2 {
        self.facing.direction()
    }

    pub(crate) fn face_melee_target(&mut self, target: Vec3, radius: f32) -> Option<Vec2> {
        self.facing
            .at_melee_range(self.movement, target, self.combat.reach(radius))
    }

    pub fn walk(&self, start: Tick) -> Walk {
        Walk {
            start,
            from: self.position(),
            move_goal: self.movement.move_goal(),
            speed: self.movement.speed(),
        }
    }

    fn return_path(&self, ground: &(impl Ground + ?Sized), here: Vec2) -> Option<Vec<Vec2>> {
        monster_path(ground, here, self.home_point, 0.0).or_else(|| {
            // A spawn on the map's border can be walkable even when the supercover touches
            // unloaded squares beside it. Prove the direct return with ordinary walking.
            let mut walk = Movement::described(
                self.position(),
                Some(self.home_point),
                self.home.walking_speed,
            );
            for _ in 0..1024 {
                walk = walk.step(ground);
                if !walk.is_walking() {
                    let at = walk.position();
                    return (Vec2::new(at.x, at.z) == self.home_point)
                        .then(|| vec![self.home_point]);
                }
            }
            None
        })
    }

    fn end_failed_return(&mut self, tick: Tick) {
        self.returning = None;
        self.legs.clear();
        self.damage_by.clear();
        self.retry_return_at = Tick::new(tick.number() + MIN_WANDER_TICKS);
        self.wander_at = self.retry_return_at;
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
        let from = self.position();
        let here = Vec2::new(from.x, from.z);
        if let (Some((_, chase)), Some((target, radius))) = (&mut self.melee, target) {
            let range = self.combat.reach(radius);
            let route_active = self.movement.is_walking() || !self.legs.is_empty();
            let goal = match chase.approach(tick, here, target, range, route_active) {
                ChaseWalk::MoveTo(_) => match monster_path(ground, here, target, range) {
                    Some(path) => {
                        self.legs = path.into();
                        self.legs.pop_front()
                    }
                    None => {
                        self.retry_chase_at = Tick::new(tick.number() + MIN_WANDER_TICKS);
                        self.return_home();
                        None
                    }
                },
                ChaseWalk::Stop => {
                    self.legs.clear();
                    None
                }
                ChaseWalk::Hold => self.movement.move_goal().or_else(|| self.legs.pop_front()),
            };
            self.movement = Movement::described(
                from,
                goal,
                self.effects.movement_speed(self.home.chasing_speed),
            );
        }
        if let Some(issued) = self.returning {
            let goal = if issued {
                self.movement.move_goal().or_else(|| self.legs.pop_front())
            } else {
                match self.return_path(ground, here) {
                    Some(route) => {
                        self.returning = Some(true);
                        self.legs = route.into();
                        self.legs.pop_front()
                    }
                    None => {
                        self.end_failed_return(tick);
                        None
                    }
                }
            };
            self.movement = Movement::described(from, goal, self.home.walking_speed);
        } else if self.melee.is_none() {
            let speed = self.effects.movement_speed(self.home.walking_speed);
            self.movement = Movement::described(from, self.movement.move_goal(), speed);
            if tick >= self.wander_at {
                self.wander_at = next_wander(self.seed, self.id, tick);
                if let Some(goal) = self.home.walkable_point(
                    ground,
                    region,
                    self.seed,
                    self.id,
                    tick,
                    WANDER_POSITION,
                ) {
                    self.movement = self.movement.walk_to(goal);
                }
            }
        }
        let walk = self.walk(tick);
        self.movement = self.movement.step(ground);
        let at = self.position();
        self.facing.observe_walk(walk, at);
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
            if self.returning.is_some() {
                self.end_failed_return(tick);
            }
            if self.melee.is_some() {
                self.retry_chase_at = Tick::new(tick.number() + MIN_WANDER_TICKS);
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

#[test]
fn a_monster_can_return_to_a_walkable_home_on_the_grid_boundary() {
    let ground = rol_world::Heightmap::flat(33, 1.0, Vec2::ZERO, 0.0).unwrap();
    let region = Area {
        min: Vec2::ZERO,
        max: Vec2::splat(32.0),
    };
    let home = Vec2::new(0.0, 16.0);
    let factory = MonsterFactory {
        kind: 1,
        magical_resistance: 1,
        combat: CombatProfile {
            health: 60,
            melee: crate::PrimaryAttributes::default().melee(10),
            interval_ticks: 30,
            range: 2.0,
            radius: 0.25,
        },
        walking_speed: 2.0,
        chasing_speed: 4.5,
        notice_distance: None,
        leash: 30.0,
        respawn_ticks: None,
        coins: [1, 5],
        equipment_drop: Default::default(),
        supplies: [None; 2],
        experience: 0,
        equipment: None,
        center: home,
        radius: 20.0,
    };
    let mut monster = factory
        .create_at(MonsterId::new(1), &ground, region, home, 1, Tick::ZERO)
        .unwrap();
    monster.movement =
        Movement::standing(&ground, Vec2::new(2.0, 16.0), factory.walking_speed).unwrap();
    monster.take_damage(PlayerId::new(2), 8, Tick::ZERO, true);
    monster.return_home();
    for tick in 1..=21 {
        monster.step(&ground, region, Tick::new(tick), None);
    }
    assert_eq!(monster.position(), Vec3::new(home.x, 0.0, home.y));
    assert_eq!(monster.health(), 60);
    assert!(monster.is_vulnerable());
}
