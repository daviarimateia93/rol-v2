//! Combat and pickup interactions between the space's aggregates.

use std::collections::BTreeSet;

use glam::{Vec2, Vec3};
use rol_sim::{TICKS_PER_SECOND, Tick};
use rol_world::Ground;

use super::casting::effect_change;
use super::projectiles::{ProjectileLaunch, ProjectileResult, impact_position};
use super::{AttackDenial, DomainEvent, PickupDenial, Space, horizontal};
use super::{DropContents, GroundDrop};
use crate::combat::{MeleeOutcome, MeleePresentation, Strike};
use crate::id::{ActorId, CastId, DropId, ItemInstanceId, MonsterId, PlayerId};
use crate::item::{EquipmentDenial, InventoryDenial, ItemInstance, ItemLocation};
use crate::monster::MonsterFactory;
use crate::random::inclusive;

const ATTACK_LIMIT: f32 = 170.0;
const PICKUP_RANGE: f32 = 2.0;
const DROP_TICKS: u64 = 60 * TICKS_PER_SECOND as u64;
const CORPSE_TICKS: u64 = 3 * TICKS_PER_SECOND as u64;
const DROP_ROLL: u64 = 0x4200_0000_0000_0000;

pub(super) enum HitKind {
    Melee {
        critical: bool,
        presentation: MeleePresentation,
    },
    Projectile {
        launch: ProjectileLaunch,
        critical: bool,
    },
    Skill(CastId),
    Poison,
}

impl<G: Ground> Space<G> {
    /// Set the player's basic attack target. Strikes and movement run on the next tick.
    pub fn attack(&mut self, attacker: PlayerId, target: ActorId) -> Result<(), AttackDenial> {
        let player = self
            .players
            .get(&attacker)
            .ok_or(AttackDenial::UnknownAttacker)?;
        if player.health() == 0 {
            return Err(AttackDenial::Dead);
        }
        if player.cast().is_some() {
            return Err(AttackDenial::Casting);
        }
        if player.broken_hand() {
            return Err(AttackDenial::BrokenWeapon);
        }
        if self.players.contains_key(&PlayerId::new(target.number())) {
            return Err(AttackDenial::NotHostile);
        }
        let id = MonsterId::new(target.number());
        let monster = self.monsters.get(&id).ok_or(AttackDenial::UnknownTarget)?;
        if monster.health() == 0 {
            return Err(AttackDenial::TargetDead);
        }
        if horizontal(player.position()).distance_squared(horizontal(monster.position()))
            > ATTACK_LIMIT * ATTACK_LIMIT
        {
            return Err(AttackDenial::TargetTooFar);
        }
        if player.pickup_target().is_some() {
            self.end_approach(attacker, self.tick.next());
        }
        if self
            .players
            .get_mut(&attacker)
            .expect("attacker was just found")
            .attack(id)
        {
            self.events.push(DomainEvent::ApproachChanged {
                player: attacker,
                active: true,
                tick: self.tick.next(),
            });
        }
        Ok(())
    }

    /// Approach a reserved drop. Its transfer is reported when the approach ends.
    pub fn pick_up(&mut self, id: PlayerId, target: DropId) -> Result<(), PickupDenial> {
        let actor = self.players.get(&id).ok_or(PickupDenial::UnknownPlayer)?;
        if actor.health() == 0 {
            return Err(PickupDenial::Dead);
        }
        if actor.cast().is_some() {
            return Err(PickupDenial::Casting);
        }
        let loot = self.drops.get(&target).ok_or(PickupDenial::UnknownDrop)?;
        if loot.expires <= self.tick.next() {
            return Err(PickupDenial::UnknownDrop);
        }
        if loot.owner != id {
            return Err(PickupDenial::NotOwner);
        }
        if let DropContents::Coins(coins) = loot.contents
            && actor.money().checked_add(coins).is_none()
        {
            return Err(PickupDenial::MoneyLimit);
        }
        if actor
            .pickup_target()
            .is_some_and(|previous| previous != target)
        {
            self.end_approach(id, self.tick.next());
        }
        let actor = self
            .players
            .get_mut(&id)
            .expect("the player was just found");
        if actor.begin_pickup(target) {
            self.events.push(DomainEvent::ApproachChanged {
                player: id,
                active: true,
                tick: self.tick.next(),
            });
        }
        Ok(())
    }

