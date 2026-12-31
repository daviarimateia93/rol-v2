//! The space: the authoritative simulation of a map, owning every entity in it (glossary). The
//! top layer of the domain: it orchestrates every operation, records what happened as domain
//! events, and advances one tick at a time when told to (docs/CONVENTIONS.md, sections 5.5,
//! 5.6 and 5.8).
//!
//! Its loop, as `rol-infrastructure` drives it: between two ticks, the operations due at the next
//! tick (entering, walking, teleporting, leaving) are applied, each answered at once with its
//! result; then [`Space::step`] advances every player one tick and tells the walks that changed;
//! then the events are taken ([`Space::take_events`]).
//!
//! **Walks, not positions** (milestone 14, D1 (b)): the space records a player's walk when it
//! changes, never where it is every tick, and every observer follows the walk with `rol-sim`'s
//! arithmetic. A walk changes when the player is told a goal, or when the ground stops it short
//! of its goal; arriving is implied by the walk itself. At most one walk a player a tick is told,
//! taken from the state after the tick's operations (D12 (a)), however many goals it was given.

use std::collections::{BTreeMap, BTreeSet};

use glam::{Vec2, Vec3};
use rol_sim::{GoalRefusal, Tick, Walk, check_goal};
use rol_world::Ground;

use self::casting::effect_change;
pub use self::drop::{DropContents, GroundDrop};
pub use self::projectiles::{ProjectileEnd, ProjectileLaunch, ProjectileResult};
use crate::area::Area;
use crate::combat::{HandStats, MeleeOutcome, MeleePresentation};
use crate::id::{ActorId, CastId, DropId, MonsterId, PlayerId, ProjectileId};
use crate::item::{
    AmmoCategory, EquipmentChange, InventoryState, ItemInstance, ItemLocation, ItemStack,
    RefinementStep,
};
use crate::monster::{Monster, MonsterFactory, SpawnMonsterDenial};
use crate::name::PlayerName;
use crate::player::{
    HealDenial, Player, PlayerFactory, PlayerProfile, ProgressionView, TeleportDenial,
};
use crate::progression::{ProgressionChange, ProgressionRules};
use crate::skill::{Cast, CastDenial, CastPhase, EffectKind, Skill, TimedEffect};
use crate::spatial::SpatialIndex;

mod casting;
mod drop;
mod equipment;
mod fight;
mod progression;
mod projectiles;

