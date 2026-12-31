//! Coordinates experience, promotions, and the updates seen by owners and observers.

use rol_sim::Tick;
use rol_world::Ground;

use super::{DomainEvent, Space};
use crate::id::PlayerId;
use crate::player::Player;
use crate::progression::{Attribute, ProgressionChange, ProgressionDenial, ProgressionRules};

impl<G: Ground> Space<G> {
    pub fn with_progression(mut self, rules: ProgressionRules) -> Self {
        self.factory = self.factory.with_starting_class(rules.starting_class());
        self.progression = Some(rules);
        self
    }

    pub fn progression_view(&self, player: PlayerId) -> Option<crate::ProgressionView> {
        Some(
            self.players
                .get(&player)?
                .progression_view(self.progression.as_ref()?),
        )
    }

    pub fn allocate(
        &mut self,
        player: PlayerId,
        attribute: Attribute,
    ) -> Result<(), ProgressionDenial> {
        self.advance_player(player, |actor, rules| actor.allocate(rules, attribute))
    }

    pub fn promote(&mut self, player: PlayerId, class: u16) -> Result<(), ProgressionDenial> {
        self.advance_player(player, |actor, rules| actor.promote(rules, class))
    }

    pub fn learn_passive(
        &mut self,
        player: PlayerId,
        skill: u16,
        rank: u8,
    ) -> Result<(), ProgressionDenial> {
        self.advance_player(player, |actor, rules| {
            actor.learn_passive(rules, skill, rank)
        })
    }

    fn advance_player(
        &mut self,
        player: PlayerId,
        advance: impl FnOnce(
            &mut Player,
            &ProgressionRules,
        ) -> Result<ProgressionChange, ProgressionDenial>,
    ) -> Result<(), ProgressionDenial> {
        let rules = self
            .progression
            .as_ref()
            .ok_or(ProgressionDenial::InvalidCombatProfile)?;
        let actor = self
            .players
            .get_mut(&player)
            .ok_or(ProgressionDenial::UnknownPlayer)?;
        let tick = self.tick.next();
        let before = actor.progression_view(rules);
        let change = advance(actor, rules)?;
        let state = actor.progression_view(rules);
        if before.speed != state.speed {
            self.walked.insert(player);
        }
        self.progression_changed(player, before.maximum_health, state, change, tick);
        Ok(())
    }

    pub(super) fn award_experience(&mut self, player: PlayerId, amount: u32, tick: Tick) {
        let Some(rules) = self.progression.as_ref() else {
            return;
        };
        let actor = self
            .players
            .get_mut(&player)
            .expect("eligible contributor is present");
        let before = actor.progression_view(rules);
        if let Some(change) = actor.gain_experience(rules, amount) {
            let state = actor.progression_view(rules);
            if before.speed != state.speed {
                self.walked.insert(player);
            }
            self.progression_changed(player, before.maximum_health, state, change, tick);
        }
    }

    fn progression_changed(
        &mut self,
        player: PlayerId,
        previous_maximum: u32,
        state: crate::ProgressionView,
        change: ProgressionChange,
        tick: Tick,
    ) {
        self.inventory_changed(player, false, tick);
        self.events.push(DomainEvent::ProgressionChanged {
            player,
            state,
            change,
            tick,
        });
        if previous_maximum != state.maximum_health {
            self.events.push(DomainEvent::VitalityChanged {
                player,
                health: state.health,
                maximum_health: state.maximum_health,
                tick,
            });
        }
    }
}

/// Input is the monster's ordered ledger filtered to present, living players.
pub(super) fn experience_shares(
    reward: u32,
    eligible: impl Iterator<Item = (PlayerId, u32)> + Clone,
) -> Vec<(PlayerId, u32)> {
    let total = eligible
        .clone()
        .map(|(_, applied)| u64::from(applied))
        .sum::<u64>();
    if total == 0 || reward == 0 {
        return Vec::new();
    }
    eligible
        .filter_map(|(player, applied)| {
            let amount = (u64::from(reward) * u64::from(applied) / total) as u32;
            (amount > 0).then_some((player, amount))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn experience_is_proportional_and_leaves_rounding_remainders_unspent() {
        let a = PlayerId::new(3);
        let b = PlayerId::new(8);
        assert_eq!(
            experience_shares(30, [(a, 40), (b, 20)].into_iter()),
            [(a, 20), (b, 10)]
        );
        assert_eq!(
            experience_shares(15, [(a, 30), (b, 30)].into_iter()),
            [(a, 7), (b, 7)]
        );
        assert!(experience_shares(15, [(a, 0)].into_iter()).is_empty());
    }
}