    pub fn cancel_approach(&mut self, player: PlayerId) -> Result<(), AttackDenial> {
        let actor = self
            .players
            .get(&player)
            .ok_or(AttackDenial::UnknownAttacker)?;
        if actor.health() == 0 {
            return Err(AttackDenial::Dead);
        }
        self.end_approach(player, self.tick.next());
        Ok(())
    }

    pub(super) fn end_approach(&mut self, id: PlayerId, tick: Tick) {
        self.finish_approach(id, tick, Err(PickupDenial::Interrupted));
    }

    fn finish_approach(&mut self, id: PlayerId, tick: Tick, pickup: Result<(), PickupDenial>) {
        if let Some(player) = self.players.get_mut(&id)
            && cancel(player, tick, pickup, &mut self.events)
        {
            self.walked.insert(id);
        }
    }

    pub(super) fn advance_lifecycles(&mut self, tick: Tick) {
        for (id, player) in &mut self.players {
            if let Some(position) = player.respawn_if_due(&self.ground, self.factory.spawn(), tick)
            {
                self.spatial.place(*id, horizontal(position));
                self.events.push(DomainEvent::PlayerRespawned {
                    player: *id,
                    position,
                    health: player.health(),
                    tick,
                });
                if !self.skills.is_empty() {
                    self.events
                        .push(DomainEvent::SkillStateChanged { player: *id });
                }
            }
        }
        self.monsters.retain(|id, monster| {
            let expired = monster
                .corpse_since()
                .is_some_and(|death| tick.number() - death.number() >= CORPSE_TICKS);
            if expired {
                self.monster_positions.remove(*id);
            }
            !expired
        });
        self.drops.retain(|id, loot| {
            if loot.expires <= tick {
                self.drop_positions.remove(*id);
                self.events
                    .push(DomainEvent::DropExpired { drop: *id, tick });
                if let DropContents::Equipment(item) = loot.contents {
                    self.events.push(DomainEvent::ItemMoved {
                        item,
                        from: ItemLocation::Ground(*id),
                        to: ItemLocation::Expired,
                        tick,
                    });
                }
                false
            } else {
                true
            }
        });
        while let Some(due) = self.respawns.first_entry() {
            let (at, id) = *due.key();
            if at > tick {
                break;
            }
            let factory = due.remove();
            if self.populate_monsters([(factory, 1)], self.seed).is_err() {
                self.respawns.insert((tick.next(), id), factory);
            }
        }
    }

    pub(super) fn prepare_player_approaches(&mut self, tick: Tick) {
        for (id, player) in &mut self.players {
            let changed = if let Some(target) = player.attack_target() {
                if let Some(defender) = self
                    .monsters
                    .get(&target)
                    .filter(|monster| monster.health() > 0)
                {
                    player.approach(tick, horizontal(defender.position()), defender.radius())
                } else {
                    cancel(
                        player,
                        tick,
                        Err(PickupDenial::Interrupted),
                        &mut self.events,
                    )
                }
            } else if let Some(target) = player.pickup_target() {
                if let Some(loot) = self.drops.get(&target) {
                    player.approach_drop(tick, horizontal(loot.position), PICKUP_RANGE)
                } else {
                    cancel(
                        player,
                        tick,
                        Err(PickupDenial::UnknownDrop),
                        &mut self.events,
                    )
                }
            } else {
                false
            };
            if changed {
                self.walked.insert(*id);
            }
        }
    }