/// Something that happened in the space (glossary), recorded by its operations and taken by the
/// infrastructure after each tick, which decides who is told and how.
#[derive(Debug, Clone, PartialEq)]
pub enum DomainEvent {
    PlayerEntered {
        player: PlayerId,
        name: PlayerName,
        position: Vec3,
    },
    PlayerLeft {
        player: PlayerId,
    },
    MonsterSpawned {
        monster: MonsterId,
        kind: u16,
        position: Vec3,
    },
    MonsterWalkChanged {
        monster: MonsterId,
        walk: Walk,
    },
    ApproachChanged {
        player: PlayerId,
        active: bool,
        tick: Tick,
    },
    ActorTurned {
        actor: ActorId,
        facing: Vec2,
        tick: Tick,
    },
    Strike {
        attacker: ActorId,
        defender: ActorId,
        outcome: MeleeOutcome,
        presentation: MeleePresentation,
        tick: Tick,
    },
    ProjectileLaunched(ProjectileLaunch),
    ProjectileEnded(ProjectileEnd),
    RangedAttackBlocked {
        attacker: PlayerId,
        defender: MonsterId,
        tick: Tick,
    },
    RangedAttackEmpty {
        attacker: PlayerId,
        tick: Tick,
    },
    AmmunitionSpent {
        player: PlayerId,
        revision: u64,
        category: AmmoCategory,
        quantity: u16,
        attack: u32,
        wear: Option<(u16, u64)>,
    },
    EquipmentWorn {
        player: PlayerId,
        revision: u64,
        condition: u16,
        repair_quote: u64,
    },
    EquipmentModified {
        player: PlayerId,
        change: Box<EquipmentChange>,
        money: u64,
        tick: Tick,
    },
    CastChanged {
        caster: PlayerId,
        cast: Cast,
        phase: CastPhase,
        tick: Tick,
    },
    CastRevalidationFailed {
        caster: PlayerId,
        execution: CastId,
        reason: CastDenial,
        tick: Tick,
    },
    SkillStateChanged {
        player: PlayerId,
    },
    EffectChanged {
        actor: ActorId,
        effect: TimedEffect,
        active: bool,
        tick: Tick,
    },
    SkillHeal {
        execution: CastId,
        caster: PlayerId,
        target: PlayerId,
        applied: u32,
        health: u32,
        tick: Tick,
    },
    PoisonPulse {
        source: PlayerId,
        target: MonsterId,
        damage: u32,
        health: u32,
        tick: Tick,
    },
    SkillHit {
        execution: CastId,
        caster: PlayerId,
        defender: MonsterId,
        damage: u32,
        health: u32,
        tick: Tick,
    },
    Death {
        actor: ActorId,
        position: Vec3,
        tick: Tick,
    },
    HealthRestored {
        actor: ActorId,
        health: u32,
        tick: Tick,
    },
    PlayerRespawned {
        player: PlayerId,
        position: Vec3,
        health: u32,
        tick: Tick,
    },
    CoinsPickedUp {
        drop: DropId,
        player: PlayerId,
        source: MonsterId,
        coins: u64,
        money: u64,
        tick: Tick,
    },
    DropCreated {
        drop: GroundDrop,
    },
    DropExpired {
        drop: DropId,
        tick: Tick,
    },
    PickupFinished {
        player: PlayerId,
        drop: DropId,
        result: Result<(), PickupDenial>,
        tick: Tick,
    },
    ItemMoved {
        item: ItemInstance,
        from: ItemLocation,
        to: ItemLocation,
        tick: Tick,
    },
    StackPickedUp {
        drop: DropId,
        source: MonsterId,
        player: PlayerId,
        stack: ItemStack,
        tick: Tick,
    },
    StackDiscarded {
        player: PlayerId,
        stack: ItemStack,
        tick: Tick,
    },
    InventoryChanged {
        player: PlayerId,
        inventory: Box<InventoryState>,
        hand: HandStats,
        progression: Option<ProgressionView>,
        appearance_changed: bool,
        wallet: Option<u64>,
        tick: Tick,
    },
    ProgressionChanged {
        player: PlayerId,
        state: ProgressionView,
        change: ProgressionChange,
        tick: Tick,
    },
    VitalityChanged {
        player: PlayerId,
        health: u32,
        maximum_health: u32,
        tick: Tick,
    },
    /// A player's walk changed at the walk's `start` tick (D1 (b)): told a goal (none if it was
    /// where it stands), or stopped short of its goal by the ground (a walk without a goal).
    WalkChanged {
        player: PlayerId,
        walk: Walk,
    },
    /// A player was moved at once: a discontinuity from `tick`, the first tick that shows it.
    PlayerTeleported {
        player: PlayerId,
        position: Vec3,
        tick: Tick,
    },
}

/// Why a player could not enter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnterDenial {
    /// The name breaks the naming rule.
    InvalidName,
    /// The space holds as many players as it may.
    SpaceFull,
    /// Someone in the space has this name, letters compared regardless of case.
    NameTaken,
}

/// Why a walk was refused (milestone 14, D7 (b) with (i)). A goal on ground too steep is not
/// refused: the walking rule stops the player at its foot (docs/DESIGN.md, section 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WalkToDenial {
    UnknownPlayer,
    Dead,
    /// The goal is outside the region, or not a point.
    GoalOutsideRegion,
    /// There is no ground at the goal.
    GoalWithoutGround,
    /// The goal is farther from the player than `rol_sim::MAX_GOAL_DISTANCE`.
    GoalTooFar,
}

/// Why a basic attack intent was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttackDenial {
    UnknownAttacker,
    Dead,
    BrokenWeapon,
    Casting,
    UnknownTarget,
    TargetDead,
    NotHostile,
    TargetTooFar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickupDenial {
    UnknownPlayer,
    Dead,
    Casting,
    UnknownDrop,
    NotOwner,
    MoneyLimit,
    BagFull,
    Interrupted,
}

