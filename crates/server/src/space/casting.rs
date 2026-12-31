//! Cast authorization, effect lifetimes and resolution at the authoritative tick.

use glam::{Vec2, Vec3};
use rol_sim::Tick;
use rol_world::Ground;

use super::fight::HitKind;
use super::{DomainEvent, Space, horizontal};
use crate::id::{ActorId, CastId, MonsterId, PlayerId};
use crate::skill::{
    Cast, CastDenial, CastPhase, CastTarget, EffectKind, Skill, SkillEffect, TimedEffect, after,
};

impl<G: Ground> Space<G> {
    pub fn cast_at(
        &mut self,
        caster: PlayerId,
        skill: u16,
        at: Vec2,
    ) -> Result<CastId, CastDenial> {
        self.cast_skill(caster, skill, CastTarget::Ground(at))
    }

    pub fn cast_skill(
        &mut self,
        caster: PlayerId,
        skill: u16,
        target: CastTarget,
    ) -> Result<CastId, CastDenial> {
        let skill = *self.skills.get(&skill).ok_or(CastDenial::UnknownSkill)?;
        let tick = self.tick.next();
        self.players
            .get(&caster)
            .ok_or(CastDenial::UnknownPlayer)?
            .can_start_cast(skill, tick)?;
        let epicenter = self.cast_position(caster, skill, target)?;
        let cast = Cast {
            execution: CastId(self.next_id),
            skill,
            target,
            epicenter,
            start: tick,
            due: after(tick, skill.cast_ticks),
        };
        self.players
            .get_mut(&caster)
            .expect("target validation found the caster")
            .start_cast(cast)?;
        self.next_id += 1;
        self.end_approach(caster, tick);
        self.walked.insert(caster);
        self.events.push(DomainEvent::CastChanged {
            caster,
            cast,
            phase: CastPhase::Started,
            tick,
        });
        Ok(cast.execution)
    }

    pub fn cancel_cast(&mut self, caster: PlayerId) -> Result<(), CastDenial> {
        let player = self.players.get(&caster).ok_or(CastDenial::UnknownPlayer)?;
        if player.health() == 0 {
            return Err(CastDenial::Dead);
        }
        self.interrupt_cast(caster, self.tick.next())
    }

    pub(super) fn interrupt_cast(
        &mut self,
        caster: PlayerId,
        tick: Tick,
    ) -> Result<(), CastDenial> {
        let cast = self
            .players
            .get_mut(&caster)
            .ok_or(CastDenial::UnknownPlayer)?
            .interrupt_cast()
            .ok_or(CastDenial::NoCast)?;
        self.events.push(DomainEvent::CastChanged {
            caster,
            cast,
            phase: CastPhase::Cancelled,
            tick,
        });
        Ok(())
    }

    /// Effects with a deadline at the next tick are inactive from its command phase.
    pub fn prepare_tick(&mut self) {
        if self.effects_prepared {
            return;
        }
        self.effects_prepared = true;
        let tick = self.tick.next();
        for player in self.players.values_mut() {
            let removed = player.retain_effects(|effect| effect.expiry > tick);
            if removed.iter().any(Option::is_some) {
                self.walked.insert(player.id());
                self.events.extend(
                    removed
                        .into_iter()
                        .flatten()
                        .map(|effect| effect_change(player.id().number(), effect, false, tick)),
                );
            }
        }
        for monster in self.monsters.values_mut() {
            self.events.extend(
                monster
                    .retain_effects(|effect| effect.expiry > tick)
                    .into_iter()
                    .flatten()
                    .map(|effect| effect_change(monster.id().number(), effect, false, tick)),
            );
        }
    }

    pub(super) fn resolve_pulses(&mut self, tick: Tick) {
        let due: Vec<_> = self
            .monsters
            .values_mut()
            .filter_map(|monster| {
                monster
                    .poison_due(tick)
                    .map(|(source, damage)| (monster.id(), source, damage))
            })
            .collect();
        for (target, source, damage) in due {
            self.hit_monster(source, target, u64::from(damage), HitKind::Poison, tick);
        }
    }

    pub(super) fn resolve_casts(&mut self, tick: Tick) {
        let due: Vec<_> = self
            .players
            .values()
            .filter_map(|player| {
                player
                    .cast()
                    .filter(|cast| cast.due <= tick)
                    .map(|cast| (player.id(), cast))
            })
            .collect();
        for (caster, cast) in due {
            let resolved = self
                .cast_position(caster, cast.skill, cast.target)
                .and_then(|at| {
                    self.players
                        .get_mut(&caster)
                        .ok_or(CastDenial::UnknownPlayer)?
                        .complete_cast(at, tick)
                });
            match resolved {
                Ok(cast) => {
                    self.events.push(DomainEvent::CastChanged {
                        caster,
                        cast,
                        phase: CastPhase::Completed,
                        tick,
                    });
                    self.events
                        .push(DomainEvent::SkillStateChanged { player: caster });
                    self.apply_cast(caster, cast, tick);
                }
                Err(reason) => {
                    self.events.push(DomainEvent::CastRevalidationFailed {
                        caster,
                        execution: cast.execution,
                        reason,
                        tick,
                    });
                    let _ = self.interrupt_cast(caster, tick);
                }
            }
        }
    }