    pub(super) fn resolve_fight(&mut self, tick: Tick) {
        let order: BTreeSet<_> = self
            .players
            .values()
            .filter(|player| player.has_approach())
            .map(|player| player.id().number())
            .chain(
                self.monsters
                    .values()
                    .filter(|monster| monster.melee_target().is_some())
                    .map(|monster| monster.id().number()),
            )
            .collect();
        for id in order {
            let player = PlayerId::new(id);
            if let Some(actor) = self.players.get(&player) {
                if let Some(target) = actor.attack_target() {
                    self.player_strikes(player, target, tick);
                } else if let Some(drop) = actor.pickup_target() {
                    self.collect(player, drop, tick);
                }
            } else {
                self.monster_strikes(MonsterId::new(id), tick);
            }
        }
    }

    fn player_strikes(&mut self, id: PlayerId, target: MonsterId, tick: Tick) {
        let Some(defender) = self
            .monsters
            .get_mut(&target)
            .filter(|monster| monster.is_vulnerable())
        else {
            return;
        };
        let player = self
            .players
            .get_mut(&id)
            .expect("the player is in the action order");
        let distance =
            horizontal(player.position()).distance_squared(horizontal(defender.position()));
        if let Some(facing) = player.face_attack_target(defender.position(), defender.radius()) {
            self.events.push(DomainEvent::ActorTurned {
                actor: ActorId::new(id.number()),
                facing,
                tick,
            });
        }
        if let Some(speed) = player.projectile_speed() {
            self.release_projectile(id, target, tick, speed);
            return;
        }
        let presentation = player.melee_presentation();
        let Some(strike) =
            player.strike(self.seed, tick, target, distance, defender.melee_defence())
        else {
            return;
        };
        self.apply_weapon_wear(id, tick, false);
        match strike {
            Strike::Landed { damage, critical } => {
                self.hit_monster(
                    id,
                    target,
                    damage,
                    HitKind::Melee {
                        critical,
                        presentation,
                    },
                    tick,
                );
            }
            Strike::Miss => self.events.push(DomainEvent::Strike {
                attacker: ActorId::new(id.number()),
                defender: ActorId::new(target.number()),
                outcome: MeleeOutcome::Miss,
                presentation,
                tick,
            }),
        }
    }

    pub(super) fn hit_monster(
        &mut self,
        caster: PlayerId,
        target: MonsterId,
        damage: u64,
        kind: HitKind,
        tick: Tick,
    ) {
        let Some(defender) = self
            .monsters
            .get_mut(&target)
            .filter(|monster| monster.is_vulnerable())
        else {
            return;
        };
        let effects_before = defender.effects();
        let retaliate = self
            .players
            .get(&caster)
            .is_some_and(|player| player.health() > 0);
        let damage = defender.take_damage(caster, damage, tick, retaliate);
        let health = defender.health();
        self.events.push(match kind {
            HitKind::Melee {
                critical,
                presentation,
            } => DomainEvent::Strike {
                attacker: ActorId::new(caster.number()),
                defender: ActorId::new(target.number()),
                outcome: MeleeOutcome::landed(damage, health, critical),
                presentation,
                tick,
            },
            HitKind::Projectile { launch, critical } => launch.end(
                impact_position(defender),
                tick,
                ProjectileResult::Attack(MeleeOutcome::landed(damage, health, critical)),
            ),
            HitKind::Poison => DomainEvent::PoisonPulse {
                source: caster,
                target,
                damage,
                health,
                tick,
            },
            HitKind::Skill(execution) => DomainEvent::SkillHit {
                execution,
                caster,
                defender: target,
                damage,
                health,
                tick,
            },
        });
        if health != 0 {
            return;
        }
        self.events.extend(
            effects_before
                .iter()
                .map(|effect| effect_change(target.number(), effect, false, tick)),
        );
        let position = defender.position();
        let home = defender.home();
        let owner = defender.top_contributor();
        let awards = if self.progression.is_some() {
            super::progression::experience_shares(
                home.experience,
                defender.contributors().filter(|(id, _)| {
                    self.players
                        .get(id)
                        .is_some_and(|player| player.health() != 0)
                }),
            )
        } else {
            Vec::new()
        };
        self.cancel_projectiles_to(target, position, tick);
        self.events.push(DomainEvent::Death {
            actor: ActorId::new(target.number()),
            position,
            tick,
        });
        for (player, amount) in awards {
            self.award_experience(player, amount, tick);
        }
        for (player_id, player) in &mut self.players {
            if player.attack_target() == Some(target)
                && cancel(
                    player,
                    tick,
                    Err(PickupDenial::Interrupted),
                    &mut self.events,
                )
            {
                self.walked.insert(*player_id);
            }
        }
        if let Some(delay) = home.respawn_ticks {
            self.respawns
                .insert((Tick::new(tick.number() + delay), target), home);
        }
        if let Some(owner) = owner {
            self.drop_loot(owner, target, position, home, tick);
        }
    }

