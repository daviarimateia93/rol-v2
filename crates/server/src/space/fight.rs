//! Combat and pickup interactions between the space's aggregates.

use std::collections::BTreeSet;

use rol_sim::{TICKS_PER_SECOND, Tick};
use rol_world::Ground;

use super::GroundDrop;
use super::{AttackDenial, DomainEvent, PickupDenial, Space, horizontal};
use crate::id::{ActorId, DropId, MonsterId, PlayerId};
use crate::random::inclusive;

const ATTACK_LIMIT: f32 = 170.0;
const PICKUP_RANGE: f32 = 2.0;
const DROP_TICKS: u64 = 60 * TICKS_PER_SECOND as u64;
const CORPSE_TICKS: u64 = 3 * TICKS_PER_SECOND as u64;
const DROP_ROLL: u64 = 0x4200_0000_0000_0000;

impl<G: Ground> Space<G> {
    /// Set the player's melee target. Strikes and movement run on the next tick.
    pub fn attack(&mut self, attacker: PlayerId, target: ActorId) -> Result<(), AttackDenial> {
        let player = self
            .players
            .get(&attacker)
            .ok_or(AttackDenial::UnknownAttacker)?;
        if player.health() == 0 {
            return Err(AttackDenial::Dead);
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

    /// Approach a coin drop reserved for this player, collecting it within 2 m.
    pub fn pick_up(&mut self, id: PlayerId, target: DropId) -> Result<(), PickupDenial> {
        let actor = self
            .players
            .get_mut(&id)
            .ok_or(PickupDenial::UnknownPlayer)?;
        if actor.health() == 0 {
            return Err(PickupDenial::Dead);
        }
        let loot = self.drops.get(&target).ok_or(PickupDenial::UnknownDrop)?;
        if loot.expires <= self.tick.next() {
            return Err(PickupDenial::UnknownDrop);
        }
        if loot.owner != id {
            return Err(PickupDenial::NotOwner);
        }
        if actor.money().checked_add(loot.coins).is_none() {
            return Err(PickupDenial::MoneyLimit);
        }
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
        let Some(player) = self.players.get_mut(&id) else {
            return;
        };
        if player.cancel_approach() {
            self.walked.insert(id);
            self.events.push(DomainEvent::ApproachChanged {
                player: id,
                active: false,
                tick,
            });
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
            let changed = if let Some(target) = player.melee_target() {
                if let Some(defender) = self
                    .monsters
                    .get(&target)
                    .filter(|monster| monster.health() > 0)
                {
                    player.approach(tick, horizontal(defender.position()), defender.radius())
                } else {
                    cancel(player, *id, tick, &mut self.events)
                }
            } else if let Some(target) = player.pickup_target() {
                if let Some(loot) = self.drops.get(&target) {
                    player.approach_drop(tick, horizontal(loot.position), PICKUP_RANGE)
                } else {
                    cancel(player, *id, tick, &mut self.events)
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
                if let Some(target) = actor.melee_target() {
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
        if let Some(facing) = player.face_melee_target(defender.position(), defender.radius()) {
            self.events.push(DomainEvent::ActorTurned {
                actor: ActorId::new(id.number()),
                facing,
                tick,
            });
        }
        let Some(damage) = player.strike(self.seed, tick, target, distance, defender.radius())
        else {
            return;
        };
        let applied = defender.take_damage(id, damage, tick);
        let health = defender.health();
        self.events.push(DomainEvent::Strike {
            attacker: ActorId::new(id.number()),
            defender: ActorId::new(target.number()),
            damage: applied,
            health,
            tick,
        });
        if health == 0 {
            let position = defender.position();
            let home = defender.home();
            let owner = defender.top_contributor();
            self.events.push(DomainEvent::Death {
                actor: ActorId::new(target.number()),
                position,
                tick,
            });
            for (player_id, player) in &mut self.players {
                if player.melee_target() == Some(target)
                    && cancel(player, *player_id, tick, &mut self.events)
                {
                    self.walked.insert(*player_id);
                }
            }
            if let Some(delay) = home.respawn_ticks {
                self.respawns
                    .insert((Tick::new(tick.number() + delay), target), home);
            }
            if let Some(owner) = owner {
                let [min, max] = home.coins;
                let coins = inclusive(
                    self.seed,
                    target.number(),
                    tick.number(),
                    DROP_ROLL,
                    min,
                    max,
                );
                let id = DropId::new(self.next_id);
                self.next_id += 1;
                self.drop_positions.place(id, horizontal(position));
                let drop = GroundDrop {
                    id,
                    owner,
                    source: target,
                    position,
                    coins,
                    born: tick,
                    expires: Tick::new(tick.number() + DROP_TICKS),
                };
                self.drops.insert(id, drop);
                self.events.push(DomainEvent::DropCreated { drop });
            }
        }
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
        let Some(damage) = monster.strike(target, tick, distance, player.radius()) else {
            return;
        };
        let applied = player.take_damage(damage, tick);
        let health = player.health();
        self.events.push(DomainEvent::Strike {
            attacker: ActorId::new(id.number()),
            defender: ActorId::new(target.number()),
            damage: applied,
            health,
            tick,
        });
        if health == 0 {
            self.events.push(DomainEvent::Death {
                actor: ActorId::new(target.number()),
                position: player.position(),
                tick,
            });
            self.end_approach(target, tick);
            for monster in self.monsters.values_mut() {
                monster.forget_attacker(target);
            }
        }
    }

    fn collect(&mut self, id: PlayerId, target: DropId, tick: Tick) {
        let Some(loot) = self.drops.get(&target).copied() else {
            return;
        };
        let player = self
            .players
            .get_mut(&id)
            .expect("the player is in the action order");
        if player.health() == 0
            || loot.owner != id
            || horizontal(player.position()).distance_squared(horizontal(loot.position))
                > PICKUP_RANGE * PICKUP_RANGE
        {
            return;
        }
        if let Some(money) = player.credit_drop(loot.coins) {
            self.drops.remove(&target);
            self.drop_positions.remove(target);
            self.events.push(DomainEvent::CoinsPickedUp {
                drop: target,
                player: id,
                source: loot.source,
                coins: loot.coins,
                money,
                tick,
            });
        }
        self.end_approach(id, tick);
    }
}

fn cancel(
    player: &mut crate::player::Player,
    id: PlayerId,
    tick: Tick,
    events: &mut Vec<DomainEvent>,
) -> bool {
    let active = player.cancel_approach();
    if active {
        events.push(DomainEvent::ApproachChanged {
            player: id,
            active: false,
            tick,
        });
    }
    active
}