/// Why a player could not leave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaveDenial {
    UnknownPlayer,
}

/// A space that cannot be made: bad data, found when the server starts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SpaceError {
    /// The spawn point is outside the region.
    SpawnOutsideRegion { spawn: Vec2 },
    /// There is no ground at the spawn point.
    NoGroundAtSpawn { spawn: Vec2 },
    MonsterSpawn {
        kind: u16,
        reason: SpawnMonsterDenial,
    },
}

impl std::fmt::Display for SpaceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SpawnOutsideRegion { spawn } => {
                write!(f, "the spawn point {spawn} is outside the region")
            }
            Self::NoGroundAtSpawn { spawn } => {
                write!(f, "there is no ground at the spawn point {spawn}")
            }
            Self::MonsterSpawn { kind, reason } => {
                write!(f, "cannot place monster kind {kind}: {reason:?}")
            }
        }
    }
}

impl std::error::Error for SpaceError {}

/// The authoritative simulation of a map: its ground, its players by id and its tick.
#[derive(Debug)]
pub struct Space<G> {
    ground: G,
    region: Area,
    capacity: usize,
    factory: PlayerFactory,
    skills: BTreeMap<u16, Skill>,
    progression: Option<ProgressionRules>,
    refinement: BTreeMap<u16, Vec<RefinementStep>>,
    next_refinement: u64,
    /// By id: a `BTreeMap`, so every walk over them has one order (docs/CONVENTIONS.md,
    /// section 6).
    players: BTreeMap<PlayerId, Player>,
    monsters: BTreeMap<MonsterId, Monster>,
    respawns: BTreeMap<(Tick, MonsterId), MonsterFactory>,
    drops: BTreeMap<DropId, GroundDrop>,
    projectiles: BTreeMap<(Tick, ProjectileId), projectiles::Projectile>,
    next_projectile: u64,
    /// The next entity id: only goes up, never reused.
    next_id: u64,
    seed: u64,
    /// The last tick stepped; the state read now is this tick's.
    tick: Tick,
    effects_prepared: bool,
    events: Vec<DomainEvent>,
    /// Players told a goal since the last step: their walks are recorded by the next step, once
    /// each (D12 (a)).
    walked: BTreeSet<PlayerId>,
    /// Where every player stands, for questions of distance (D2 (x)).
    spatial: SpatialIndex,
    monster_positions: SpatialIndex<MonsterId>,
    drop_positions: SpatialIndex<DropId>,
}

fn horizontal(at: Vec3) -> Vec2 {
    Vec2::new(at.x, at.z)
}

impl<G: Ground> Space<G> {
    /// A space over `ground`, covering `region`, holding at most `capacity` players, who enter
    /// as `factory` makes them; at tick 0, empty.
    pub fn new(
        ground: G,
        region: Area,
        capacity: usize,
        factory: PlayerFactory,
    ) -> Result<Self, SpaceError> {
        let spawn = factory.spawn();
        if !region.contains(spawn) {
            return Err(SpaceError::SpawnOutsideRegion { spawn });
        }
        if ground.height(spawn.x, spawn.y).is_none() {
            return Err(SpaceError::NoGroundAtSpawn { spawn });
        }
        Ok(Self {
            ground,
            region,
            capacity,
            factory,
            skills: BTreeMap::new(),
            progression: None,
            refinement: BTreeMap::new(),
            next_refinement: 0,
            players: BTreeMap::new(),
            monsters: BTreeMap::new(),
            respawns: BTreeMap::new(),
            drops: BTreeMap::new(),
            projectiles: BTreeMap::new(),
            next_projectile: 1,
            next_id: 1,
            seed: 0,
            tick: Tick::ZERO,
            effects_prepared: false,
            events: Vec::new(),
            walked: BTreeSet::new(),
            spatial: SpatialIndex::new(),
            monster_positions: SpatialIndex::new(),
            drop_positions: SpatialIndex::new(),
        })
    }

    /// The authored skills available to the players in this space.
    pub fn with_skills(mut self, skills: impl IntoIterator<Item = Skill>) -> Self {
        self.skills = skills.into_iter().map(|skill| (skill.id, skill)).collect();
        self
    }

