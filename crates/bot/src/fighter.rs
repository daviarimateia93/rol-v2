//! A bot's opt-in combat loop. The bot discovers targets and drops from its connection's view.

use std::collections::BTreeSet;

use glam::Vec2;
use rol_protocol::{ClientMessage, CommandOutcome, CommandRefusal};

use crate::Observed;

#[derive(Clone, Copy)]
enum Action {
    Attack { monster: u64, tagged: u64 },
    PickUp { drop: u64, tagged: u64, at: Vec2 },
}

#[derive(Default)]
pub(super) struct Fighter {
    action: Option<Action>,
    /// Refused or abandoned targets stay out of consideration while they remain in view.
    skipped: BTreeSet<u64>,
    refused_drops: BTreeSet<u64>,
}

impl Fighter {
    pub fn command(
        &mut self,
        tick: u64,
        here: Vec2,
        following: bool,
        seen: &Observed,
    ) -> Option<ClientMessage> {
        if seen.health.get(&seen.player) == Some(&0) {
            self.action = None;
            return None;
        }
        let answer = |tagged| {
            seen.actions
                .iter()
                .rev()
                .find(|&&(tag, _)| tag == tagged)
                .map(|&(_, result)| result)
        };
        match self.action {
            Some(Action::Attack { monster, tagged }) => {
                if let Some(&(_, death)) = seen.deaths.iter().rev().find(|&&(id, _)| id == monster)
                {
                    // A death supplies the final walk position. The matching drop shares it.
                    if let Some(at) = seen.horizontal_at(monster, death)
                        && let Some(pickup) = self.pick_up_at(tick, at, seen)
                    {
                        return Some(pickup);
                    }
                    if seen.monsters.contains_key(&monster) && seen.last_tick <= death + 4 {
                        return None;
                    }
                } else if seen.monsters.contains_key(&monster)
                    && (answer(tagged).is_none() || following)
                {
                    return None;
                }
                self.skipped.insert(monster);
            }
            Some(Action::PickUp { drop, tagged, at }) => {
                let result = answer(tagged);
                if result == Some(CommandOutcome::Refused(CommandRefusal::NotDropOwner)) {
                    self.refused_drops.insert(drop);
                    if let Some(pickup) = self.pick_up_at(tick, at, seen) {
                        return Some(pickup);
                    }
                } else if seen.drops.contains_key(&drop) && (result.is_none() || following) {
                    return None;
                }
            }
            None => {}
        }
        self.action = None;
        self.skipped.retain(|id| seen.monsters.contains_key(id));
        let monster = seen
            .monsters
            .keys()
            .copied()
            .filter(|id| {
                !self.skipped.contains(id) && seen.health.get(id).is_some_and(|hp| *hp > 0)
            })
            .filter_map(|id| {
                Some((
                    id,
                    seen.horizontal_at(id, seen.last_tick)?
                        .distance_squared(here),
                ))
            })
            .min_by(|(a, distance), (b, other)| distance.total_cmp(other).then(a.cmp(b)))?
            .0;
        self.action = Some(Action::Attack {
            monster,
            tagged: tick,
        });
        Some(ClientMessage::Action {
            tick,
            request: tick,
            action: rol_protocol::Action::Attack { target: monster },
        })
    }
    fn pick_up_at(&mut self, tick: u64, at: Vec2, seen: &Observed) -> Option<ClientMessage> {
        self.refused_drops.retain(|id| seen.drops.contains_key(id));
        let (&drop, _) = seen.drops.iter().find(|&(id, pos)| {
            !self.refused_drops.contains(id)
                && !seen.equipment_drops.contains_key(id)
                && Vec2::new(pos.x, pos.z) == at
        })?;
        self.action = Some(Action::PickUp {
            drop,
            tagged: tick,
            at,
        });
        Some(ClientMessage::Action {
            tick,
            request: tick,
            action: rol_protocol::Action::PickUp { drop },
        })
    }
}

#[test]
fn a_refused_drop_does_not_hide_another_drop_at_the_same_point() {
    let at = Vec2::new(12.0, 14.0);
    let position = rol_protocol::Position {
        x: at.x,
        y: 0.0,
        z: at.y,
    };
    let mut seen = Observed::default();
    seen.drops.extend([(4, position), (5, position)]);
    let mut fighter = Fighter::default();
    assert_eq!(
        fighter.pick_up_at(1, at, &seen),
        Some(ClientMessage::Action {
            tick: 1,
            request: 1,
            action: rol_protocol::Action::PickUp { drop: 4 }
        })
    );
    seen.actions
        .push((1, CommandOutcome::Refused(CommandRefusal::NotDropOwner)));
    assert_eq!(
        fighter.command(2, at, false, &seen),
        Some(ClientMessage::Action {
            tick: 2,
            request: 2,
            action: rol_protocol::Action::PickUp { drop: 5 }
        })
    );
}
