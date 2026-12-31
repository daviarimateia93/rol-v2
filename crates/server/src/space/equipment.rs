//! Equipment operations coordinate inventory ownership and the space's audit events.

use rol_sim::Tick;
use rol_world::Ground;

use super::{DomainEvent, Space};
use crate::id::{ItemInstanceId, PlayerId};
use crate::item::{EquipmentDenial, InventoryState, ItemLocation};

impl<G: Ground> Space<G> {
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