    pub fn with_refinement(
        mut self,
        rules: impl IntoIterator<Item = (u16, Vec<RefinementStep>)>,
    ) -> Self {
        self.refinement = rules.into_iter().collect();
        self
    }

    /// Populates the space with its initial monsters, or leaves it untouched if a spawn fails.
    pub fn populate_monsters(
        &mut self,
        groups: impl IntoIterator<Item = (MonsterFactory, u16)>,
        seed: u64,
    ) -> Result<(), SpaceError> {
        let mut monsters = Vec::new();
        for (factory, count) in groups {
            for _ in 0..count {
                let id = MonsterId::new(self.next_id + monsters.len() as u64);
                let monster = factory
                    .create(id, &self.ground, self.region, seed, self.tick)
                    .map_err(|reason| SpaceError::MonsterSpawn {
                        kind: factory.kind,
                        reason,
                    })?;
                monsters.push(monster);
            }
        }
        self.next_id += monsters.len() as u64;
        self.seed = seed;
        for monster in monsters {
            self.register_monster(monster);
        }
        Ok(())
    }

    /// A game master's monster starts at the requested point and has one life.
    pub fn spawn_monster(
        &mut self,
        mut kind: MonsterFactory,
        at: Vec2,
    ) -> Result<MonsterId, SpawnMonsterDenial> {
        kind.center = at;
        kind.respawn_ticks = None;
        let id = MonsterId::new(self.next_id);
        let monster = kind.create_at(id, &self.ground, self.region, at, self.seed, self.tick)?;
        self.next_id += 1;
        self.register_monster(monster);
        Ok(id)
    }

    fn register_monster(&mut self, monster: Monster) {
        let id = monster.id();
        self.monster_positions
            .place(id, horizontal(monster.position()));
        self.events.push(DomainEvent::MonsterSpawned {
            monster: id,
            kind: monster.kind(),
            position: monster.position(),
        });
        self.monsters.insert(id, monster);
    }

    /// Restore a living player's health using the console's game master authority.
    pub fn heal_player(&mut self, player: PlayerId) -> Result<u32, HealDenial> {
        let player = self
            .players
            .get_mut(&player)
            .ok_or(HealDenial::UnknownPlayer)?;
        let before = player.health();
        let health = player.heal()?;
        if health != before {
            self.events.push(DomainEvent::HealthRestored {
                actor: ActorId::new(player.id().number()),
                health,
                tick: self.tick.next(),
            });
        }
        Ok(health)
    }

    pub fn monster(&self, id: MonsterId) -> Option<&Monster> {
        self.monsters.get(&id)
    }

    pub fn monsters_within(&self, center: Vec2, distance: f32) -> Vec<(MonsterId, f32)> {
        self.monster_positions.within(center, distance)
    }

    pub fn drop(&self, id: DropId) -> Option<&GroundDrop> {
        self.drops.get(&id)
    }

    pub fn drops_within(&self, center: Vec2, distance: f32) -> Vec<(DropId, f32)> {
        self.drop_positions.within(center, distance)
    }

    /// The last tick stepped.
    pub fn tick(&self) -> Tick {
        self.tick
    }

    /// The ground the space stands on.
    pub fn ground(&self) -> &G {
        &self.ground
    }

    /// The region the space covers.
    pub fn region(&self) -> Area {
        self.region
    }

    /// How many players it may hold.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// The players, by id.
    pub fn players(&self) -> impl ExactSizeIterator<Item = &Player> {
        self.players.values()
    }

    pub fn player(&self, id: PlayerId) -> Option<&Player> {
        self.players.get(&id)
    }

    /// The player with this name, letters compared regardless of case.
    pub fn player_named(&self, name: &str) -> Option<&Player> {
        self.players
            .values()
            .find(|player| player.name().is_same_name_as(name))
    }

    /// A player named `name` enters, standing at the spawn point, with a new id.
    pub fn enter(&mut self, name: &str) -> Result<PlayerId, EnterDenial> {
        self.enter_with_profile(name, None)
    }

