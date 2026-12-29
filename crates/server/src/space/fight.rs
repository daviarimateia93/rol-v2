//! Interactions between players and monsters during a fight.

use super::{AttackDenial, DomainEvent, Space, horizontal};
use crate::id::{ActorId, MonsterId, PlayerId};
use rol_sim::Tick;
use rol_world::Ground;

const ATTACK_LIMIT: f32 = 170.0;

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

    pub fn cancel_approach(&mut self, player: PlayerId) -> Result<(), AttackDenial> {
        let actor = self
            .players
            .get_mut(&player)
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
        if player.cancel_attack() {
            self.walked.insert(id);
            self.events.push(DomainEvent::ApproachChanged {
                player: id,
                active: false,
                tick,
            });
        }
    }

    pub(super) fn prepare_player_approaches(&mut self, tick: Tick) {
        for (id, player) in &mut self.players {
            let Some(target) = player.melee_target() else {
                continue;
            };
            if let Some(defender) = self
                .monsters
                .get(&target)
                .filter(|monster| monster.health() > 0)
            {
                if player.approach(tick, horizontal(defender.position()), defender.radius()) {
                    self.walked.insert(*id);
                }
            } else if player.cancel_attack() {
                self.walked.insert(*id);
                self.events.push(DomainEvent::ApproachChanged {
                    player: *id,
                    active: false,
                    tick,
                });
            }
        }
    }

    pub(super) fn resolve_player_strikes(&mut self, tick: Tick) {
        for (id, player) in &mut self.players {
            let Some(target) = player.melee_target() else {
                continue;
            };
            let Some(defender) = self
                .monsters
                .get_mut(&target)
                .filter(|monster| monster.health() > 0)
            else {
                continue;
            };
            let distance =
                horizontal(player.position()).distance_squared(horizontal(defender.position()));
            let Some(damage) = player.strike(self.seed, tick, target, distance, defender.radius())
            else {
                continue;
            };
            let applied = defender.take_damage(*id, damage, tick);
            self.events.push(DomainEvent::Strike {
                attacker: ActorId::new(id.number()),
                defender: ActorId::new(target.number()),
                damage: applied,
                health: defender.health(),
                tick,
            });
            if defender.health() == 0 {
                self.events.push(DomainEvent::Death {
                    actor: ActorId::new(target.number()),
                    position: defender.position(),
                    tick,
                });
            }
        }
    }
}
