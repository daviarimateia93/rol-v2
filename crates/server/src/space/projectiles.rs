//! Authoritative flight deadlines and terrain checks for ranged basic attacks.

use glam::Vec3;
use rol_sim::{TICKS_PER_SECOND, Tick};
use rol_world::Ground;

use super::fight::HitKind;
use super::{DomainEvent, Space, horizontal};
use crate::combat::{MeleeOutcome, MeleeStats, Strike};
use crate::id::{MonsterId, PlayerId, ProjectileId};
use crate::monster::Monster;

const AIM_HEIGHT: Vec3 = Vec3::Y;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProjectileLaunch {
    pub id: ProjectileId,
    pub attacker: PlayerId,
    pub defender: MonsterId,
    pub origin: Vec3,
    pub aim: Vec3,
    pub release: Tick,
    pub due: Tick,
    pub visual: u16,
    pub interval_ticks: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectileResult {
    Attack(MeleeOutcome),
    Blocked,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProjectileEnd {
    pub id: ProjectileId,
    pub attacker: PlayerId,
    pub defender: MonsterId,
    pub position: Vec3,
    pub tick: Tick,
    pub result: ProjectileResult,
}

impl ProjectileLaunch {
    pub(super) fn end(self, position: Vec3, tick: Tick, result: ProjectileResult) -> DomainEvent {
        DomainEvent::ProjectileEnded(ProjectileEnd {
            id: self.id,
            attacker: self.attacker,
            defender: self.defender,
            tick,
            position,
            result,
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Projectile {
    pub launch: ProjectileLaunch,
    attack: MeleeStats,
}

fn obstruction(ground: &impl Ground, origin: Vec3, aim: Vec3) -> Option<Vec3> {
    let direction = aim - origin;
    let distance = direction.length();
    if distance == 0.0 {
        return None;
    }
    ground
        .raycast(origin, direction, 0.0, distance)
        .map(|hit| hit.position)
}

impl<G: Ground> Space<G> {
    pub(super) fn release_projectile(
        &mut self,
        attacker: PlayerId,
        defender: MonsterId,
        tick: Tick,
        speed: f32,
    ) {
        let player = &self.players[&attacker];
        let target = &self.monsters[&defender];
        let radius = target.radius();
        let distance_squared =
            horizontal(player.position()).distance_squared(horizontal(target.position()));
        if !player.can_release(tick, distance_squared, radius) {
            return;
        }
        let origin = player.position() + AIM_HEIGHT;
        let aim = target.position() + AIM_HEIGHT;
        if obstruction(&self.ground, origin, aim).is_some() {
            self.end_approach(attacker, tick);
            self.events.push(DomainEvent::RangedAttackBlocked {
                attacker,
                defender,
                tick,
            });
            return;
        }
        let presentation = player.melee_presentation();
        let Some(visual) = presentation.visual else {
            return;
        };
        let travel =
            ((distance_squared.sqrt() / speed * TICKS_PER_SECOND as f32).ceil() as u64).max(1);
        let (Some(due), Some(next)) = (
            tick.number().checked_add(travel),
            self.next_projectile.checked_add(1),
        ) else {
            return;
        };
        let player = self
            .players
            .get_mut(&attacker)
            .expect("the attacker exists through release");
        let (attack, category) = match player.release(tick, distance_squared, radius) {
            Ok(Some(release)) => release,
            Ok(None) => return,
            Err(_) => {
                self.end_approach(attacker, tick);
                self.events
                    .push(DomainEvent::RangedAttackEmpty { attacker, tick });
                return;
            }
        };
        let worn = self.apply_weapon_wear(attacker, tick, true);
        if !worn.is_some_and(crate::item::ItemInstance::broken) {
            let (revision, quantity, attack) = self.players[&attacker].ammunition_status(category);
            self.events.push(DomainEvent::AmmunitionSpent {
                player: attacker,
                revision,
                category,
                quantity,
                attack,
                wear: worn.map(|item| (item.condition(), item.repair_quote())),
            });
        }
        let launch = ProjectileLaunch {
            id: ProjectileId(self.next_projectile),
            attacker,
            defender,
            origin,
            aim,
            release: tick,
            due: Tick::new(due),
            visual,
            interval_ticks: presentation.interval_ticks,
        };
        self.next_projectile = next;
        self.projectiles
            .insert((launch.due, launch.id), Projectile { launch, attack });
        self.events.push(DomainEvent::ProjectileLaunched(launch));
    }

    pub(super) fn resolve_projectiles(&mut self, tick: Tick) {
        while let Some(entry) = self.projectiles.first_entry() {
            if entry.key().0 > tick {
                break;
            }
            let Projectile { launch, attack } = entry.remove();
            let Some(target) = self
                .monsters
                .get(&launch.defender)
                .filter(|target| target.is_vulnerable())
            else {
                self.events
                    .push(launch.end(launch.aim, tick, ProjectileResult::Cancelled));
                continue;
            };
            let aim = target.position() + AIM_HEIGHT;
            if let Some(blocked) = obstruction(&self.ground, launch.origin, aim) {
                self.events
                    .push(launch.end(blocked, tick, ProjectileResult::Blocked));
                continue;
            }
            match attack.resolve_seeded(
                target.melee_defence(),
                self.seed ^ launch.id.number(),
                launch.attacker.number(),
                launch.defender.number(),
                launch.release,
            ) {
                Strike::Miss => self.events.push(launch.end(
                    aim,
                    tick,
                    ProjectileResult::Attack(MeleeOutcome::Miss),
                )),
                Strike::Landed { damage, critical } => self.hit_monster(
                    launch.attacker,
                    launch.defender,
                    damage,
                    HitKind::Projectile { launch, critical },
                    tick,
                ),
            }
        }
    }

    pub(super) fn cancel_projectiles_from(&mut self, attacker: PlayerId, tick: Tick) {
        self.projectiles.retain(|_, shot| {
            if shot.launch.attacker != attacker {
                return true;
            }
            self.events.push(shot.launch.end(
                shot.launch.origin,
                tick,
                ProjectileResult::Cancelled,
            ));
            false
        });
    }

    pub(super) fn cancel_projectiles_to(
        &mut self,
        defender: MonsterId,
        position: Vec3,
        tick: Tick,
    ) {
        cancel_to(
            &mut self.projectiles,
            &mut self.events,
            defender,
            position,
            tick,
        );
    }
}

pub(super) fn cancel_to(
    projectiles: &mut std::collections::BTreeMap<(Tick, ProjectileId), Projectile>,
    events: &mut Vec<DomainEvent>,
    defender: MonsterId,
    position: Vec3,
    tick: Tick,
) {
    projectiles.retain(|_, shot| {
        if shot.launch.defender != defender {
            return true;
        }
        events.push(
            shot.launch
                .end(position + AIM_HEIGHT, tick, ProjectileResult::Cancelled),
        );
        false
    });
}

pub(super) fn impact_position(defender: &Monster) -> Vec3 {
    defender.position() + AIM_HEIGHT
}