    /// Enter with the starting profile assigned by the adapter.
    pub fn enter_with_profile(
        &mut self,
        name: &str,
        profile: Option<PlayerProfile>,
    ) -> Result<PlayerId, EnterDenial> {
        let name = PlayerName::new(name).map_err(|_| EnterDenial::InvalidName)?;
        if self.players.len() >= self.capacity {
            return Err(EnterDenial::SpaceFull);
        }
        if self.player_named(name.as_str()).is_some() {
            return Err(EnterDenial::NameTaken);
        }
        let id = PlayerId::new(self.next_id);
        let mut player = self
            .factory
            .create(id, name.clone(), profile, &self.ground)
            .expect("the space checked the ground at the spawn point when it was made");
        self.next_id += 1;
        self.events.push(DomainEvent::PlayerEntered {
            player: id,
            name,
            position: player.position(),
        });
        player.reset_mana(self.tick.next());
        self.spatial.place(id, horizontal(player.position()));
        self.players.insert(id, player);
        if !self.skills.is_empty() {
            self.events
                .push(DomainEvent::SkillStateChanged { player: id });
        }
        Ok(id)
    }

    /// The player walks to `goal` (x, z) from the next tick, if the goal passes the rule both
    /// sides check (`rol_sim::check_goal`). Its new walk is recorded by the next step.
    pub fn walk_to(&mut self, player: PlayerId, goal: Vec2) -> Result<(), WalkToDenial> {
        if !self.region.contains(goal) {
            return Err(WalkToDenial::GoalOutsideRegion);
        }
        let walker = self
            .players
            .get_mut(&player)
            .ok_or(WalkToDenial::UnknownPlayer)?;
        if walker.health() == 0 {
            return Err(WalkToDenial::Dead);
        }
        let at = walker.position();
        check_goal(&self.ground, Vec2::new(at.x, at.z), goal).map_err(|refusal| match refusal {
            GoalRefusal::NotAPoint => WalkToDenial::GoalOutsideRegion,
            GoalRefusal::NoGround => WalkToDenial::GoalWithoutGround,
            GoalRefusal::TooFar => WalkToDenial::GoalTooFar,
        })?;
        let _ = self.interrupt_cast(player, self.tick.next());
        self.end_approach(player, self.tick.next());
        self.players
            .get_mut(&player)
            .expect("walker known")
            .walk_to(goal);
        self.walked.insert(player);
        Ok(())
    }

    /// A game master's teleport (D9): the player stands at once on the walkable ground at `to`
    /// (x, z), standing still; the next tick is the first to show it.
    pub fn teleport(&mut self, player: PlayerId, to: Vec2) -> Result<(), TeleportDenial> {
        let target = self
            .players
            .get_mut(&player)
            .ok_or(TeleportDenial::UnknownPlayer)?;
        if !self.region.contains(to) {
            return Err(TeleportDenial::OutsideRegion);
        }
        let position = target.teleport(&self.ground, to)?;
        self.cancel_projectiles_from(player, self.tick.next());
        let _ = self.interrupt_cast(player, self.tick.next());
        self.end_approach(player, self.tick.next());
        self.spatial.place(player, horizontal(position));
        self.events.push(DomainEvent::PlayerTeleported {
            player,
            position,
            tick: self.tick.next(),
        });
        Ok(())
    }

    /// The player leaves the space.
    pub fn leave(&mut self, player: PlayerId) -> Result<(), LeaveDenial> {
        if !self.players.contains_key(&player) {
            return Err(LeaveDenial::UnknownPlayer);
        }
        let tick = self.tick.next();
        let _ = self.interrupt_cast(player, tick);
        self.end_approach(player, tick);
        let leaving = self
            .players
            .remove(&player)
            .expect("the player was present through cancellation");
        self.cancel_projectiles_from(player, tick);
        self.discard_inventory(player, leaving.inventory(), tick);
        self.events.extend(
            leaving
                .active_effects()
                .map(|effect| effect_change(player.number(), effect, false, tick)),
        );
        self.walked.remove(&player);
        self.spatial.remove(player);
        for monster in self.monsters.values_mut() {
            monster.forget_attacker(player);
            self.events.extend(
                monster
                    .retain_effects(|effect| {
                        effect.kind != EffectKind::Poison || effect.source != player
                    })
                    .into_iter()
                    .flatten()
                    .map(|effect| effect_change(monster.id().number(), effect, false, tick)),
            );
        }
        self.events.push(DomainEvent::PlayerLeft { player });
        Ok(())
    }

