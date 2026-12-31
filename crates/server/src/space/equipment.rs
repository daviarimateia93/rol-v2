//! Equipment operations coordinate inventory ownership and the space's audit events.

use rol_sim::Tick;
use rol_world::Ground;

use super::{DomainEvent, Space, effect_change};
use crate::id::{ActorId, ItemInstanceId, PlayerId};
use crate::item::{
    AmmoCategory, BagEntry, BagEntryIdentity, EquipmentDenial, InventoryDenial, InventoryState,
    ItemLocation,
};

impl<G: Ground> Space<G> {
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