    fn drop_loot(
        &mut self,
        owner: PlayerId,
        source: MonsterId,
        position: Vec3,
        home: MonsterFactory,
        tick: Tick,
    ) {
        let [min, max] = home.coins;
        let coins = inclusive(
            self.seed,
            source.number(),
            tick.number(),
            DROP_ROLL,
            min,
            max,
        );
        self.place_drop(owner, source, position, DropContents::Coins(coins), tick);
        let center = horizontal(position);
        let points = [
            Vec2::X,
            -Vec2::X,
            Vec2::Y,
            -Vec2::Y,
            Vec2::ONE,
            -Vec2::ONE,
            Vec2::new(1.0, -1.0),
            Vec2::new(-1.0, 1.0),
        ]
        .map(|direction| {
            let point = center + direction * 0.8;
            self.region
                .contains(point)
                .then(|| self.ground.height(point.x, point.y))
                .flatten()
                .map(|height| Vec3::new(point.x, height, point.y))
        });
        let mut offsets = points.into_iter().flatten();
        if let Some(equipment) = home.equipment {
            let item = ItemInstance::from_drop(
                ItemInstanceId::new(self.next_id),
                equipment,
                home.equipment_drop,
                self.seed,
                tick,
            );
            self.next_id += 1;
            let at = offsets.next().unwrap_or(position);
            let drop = self.place_drop(owner, source, at, DropContents::Equipment(item), tick);
            self.events.push(DomainEvent::ItemMoved {
                item,
                from: ItemLocation::Monster(source),
                to: ItemLocation::Ground(drop),
                tick,
            });
        }
        for stack in home.supplies.into_iter().flatten() {
            let at = offsets.next().unwrap_or(position);
            self.place_drop(owner, source, at, DropContents::Stack(stack), tick);
        }
    }

    fn place_drop(
        &mut self,
        owner: PlayerId,
        source: MonsterId,
        position: Vec3,
        contents: DropContents,
        tick: Tick,
    ) -> DropId {
        let id = DropId::new(self.next_id);
        self.next_id += 1;
        self.drop_positions.place(id, horizontal(position));
        let drop = GroundDrop {
            id,
            owner,
            source,
            position,
            contents,
            born: tick,
            expires: Tick::new(tick.number() + DROP_TICKS),
        };
        self.drops.insert(id, drop);
        self.events.push(DomainEvent::DropCreated { drop });
        id
    }

    fn monster_strikes(&mut self, id: MonsterId, tick: Tick) {
        let monster = self
            .monsters
            .get_mut(&id)
            .expect("the monster is in the action order");
        let Some(target) = monster.melee_target() else {
            return;
        };
        let Some(player) = self
            .players
            .get_mut(&target)
            .filter(|player| player.health() > 0)
        else {
            return;
        };
        let distance =
            horizontal(monster.position()).distance_squared(horizontal(player.position()));
        if let Some(facing) = monster.face_melee_target(player.position(), player.radius()) {
            self.events.push(DomainEvent::ActorTurned {
                actor: ActorId::new(id.number()),
                facing,
                tick,
            });
        }
        let Some(strike) = monster.strike(target, tick, distance, player.melee_defence()) else {
            return;
        };
        let outcome = match strike {
            Strike::Miss => MeleeOutcome::Miss,
            Strike::Landed { damage, critical } => {
                let applied = player.take_damage(damage, tick);
                MeleeOutcome::landed(applied, player.health(), critical)
            }
        };
        let health = player.health();
        self.events.push(DomainEvent::Strike {
            attacker: ActorId::new(id.number()),
            defender: ActorId::new(target.number()),
            outcome,
            presentation: monster.melee_presentation(),
            tick,
        });
        if health == 0 {
            let removed = player.retain_effects(|_| false);
            if removed.iter().any(Option::is_some) {
                self.walked.insert(target);
                self.events.extend(
                    removed
                        .into_iter()
                        .flatten()
                        .map(|effect| effect_change(target.number(), effect, false, tick)),
                );
            }
            self.events.push(DomainEvent::Death {
                actor: ActorId::new(target.number()),
                position: player.position(),
                tick,
            });
            self.cancel_projectiles_from(target, tick);
            let _ = self.interrupt_cast(target, tick);
            self.finish_approach(target, tick, Err(PickupDenial::Dead));
            for monster in self.monsters.values_mut() {
                monster.forget_attacker(target);
            }
        }
    }

