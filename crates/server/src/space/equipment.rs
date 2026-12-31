//! Equipment operations coordinate inventory ownership and the space's audit events.

use rol_sim::Tick;
use rol_world::Ground;

use super::{DomainEvent, Space, effect_change};
use crate::id::{ActorId, ItemInstanceId, PlayerId};
use crate::item::{
    AmmoCategory, BagEntry, BagEntryIdentity, EquipmentAction, EquipmentDenial, EquipmentOutcome,
    InventoryDenial, InventoryState, ItemInstance, ItemLocation,
};

const REFINEMENT_ROLL: u64 = 0x4445_4704;

impl<G: Ground> Space<G> {
    pub fn modify_equipment(
        &mut self,
        player: PlayerId,
        id: ItemInstanceId,
        action: EquipmentAction,
    ) -> Result<EquipmentOutcome, EquipmentDenial> {
        let tick = self.tick.next();
        let actor = self
            .players
            .get_mut(&player)
            .ok_or(EquipmentDenial::UnknownPlayer)?;
        let item = actor
            .owned_equipment(id)
            .ok_or(EquipmentDenial::StaleEquipment)?;
        let steps = self
            .refinement
            .get(&item.equipment.degree.schedule)
            .map_or(&[][..], Vec::as_slice);
        let speed = actor.speed();
        let change =
            actor.modify_equipment(item, action, steps, self.progression.as_ref(), || {
                crate::random::inclusive(
                    self.seed,
                    id.number(),
                    tick.number(),
                    REFINEMENT_ROLL ^ self.next_refinement,
                    0,
                    9_999,
                ) as u16
            })?;
        if matches!(action, EquipmentAction::Refine { .. }) {
            self.next_refinement += 1;
        }
        if actor.speed() != speed {
            self.walked.insert(player);
        }
        let money = actor.money();
        let outcome = change.outcome;
        self.inventory_changed_with_wallet(player, false, tick, Some(money));
        self.events.push(DomainEvent::EquipmentModified {
            player,
            change: Box::new(change),
            money,
            tick,
        });
        Ok(outcome)
    }

    pub(super) fn apply_weapon_wear(
        &mut self,
        player: PlayerId,
        tick: Tick,
        spent_round: bool,
    ) -> Option<ItemInstance> {
        let actor = self.players.get_mut(&player).expect("attacker exists");
        let item = actor.wear_main_hand(self.seed, tick, self.progression.as_ref(), spent_round)?;
        if item.broken() {
            self.end_approach(player, tick);
            self.inventory_changed(player, false, tick);
        } else if !spent_round {
            self.events.push(DomainEvent::EquipmentWorn {
                player,
                revision: actor.inventory().revision,
                condition: item.condition(),
                repair_quote: item.repair_quote(),
            });
        }
        Some(item)
    }

    pub fn load_ammunition(
        &mut self,
        player: PlayerId,
        slot: usize,
        definition: u16,
    ) -> Result<(), InventoryDenial> {
        self.players
            .get_mut(&player)
            .ok_or(InventoryDenial::UnknownPlayer)?
            .load_ammunition(slot, definition)?;
        self.inventory_changed(player, false, self.tick.next());
        Ok(())
    }

    pub fn unload_ammunition(
        &mut self,
        player: PlayerId,
        category: AmmoCategory,
        definition: u16,
    ) -> Result<(), InventoryDenial> {
        self.players
            .get_mut(&player)
            .ok_or(InventoryDenial::UnknownPlayer)?
            .unload_ammunition(category, definition)?;
        self.inventory_changed(player, false, self.tick.next());
        Ok(())
    }

    pub fn discard_bag_entry(
        &mut self,
        player: PlayerId,
        slot: usize,
        expected: BagEntryIdentity,
    ) -> Result<(), InventoryDenial> {
        let entry = self
            .players
            .get_mut(&player)
            .ok_or(InventoryDenial::UnknownPlayer)?
            .discard_entry(slot, expected)?;
        let tick = self.tick.next();
        self.events.push(match entry {
            BagEntry::Equipment(item) => DomainEvent::ItemMoved {
                item,
                from: ItemLocation::Bag(player),
                to: ItemLocation::Discarded,
                tick,
            },
            BagEntry::Stack(stack) => DomainEvent::StackDiscarded {
                player,
                stack,
                tick,
            },
        });
        self.inventory_changed(player, false, tick);
        Ok(())
    }

