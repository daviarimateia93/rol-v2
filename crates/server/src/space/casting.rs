//! Casting travels through the same authoritative combat and lifecycle paths as melee.

use glam::{Vec2, Vec3};
use rol_sim::Tick;
use rol_world::Ground;

use super::fight::HitKind;
use super::{DomainEvent, Space, horizontal};
use crate::id::{CastId, PlayerId};
use crate::skill::{Cast, CastDenial, CastPhase};

impl<G: Ground> Space<G> {
    pub fn cast_at(
        &mut self,
        caster: PlayerId,
        skill: u16,
        at: Vec2,
    ) -> Result<CastId, CastDenial> {
        let skill = *self.skills.get(&skill).ok_or(CastDenial::UnknownSkill)?;
        let epicenter = self.cast_ground(caster, at, skill.reach)?;
        let tick = self.tick.next();
        let cast = Cast {
            execution: CastId(self.next_id),
            skill,
            epicenter,
            start: tick,
            due: Tick::new(tick.number().saturating_add(skill.cast_ticks)),
        };
        self.players
            .get_mut(&caster)
            .expect("the ground check found the caster")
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
            let at = horizontal(cast.epicenter);
            if self.cast_ground(caster, at, cast.skill.reach).is_err() {
                let _ = self.interrupt_cast(caster, tick);
                continue;
            }
            let Some(cast) = self
                .players
                .get_mut(&caster)
                .and_then(|player| player.complete_cast(tick))
            else {
                continue;
            };
            self.events.push(DomainEvent::CastChanged {
                caster,
                cast,
                phase: CastPhase::Completed,
                tick,
            });
            let mut targets = self.monster_positions.within(at, cast.skill.radius);
            targets.retain(|(id, _)| {
                self.monsters
                    .get(id)
                    .is_some_and(crate::monster::Monster::is_vulnerable)
            });
            targets.sort_by(|(left, left_gap), (right, right_gap)| {
                left_gap.total_cmp(right_gap).then(left.cmp(right))
            });
            for (defender, _) in targets.into_iter().take(usize::from(cast.skill.target_cap)) {
                self.hit_monster(
                    caster,
                    defender,
                    cast.skill.damage.into(),
                    HitKind::Skill(cast.execution),
                    tick,
                );
            }
        }
    }

    fn cast_ground(&self, caster: PlayerId, at: Vec2, reach: f32) -> Result<Vec3, CastDenial> {
        let player = self.players.get(&caster).ok_or(CastDenial::UnknownPlayer)?;
        if player.health() == 0 {
            return Err(CastDenial::Dead);
        }
        if !self.region.contains(at) {
            return Err(CastDenial::InvalidGround);
        }
        let height = self
            .ground
            .height(at.x, at.y)
            .ok_or(CastDenial::InvalidGround)?;
        if horizontal(player.position()).distance_squared(at) > reach * reach {
            return Err(CastDenial::OutOfReach);
        }
        Ok(Vec3::new(at.x, height, at.y))
    }
}