    fn collect(&mut self, id: PlayerId, target: DropId, tick: Tick) {
        let Some(loot) = self.drops.get(&target).copied() else {
            self.finish_approach(id, tick, Err(PickupDenial::UnknownDrop));
            return;
        };
        let player = self
            .players
            .get_mut(&id)
            .expect("the player is in the action order");
        if horizontal(player.position()).distance_squared(horizontal(loot.position))
            > PICKUP_RANGE * PICKUP_RANGE
        {
            return;
        }
        let result = if player.health() == 0 {
            Err(PickupDenial::Dead)
        } else if loot.owner != id {
            Err(PickupDenial::NotOwner)
        } else {
            match loot.contents {
                DropContents::Coins(coins) => match player.credit_drop(coins) {
                    Some(money) => {
                        self.events.push(DomainEvent::CoinsPickedUp {
                            drop: target,
                            player: id,
                            source: loot.source,
                            coins,
                            money,
                            tick,
                        });
                        Ok(())
                    }
                    None => Err(PickupDenial::MoneyLimit),
                },
                DropContents::Equipment(item) => player
                    .collect_item(item)
                    .map_err(|denial| match denial {
                        EquipmentDenial::BagFull => PickupDenial::BagFull,
                        EquipmentDenial::Dead => PickupDenial::Dead,
                        EquipmentDenial::Casting => PickupDenial::Casting,
                        _ => unreachable!("collection only checks the player and free bag space"),
                    })
                    .map(|()| {
                        self.events.push(DomainEvent::ItemMoved {
                            item,
                            from: ItemLocation::Ground(target),
                            to: ItemLocation::Bag(id),
                            tick,
                        });
                        self.inventory_changed(id, false, tick);
                    }),
                DropContents::Stack(stack) => player
                    .collect_stack(stack)
                    .map_err(|denial| match denial {
                        InventoryDenial::BagFull => PickupDenial::BagFull,
                        InventoryDenial::Dead => PickupDenial::Dead,
                        InventoryDenial::Casting => PickupDenial::Casting,
                        _ => unreachable!("stack collection checks only eligibility and capacity"),
                    })
                    .map(|()| {
                        self.events.push(DomainEvent::StackPickedUp {
                            drop: target,
                            source: loot.source,
                            player: id,
                            stack,
                            tick,
                        });
                        self.inventory_changed(id, false, tick);
                    }),
            }
        };
        if result.is_ok() {
            self.drops.remove(&target);
            self.drop_positions.remove(target);
        }
        self.finish_approach(id, tick, result);
    }
}

fn cancel(
    player: &mut crate::player::Player,
    tick: Tick,
    pickup: Result<(), PickupDenial>,
    events: &mut Vec<DomainEvent>,
) -> bool {
    let target = player.pickup_target();
    let active = player.cancel_approach();
    if active {
        let id = player.id();
        events.push(DomainEvent::ApproachChanged {
            player: id,
            active: false,
            tick,
        });
        if let Some(drop) = target {
            events.push(DomainEvent::PickupFinished {
                player: id,
                drop,
                result: pickup,
                tick,
            });
        }
    }
    active
}