    pub fn use_consumable(
        &mut self,
        player: PlayerId,
        slot: usize,
        definition: u16,
    ) -> Result<(), InventoryDenial> {
        self.prepare_tick();
        let tick = self.tick.next();
        let actor = self
            .players
            .get_mut(&player)
            .ok_or(InventoryDenial::UnknownPlayer)?;
        let (health, mana, speed) = (actor.health(), actor.mana(), actor.speed());
        if let Some(effect) = actor.consume(slot, definition, tick)? {
            self.events
                .push(effect_change(player.number(), effect, true, tick));
        }
        if actor.speed() != speed {
            self.walked.insert(player);
        }
        if actor.health() != health {
            self.events.push(DomainEvent::HealthRestored {
                actor: ActorId::new(player.number()),
                health: actor.health(),
                tick,
            });
        }
        if actor.mana() != mana {
            self.events.push(DomainEvent::SkillStateChanged { player });
        }
        self.inventory_changed(player, false, tick);
        Ok(())
    }

    pub fn equip(&mut self, player: PlayerId, id: ItemInstanceId) -> Result<(), EquipmentDenial> {
        let actor = self
            .players
            .get_mut(&player)
            .ok_or(EquipmentDenial::UnknownPlayer)?;
        let speed = actor.speed();
        let (item, previous) = actor.equip(id, self.progression.as_ref())?;
        if speed != actor.speed() {
            self.walked.insert(player);
        }
        let tick = self.tick.next();
        let hand = ItemLocation::MainHand(player);
        let bag = ItemLocation::Bag(player);
        if let Some(old) = previous {
            self.events.push(DomainEvent::ItemMoved {
                item: old,
                from: hand,
                to: bag,
                tick,
            });
        }
        self.events.push(DomainEvent::ItemMoved {
            item,
            from: bag,
            to: hand,
            tick,
        });
        let appearance_changed =
            previous.is_none_or(|old| old.equipment.visual != item.equipment.visual);
        self.inventory_changed(player, appearance_changed, tick);
        Ok(())
    }

    pub fn unequip(&mut self, player: PlayerId, id: ItemInstanceId) -> Result<(), EquipmentDenial> {
        let actor = self
            .players
            .get_mut(&player)
            .ok_or(EquipmentDenial::UnknownPlayer)?;
        let speed = actor.speed();
        let item = actor.unequip(id, self.progression.as_ref())?;
        if speed != actor.speed() {
            self.walked.insert(player);
        }
        let tick = self.tick.next();
        self.events.push(DomainEvent::ItemMoved {
            item,
            from: ItemLocation::MainHand(player),
            to: ItemLocation::Bag(player),
            tick,
        });
        self.inventory_changed(player, true, tick);
        Ok(())
    }

    pub(super) fn inventory_changed(
        &mut self,
        player: PlayerId,
        appearance_changed: bool,
        tick: Tick,
    ) {
        self.inventory_changed_with_wallet(player, appearance_changed, tick, None);
    }

    fn inventory_changed_with_wallet(
        &mut self,
        player: PlayerId,
        appearance_changed: bool,
        tick: Tick,
        wallet: Option<u64>,
    ) {
        let actor = &self.players[&player];
        self.events.push(DomainEvent::InventoryChanged {
            player,
            inventory: Box::new(actor.inventory()),
            hand: actor.hand_stats(),
            progression: self
                .progression
                .as_ref()
                .map(|rules| actor.progression_view(rules)),
            appearance_changed,
            wallet,
            tick,
        });
    }

    pub(super) fn discard_inventory(
        &mut self,
        player: PlayerId,
        inventory: InventoryState,
        tick: Tick,
    ) {
        for (item, from) in inventory
            .bag
            .into_iter()
            .flatten()
            .filter_map(BagEntry::equipment)
            .map(|item| (item, ItemLocation::Bag(player)))
            .chain(
                inventory
                    .main_hand
                    .map(|item| (item, ItemLocation::MainHand(player))),
            )
        {
            self.events.push(DomainEvent::ItemMoved {
                item,
                from,
                to: ItemLocation::Departed,
                tick,
            });
        }
    }
}