    fn apply_cast(&mut self, caster: PlayerId, cast: Cast, tick: Tick) {
        match cast.skill.effect {
            SkillEffect::GroundDamage {
                radius,
                damage,
                target_cap,
            } => {
                let mut targets = self
                    .monster_positions
                    .within(horizontal(cast.epicenter), radius);
                targets.retain(|(id, _)| {
                    self.monsters
                        .get(id)
                        .is_some_and(crate::monster::Monster::is_vulnerable)
                });
                targets.sort_by(|(left, left_gap), (right, right_gap)| {
                    left_gap.total_cmp(right_gap).then(left.cmp(right))
                });
                for (defender, _) in targets.into_iter().take(usize::from(target_cap)) {
                    self.hit_monster(
                        caster,
                        defender,
                        damage.into(),
                        HitKind::Skill(cast.execution),
                        tick,
                    );
                }
            }
            SkillEffect::Heal { health } => {
                let target = match cast.target {
                    CastTarget::Actor(id) => PlayerId::new(id.number()),
                    _ => caster,
                };
                let player = self
                    .players
                    .get_mut(&target)
                    .expect("resolved heal recipient");
                let applied = player
                    .receive_healing(health)
                    .expect("resolved heal recipient is alive");
                self.events.push(DomainEvent::SkillHeal {
                    execution: cast.execution,
                    caster,
                    target,
                    applied,
                    health: player.health(),
                    tick,
                });
            }
            SkillEffect::Haste { percent, duration } => {
                let player = self.players.get_mut(&caster).expect("resolved self cast");
                let effect = player.apply_effect(TimedEffect::speed(
                    EffectKind::Haste,
                    caster,
                    tick,
                    duration,
                    i16::from(percent),
                ));
                self.walked.insert(caster);
                self.events
                    .push(effect_change(caster.number(), effect, true, tick));
            }
            SkillEffect::Binding {
                damage,
                slow_percent,
                slow_duration,
                poison_damage,
                poison_duration,
                pulse_interval,
            } => {
                let CastTarget::Actor(id) = cast.target else {
                    unreachable!("resolved Binding Thorn has an actor target")
                };
                let target = MonsterId::new(id.number());
                let damage = self.monsters[&target].magical_damage(damage);
                self.hit_monster(
                    caster,
                    target,
                    damage.into(),
                    HitKind::Skill(cast.execution),
                    tick,
                );
                if let Some(monster) = self
                    .monsters
                    .get_mut(&target)
                    .filter(|monster| monster.is_vulnerable())
                {
                    let slow = monster.apply_effect(TimedEffect::speed(
                        EffectKind::Slow,
                        caster,
                        tick,
                        slow_duration,
                        -i16::from(slow_percent),
                    ));
                    let poison = monster.apply_effect(TimedEffect::poison(
                        caster,
                        tick,
                        poison_duration,
                        pulse_interval,
                        poison_damage,
                    ));
                    self.events
                        .push(effect_change(id.number(), slow, true, tick));
                    self.events
                        .push(effect_change(id.number(), poison, true, tick));
                }
            }
        }
    }

    fn cast_position(
        &self,
        caster: PlayerId,
        skill: Skill,
        target: CastTarget,
    ) -> Result<Vec3, CastDenial> {
        let player = self.players.get(&caster).ok_or(CastDenial::UnknownPlayer)?;
        if player.health() == 0 {
            return Err(CastDenial::Dead);
        }
        let position = match (skill.effect, target) {
            (SkillEffect::Heal { .. } | SkillEffect::Haste { .. }, CastTarget::SelfTarget) => {
                return Ok(player.position());
            }
            (SkillEffect::GroundDamage { .. }, CastTarget::Ground(at)) => {
                if !self.region.contains(at) {
                    return Err(CastDenial::InvalidGround);
                }
                let height = self
                    .ground
                    .height(at.x, at.y)
                    .ok_or(CastDenial::InvalidGround)?;
                Vec3::new(at.x, height, at.y)
            }
            (SkillEffect::Heal { .. }, CastTarget::Actor(id)) => {
                let target = self
                    .players
                    .get(&PlayerId::new(id.number()))
                    .ok_or_else(|| {
                        if self.monsters.contains_key(&MonsterId::new(id.number())) {
                            CastDenial::InvalidTarget
                        } else {
                            CastDenial::UnknownTarget
                        }
                    })?;
                if target.health() == 0 {
                    return Err(CastDenial::TargetDead);
                }
                target.position()
            }
            (SkillEffect::Binding { .. }, CastTarget::Actor(id)) => {
                let monster = self
                    .monsters
                    .get(&MonsterId::new(id.number()))
                    .ok_or_else(|| {
                        if self.players.contains_key(&PlayerId::new(id.number())) {
                            CastDenial::InvalidTarget
                        } else {
                            CastDenial::UnknownTarget
                        }
                    })?;
                if monster.health() == 0 {
                    return Err(CastDenial::TargetDead);
                }
                if !monster.is_vulnerable() {
                    return Err(CastDenial::TargetInvulnerable);
                }
                monster.position()
            }
            _ => return Err(CastDenial::InvalidTarget),
        };
        if horizontal(player.position()).distance_squared(horizontal(position))
            > skill.reach * skill.reach
        {
            return Err(CastDenial::OutOfReach);
        }
        Ok(position)
    }
}

pub(super) fn effect_change(
    actor: u64,
    effect: TimedEffect,
    active: bool,
    tick: Tick,
) -> DomainEvent {
    DomainEvent::EffectChanged {
        actor: ActorId::new(actor),
        effect,
        active,
        tick,
    }
}