    /// One tick: every player walks one step by the walking rule, in id order. Then the walks
    /// that changed this tick are recorded, one a player (D12 (a)): a player told a goal walks
    /// from where it stood before the step; a player the ground stopped short of its goal stands
    /// where it stopped, which is where it stood before the step (a stopped tick does not move).
    pub fn step(&mut self) {
        let tick = self.tick.next();
        self.prepare_tick();
        self.advance_lifecycles(tick);
        self.prepare_player_approaches(tick);
        let mut blocked = Vec::new();
        for player in self.players.values_mut() {
            let id = player.id();
            // the walk it was told this tick, from where it stands before the step
            let told = self.walked.contains(&id).then(|| player.walk(tick));
            let stopped = player.step(&self.ground, tick);
            if stopped.is_some() && player.has_approach() {
                blocked.push(id);
            }
            self.spatial.place(id, horizontal(player.position()));
            if let Some(walk) = stopped.or(told) {
                self.events
                    .push(DomainEvent::WalkChanged { player: id, walk });
            }
        }
        self.walked.clear();
        for id in blocked {
            self.end_approach(id, tick);
            self.walked.remove(&id);
        }
        for monster in self.monsters.values_mut() {
            let id = monster.id();
            let effects_before = monster.effects();
            let here = horizontal(monster.position());
            let nearby = monster.notice_distance().map_or_else(Vec::new, |distance| {
                let mut nearby = self.spatial.within(here, distance);
                nearby.sort_by(|(left_id, left), (right_id, right)| {
                    left.total_cmp(right).then(left_id.cmp(right_id))
                });
                nearby
            });
            let live = |id| self.players.get(&id).filter(|player| player.health() > 0);
            let previously_vulnerable = monster.is_vulnerable();
            monster.notice(
                tick,
                |id| live(id).map(|player| horizontal(player.position())),
                nearby.into_iter().map(|(id, _)| id),
            );
            if previously_vulnerable && !monster.is_vulnerable() {
                projectiles::cancel_to(
                    &mut self.projectiles,
                    &mut self.events,
                    id,
                    monster.position(),
                    tick,
                );
            }
            let focus = monster
                .melee_target()
                .and_then(live)
                .map(|player| (horizontal(player.position()), player.radius()));
            let previous_health = monster.health();
            if let Some(walk) = monster.step(&self.ground, self.region, tick, focus) {
                self.events
                    .push(DomainEvent::MonsterWalkChanged { monster: id, walk });
            }
            self.events.extend(
                effects_before
                    .iter()
                    .filter(|effect| !monster.effects().contains(effect.kind))
                    .map(|effect| effect_change(id.number(), effect, false, tick)),
            );
            if monster.health() > previous_health {
                self.events.push(DomainEvent::HealthRestored {
                    actor: ActorId::new(id.number()),
                    health: monster.health(),
                    tick,
                });
            }
            self.monster_positions
                .place(id, horizontal(monster.position()));
        }
        self.resolve_fight(tick);
        self.resolve_projectiles(tick);
        self.resolve_pulses(tick);
        self.resolve_casts(tick);
        for player in self.players.values_mut() {
            let [health, mana] = player.recover_from_items(tick);
            if health {
                self.events.push(DomainEvent::HealthRestored {
                    actor: ActorId::new(player.id().number()),
                    health: player.health(),
                    tick,
                });
            }
            if player.recover_mana(tick) || mana {
                self.events.push(DomainEvent::SkillStateChanged {
                    player: player.id(),
                });
            }
        }
        self.tick = tick;
        self.effects_prepared = false;
    }

    /// Every player within `distance` of `center` (x, z), with its distance, by id (D2): through
    /// the spatial index, never a scan of every player.
    pub fn players_within(&self, center: Vec2, distance: f32) -> Vec<(PlayerId, f32)> {
        self.spatial.within(center, distance)
    }

    /// The events recorded since they were last taken, in the order they happened.
    pub fn take_events(&mut self) -> Vec<DomainEvent> {
        std::mem::take(&mut self.events)
    }
}

#[cfg(test)]
mod tests;
