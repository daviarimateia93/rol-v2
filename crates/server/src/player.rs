//! The player aggregate: a player's character in a space (glossary). Its fields are private and
//! its operations mean something (docs/CONVENTIONS.md, sections 5.2 and 5.3); only the
//! [`Space`](crate::Space) calls them, so every change to a player goes through the space that
//! owns it.

use std::collections::BTreeMap;

use glam::{Vec2, Vec3};
use rol_sim::{Chase, ChaseWalk, Movement, TICKS_PER_SECOND, Tick, Walk, is_walkable};
use rol_world::Ground;

use crate::combat::{
    Combat, CombatProfile, HandStatError, HandStats, MeleeDefence, MeleePresentation, MeleeStats,
    PrimaryAttributes, Strike,
};
use crate::facing::Facing;
use crate::id::{DropId, ItemInstanceId, MonsterId, PlayerId, WeaponFamily};
use crate::item::{
    AmmoCategory, BagEntry, BagEntryIdentity, ConsumableEffect, CooldownKey, EquipmentAction,
    EquipmentChange, EquipmentDenial, GradeBonus, Inventory, InventoryDenial, InventoryState,
    ItemInstance, ItemStack, Recovery, RefinementStep, Resource, StackKind, Weapon,
};
use crate::name::PlayerName;
use crate::progression::{
    Attribute, PASSIVE_SLOTS, PassiveView, Progression, ProgressionChange, ProgressionDenial,
    ProgressionRules, ProgressionState,
};
use crate::skill::{Cast, CastDenial, CastingRules, TimedEffect, TimedEffects, after};

/// Where players enter the space (milestone 13, D8 (α)): every player at the same point, on the
/// flat area of the test region, until regions describe their spawn points (milestone 28).
pub const SPAWN_POINT: Vec2 = Vec2::new(9.0, 13.0);
const RESPAWN_TICKS: u64 = 5 * TICKS_PER_SECOND as u64;

/// A player's character: its id, its name and where it stands and walks.
#[derive(Debug, Clone, PartialEq)]
pub struct Player {
    id: PlayerId,
    name: PlayerName,
    movement: Movement,
    facing: Facing,
    combat: Combat,
    base: PlayerProfile,
    profile: PlayerProfile,
    progression: Progression,
    attack: Option<(MonsterId, Chase)>,
    pickup: Option<(DropId, Chase)>,
    respawn_at: Option<Tick>,
    money: u64,
    cast: Option<Cast>,
    cooldown_until: BTreeMap<u16, Tick>,
    global_cooldown: Tick,
    casting: CastingRules,
    mana: u16,
    recovery_at: Tick,
    effects: TimedEffects,
    item_cooldowns: BTreeMap<CooldownKey, Tick>,
    periodic_recovery: [Option<Recovery>; 2],
    permanent_speed: f32,
    inventory: Inventory,
}

/// Why a teleport was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TeleportDenial {
    /// No such player in the space.
    UnknownPlayer,
    /// The point is outside the region, or not a point.
    OutsideRegion,
    /// No ground there.
    NoGround,
    /// The ground there is steeper than the walking rule allows: a game master's tool puts
    /// nobody where they could not walk (D9; docs/DESIGN.md, section 3, allows standing there,
    /// so this is the tool's choice, not a rule of the design).
    NotWalkable,
    Dead,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealDenial {
    UnknownPlayer,
    Dead,
}

impl Player {
    pub fn id(&self) -> PlayerId {
        self.id
    }

    pub fn name(&self) -> &PlayerName {
        &self.name
    }

    pub fn health(&self) -> u32 {
        self.combat.health()
    }

    pub fn maximum_health(&self) -> u32 {
        self.combat.maximum_health()
    }

    pub fn attributes(&self) -> PrimaryAttributes {
        self.profile.attributes
    }

    pub(crate) fn melee_defence(&self) -> MeleeDefence {
        self.combat.defence()
    }

    pub fn money(&self) -> u64 {
        self.money
    }

    pub fn cast(&self) -> Option<Cast> {
        self.cast
    }

    pub fn cooldown_until(&self, skill: u16) -> Option<Tick> {
        self.cooldown_until.get(&skill).copied()
    }

    pub fn skill_cooldowns(&self) -> impl Iterator<Item = (u16, Tick)> + '_ {
        self.cooldown_until
            .iter()
            .map(|(&skill, &tick)| (skill, tick))
    }

    pub fn global_cooldown(&self) -> Tick {
        self.global_cooldown
    }

    pub fn mana(&self) -> u16 {
        self.mana
    }

    pub fn maximum_mana(&self) -> u16 {
        self.casting.maximum_mana
    }

    pub fn active_effects(&self) -> impl Iterator<Item = TimedEffect> {
        self.effects.iter()
    }

    pub(crate) fn can_start_cast(
        &self,
        skill: crate::skill::Skill,
        tick: Tick,
    ) -> Result<(), CastDenial> {
        if self.health() == 0 {
            return Err(CastDenial::Dead);
        }
        if self.cast.is_some() {
            return Err(CastDenial::AlreadyCasting);
        }
        if self
            .cooldown_until(skill.id)
            .is_some_and(|until| tick < until)
        {
            return Err(CastDenial::CoolingDown);
        }
        if tick < self.global_cooldown {
            return Err(CastDenial::GlobalCooldown);
        }
        if self.mana < skill.mana_cost {
            return Err(CastDenial::InsufficientMana);
        }
        Ok(())
    }

    pub(crate) fn start_cast(&mut self, cast: Cast) -> Result<(), CastDenial> {
        self.can_start_cast(cast.skill, cast.start)?;
        let feet = self.position();
        self.walk_to(Vec2::new(feet.x, feet.z));
        self.cast = Some(cast);
        Ok(())
    }

    pub(crate) fn interrupt_cast(&mut self) -> Option<Cast> {
        self.cast.take()
    }

    pub(crate) fn complete_cast(
        &mut self,
        epicenter: Vec3,
        tick: Tick,
    ) -> Result<Cast, CastDenial> {
        let mut cast = self
            .cast
            .filter(|cast| cast.due <= tick)
            .ok_or(CastDenial::NoCast)?;
        let mana = self
            .mana
            .checked_sub(cast.skill.mana_cost)
            .ok_or(CastDenial::InsufficientMana)?;
        self.cast = None;
        self.mana = mana;
        self.cooldown_until
            .insert(cast.skill.id, after(tick, cast.skill.cooldown_ticks));
        self.global_cooldown = after(tick, self.casting.global_cooldown_ticks);
        cast.epicenter = epicenter;
        Ok(cast)
    }

    pub(crate) fn reset_mana(&mut self, tick: Tick) {
        self.mana = self.casting.maximum_mana;
        self.recovery_at = after(tick, self.casting.recovery_ticks);
    }

    pub(crate) fn recover_mana(&mut self, tick: Tick) -> bool {
        if !self.combat.alive() || tick < self.recovery_at {
            return false;
        }
        self.recovery_at = after(tick, self.casting.recovery_ticks);
        let before = self.mana;
        self.mana = self
            .mana
            .saturating_add(self.casting.mana_recovery)
            .min(self.casting.maximum_mana);
        before != self.mana
    }

    pub(crate) fn apply_effect(&mut self, effect: TimedEffect) -> TimedEffect {
        let effect = self.effects.apply(effect);
        self.update_movement_speed();
        effect
    }

    pub(crate) fn retain_effects(
        &mut self,
        keep: impl Fn(TimedEffect) -> bool,
    ) -> [Option<TimedEffect>; 3] {
        let removed = self.effects.retain(keep);
        if removed.iter().any(Option::is_some) {
            self.update_movement_speed();
        }
        removed
    }

    fn update_movement_speed(&mut self) {
        let speed = self.effects.movement_speed(self.permanent_speed);
        self.movement = Movement::described(self.position(), self.move_goal(), speed);
    }

    pub fn inventory(&self) -> InventoryState {
        let mut state = self.inventory.state();
        state.ready = state.bag.map(|entry| {
            let Some(stack) = entry.and_then(BagEntry::stack) else {
                return 0;
            };
            let StackKind::Consumable(consumable) = stack.definition.kind else {
                return 0;
            };
            consumable
                .cooldown
                .deadline(stack.definition.id, Tick::new(0))
                .and_then(|(key, _)| self.item_cooldowns.get(&key))
                .map_or(0, |deadline| deadline.number())
        });
        state
    }

    pub fn hand_stats(&self) -> HandStats {
        let mut hand = self.combat.hand();
        if let Some(category) = self.ammo_category()
            && let Some(stack) = self.inventory.loaded(category)
        {
            hand.attack += self.ammunition_bonus(category, stack);
        }
        hand
    }

    pub fn ammo_category(&self) -> Option<AmmoCategory> {
        AmmoCategory::for_family(self.usable_hand()?.equipment.weapon.family)
    }

    pub fn equipment_visual(&self) -> Option<u16> {
        self.inventory.main_hand().map(|item| item.equipment.visual)
    }

    pub(crate) fn ammunition_status(&self, category: AmmoCategory) -> (u64, u16, u32) {
        (
            self.inventory.revision(),
            self.inventory
                .loaded(category)
                .map_or(0, ItemStack::quantity),
            self.hand_stats().attack,
        )
    }

    fn ammunition_bonus(&self, category: AmmoCategory, stack: ItemStack) -> u32 {
        let StackKind::Ammunition { quality, .. } = stack.definition.kind else {
            unreachable!("a loaded stack holds ammunition")
        };
        let attributes = self.attributes();
        category.attack_bonus(quality, attributes.dexterity, attributes.concentration)
    }

    pub(crate) fn collect_stack(&mut self, stack: ItemStack) -> Result<(), InventoryDenial> {
        self.can_use_inventory()?;
        if self.cast.is_some() {
            return Err(InventoryDenial::Casting);
        }
        self.inventory.collect_stack(stack)
    }

    fn can_use_inventory(&self) -> Result<(), InventoryDenial> {
        if self.health() == 0 {
            return Err(InventoryDenial::Dead);
        }
        Ok(())
    }

    pub(crate) fn load_ammunition(
        &mut self,
        slot: usize,
        definition: u16,
    ) -> Result<(), InventoryDenial> {
        self.can_use_inventory()?;
        self.inventory.load(slot, definition)
    }

    pub(crate) fn unload_ammunition(
        &mut self,
        category: AmmoCategory,
        definition: u16,
    ) -> Result<(), InventoryDenial> {
        self.can_use_inventory()?;
        self.inventory.unload(category, definition)
    }

    pub(crate) fn discard_entry(
        &mut self,
        slot: usize,
        expected: BagEntryIdentity,
    ) -> Result<BagEntry, InventoryDenial> {
        self.can_use_inventory()?;
        self.inventory.discard(slot, expected)
    }

    pub(crate) fn consume(
        &mut self,
        slot: usize,
        definition: u16,
        tick: Tick,
    ) -> Result<Option<TimedEffect>, InventoryDenial> {
        self.can_use_inventory()?;
        if self.cast.is_some() {
            return Err(InventoryDenial::Casting);
        }
        let stack = self.inventory.stack(slot, definition)?;
        let StackKind::Consumable(item) = stack.definition.kind else {
            return Err(InventoryDenial::NotConsumable);
        };
        if self.progression.level() < item.minimum_level {
            return Err(InventoryDenial::LevelTooLow);
        }
        let deadline = item.cooldown.deadline(definition, tick);
        if let Some((key, _)) = deadline
            && self
                .item_cooldowns
                .get(&key)
                .is_some_and(|ready| tick < *ready)
        {
            return Err(InventoryDenial::Cooldown);
        }
        let mut effect = None;
        match item.effect {
            ConsumableEffect::Restore { resource, amount } => {
                if !self.restore(resource, amount) {
                    return Err(InventoryDenial::ResourceFull);
                }
            }
            ConsumableEffect::Recover {
                resource,
                amount,
                interval,
                duration,
            } => {
                let recovery = &mut self.periodic_recovery[resource.index()];
                if recovery.is_some_and(|current| current.active(tick)) {
                    return Err(InventoryDenial::AlreadyRecovering);
                }
                *recovery = Some(Recovery::new(tick, amount, interval, duration));
            }
            ConsumableEffect::Haste { percent, duration } => {
                effect = Some(self.apply_effect(TimedEffect::speed(
                    crate::skill::EffectKind::Haste,
                    self.id,
                    tick,
                    duration,
                    i16::from(percent),
                )));
            }
        }
        self.inventory.spend_item(slot, stack);
        if let Some((key, ready)) = deadline {
            self.item_cooldowns.insert(key, ready);
        }
        Ok(effect)
    }

    fn restore(&mut self, resource: Resource, amount: u16) -> bool {
        match resource {
            Resource::Health => self.combat.heal(u32::from(amount)) != 0,
            Resource::Mana => {
                let before = self.mana;
                self.mana = self.mana.saturating_add(amount).min(self.maximum_mana());
                before != self.mana
            }
        }
    }

    pub(crate) fn recover_from_items(&mut self, tick: Tick) -> [bool; 2] {
        Resource::ALL.map(|resource| {
            let entry = &mut self.periodic_recovery[resource.index()];
            if entry.is_some_and(|recovery| !recovery.active(tick)) {
                *entry = None;
            }
            entry
                .as_mut()
                .and_then(|recovery| recovery.due(tick))
                .is_some_and(|amount| self.restore(resource, amount))
        })
    }

    pub(crate) fn speed(&self) -> f32 {
        self.movement.speed()
    }

    pub(crate) fn melee_presentation(&self) -> MeleePresentation {
        MeleePresentation {
            visual: self.equipment_visual(),
            interval_ticks: self.combat.hand().interval_ticks,
        }
    }

    pub(crate) fn collect_item(&mut self, item: ItemInstance) -> Result<(), EquipmentDenial> {
        self.can_change_equipment()?;
        self.inventory.collect(item)
    }

    pub(crate) fn equip(
        &mut self,
        id: ItemInstanceId,
        rules: Option<&ProgressionRules>,
    ) -> Result<(ItemInstance, Option<ItemInstance>), EquipmentDenial> {
        self.can_change_equipment()?;
        let mut inventory = self.inventory;
        let (item, previous) = inventory.equip(id)?;
        if item.broken() {
            return Err(EquipmentDenial::Broken);
        }
        if !self.hand_eligible(item, self.progression, self.attributes(), rules) {
            return Err(EquipmentDenial::Requirements);
        }
        self.commit_equipment(inventory, rules)?;
        Ok((item, previous))
    }

    pub(crate) fn unequip(
        &mut self,
        id: ItemInstanceId,
        rules: Option<&ProgressionRules>,
    ) -> Result<ItemInstance, EquipmentDenial> {
        self.can_change_equipment()?;
        let mut inventory = self.inventory;
        let item = inventory.unequip(id)?;
        self.commit_equipment(inventory, rules)?;
        Ok(item)
    }

    fn commit_equipment(
        &mut self,
        inventory: Inventory,
        rules: Option<&ProgressionRules>,
    ) -> Result<(), EquipmentDenial> {
        let (profile, speed) = self
            .profile
            .equipped_profile(
                inventory.main_hand(),
                rules.map(|rules| (rules, self.progression)),
            )
            .map_err(|_| EquipmentDenial::InvalidCombatProfile)?;
        if self.combat.hand().edge_reach != profile.range
            && let Some((_, chase)) = &mut self.attack
        {
            *chase = Chase::default();
        }
        self.inventory = inventory;
        self.combat.recompose(profile);
        self.permanent_speed = speed;
        self.update_movement_speed();
        Ok(())
    }

    pub(crate) fn owned_equipment(&self, id: ItemInstanceId) -> Option<ItemInstance> {
        self.inventory.equipment(id)
    }

    pub(crate) fn modify_equipment(
        &mut self,
        item: ItemInstance,
        action: EquipmentAction,
        steps: &[RefinementStep],
        rules: Option<&ProgressionRules>,
        roll: impl FnOnce() -> u16,
    ) -> Result<EquipmentChange, EquipmentDenial> {
        self.can_change_equipment()?;
        let mut inventory = self.inventory;
        let change = inventory.modify_equipment(item, action, steps, self.money, roll)?;
        self.commit_equipment(inventory, rules)?;
        self.money -= change.coins;
        Ok(change)
    }

    fn usable_hand(&self) -> Option<ItemInstance> {
        self.inventory.main_hand().filter(|item| !item.broken())
    }

    pub(crate) fn broken_hand(&self) -> bool {
        self.inventory.main_hand().is_some_and(ItemInstance::broken)
    }

    pub(crate) fn wear_main_hand(
        &mut self,
        seed: u64,
        tick: Tick,
        rules: Option<&ProgressionRules>,
        spent_round: bool,
    ) -> Option<ItemInstance> {
        let item = self.usable_hand()?.wear(seed, tick)?;
        let mut inventory = self.inventory;
        inventory.replace_equipment(item);
        if !spent_round {
            inventory.advance_revision();
        }
        if item.broken() {
            self.commit_equipment(inventory, rules)
                .expect("the validated profile supports an unusable hand");
        } else {
            self.inventory = inventory;
        }
        Some(item)
    }

    fn can_change_equipment(&self) -> Result<(), EquipmentDenial> {
        if self.health() == 0 {
            return Err(EquipmentDenial::Dead);
        }
        if self.cast.is_some() {
            return Err(EquipmentDenial::Casting);
        }
        Ok(())
    }

    pub(crate) fn progression_view(&self, rules: &ProgressionRules) -> ProgressionView {
        ProgressionView {
            state: self.progression.state(rules),
            attributes: self.attributes(),
            health: self.health(),
            maximum_health: self.maximum_health(),
            melee: self.combat.profile().melee,
            speed: self.movement.speed(),
            passives: self.progression.passive_view(
                rules,
                self.usable_hand().map(|item| item.equipment.weapon.family),
            ),
        }
    }

    pub(crate) fn gain_experience(
        &mut self,
        rules: &ProgressionRules,
        amount: u32,
    ) -> Option<ProgressionChange> {
        let mut state = self.progression;
        let change = state.gain(rules, amount)?;
        self.commit_progression(rules, state)
            .expect("experience preserves eligibility and the validated profile envelope");
        Some(change)
    }

    pub(crate) fn allocate(
        &mut self,
        rules: &ProgressionRules,
        attribute: Attribute,
    ) -> Result<ProgressionChange, ProgressionDenial> {
        self.can_advance()?;
        let mut state = self.progression;
        state.allocate(attribute)?;
        self.commit_progression(rules, state)?;
        Ok(ProgressionChange::Allocated)
    }

    pub(crate) fn promote(
        &mut self,
        rules: &ProgressionRules,
        class: u16,
    ) -> Result<ProgressionChange, ProgressionDenial> {
        self.can_advance()?;
        let mut state = self.progression;
        state.promote(rules, class)?;
        self.commit_progression(rules, state)?;
        Ok(ProgressionChange::Promoted)
    }

    pub(crate) fn learn_passive(
        &mut self,
        rules: &ProgressionRules,
        skill: u16,
        rank: u8,
    ) -> Result<ProgressionChange, ProgressionDenial> {
        self.can_advance()?;
        let mut state = self.progression;
        state.buy_passive(rules, skill, rank)?;
        self.commit_progression(rules, state)?;
        Ok(ProgressionChange::LearnedPassive { skill, rank })
    }

    fn can_advance(&self) -> Result<(), ProgressionDenial> {
        if !self.combat.alive() {
            return Err(ProgressionDenial::Dead);
        }
        if self.cast.is_some() {
            return Err(ProgressionDenial::Casting);
        }
        Ok(())
    }

    fn hand_eligible(
        &self,
        item: ItemInstance,
        state: Progression,
        attributes: PrimaryAttributes,
        rules: Option<&ProgressionRules>,
    ) -> bool {
        item.equipment.requirements.allows(
            state.level(),
            state.class(),
            rules.and_then(|rules| rules.class_line(state.class())),
            attributes.values(),
        )
    }

    fn commit_progression(
        &mut self,
        rules: &ProgressionRules,
        state: Progression,
    ) -> Result<(), ProgressionDenial> {
        let invalid = ProgressionDenial::InvalidCombatProfile;
        let modifiers = rules.modifiers(state).ok_or(invalid)?;
        let profile = self
            .base
            .progressed(state.purchases(), modifiers)
            .map_err(|_| invalid)?;
        let hand = self.inventory().main_hand;
        if hand
            .is_some_and(|item| !self.hand_eligible(item, state, profile.attributes, Some(rules)))
        {
            return Err(ProgressionDenial::IneligibleHand);
        }
        let (effective, speed) = profile
            .equipped_profile(hand, Some((rules, state)))
            .map_err(|_| invalid)?;
        self.progression = state;
        self.profile = profile;
        self.combat.recompose(effective);
        self.permanent_speed = speed;
        self.update_movement_speed();
        self.inventory.advance_revision();
        Ok(())
    }

    pub(crate) fn has_approach(&self) -> bool {
        self.attack.is_some() || self.pickup.is_some()
    }

    pub(crate) fn pickup_target(&self) -> Option<DropId> {
        self.pickup.map(|(id, _)| id)
    }

    pub(crate) fn begin_pickup(&mut self, target: DropId) -> bool {
        if self.pickup_target() == Some(target) {
            return false;
        }
        self.attack = None;
        self.pickup = Some((target, Chase::default()));
        true
    }

    pub(crate) fn credit_drop(&mut self, coins: u64) -> Option<u64> {
        self.money = self.money.checked_add(coins)?;
        Some(self.money)
    }

    pub(crate) fn take_damage(&mut self, damage: u64, tick: Tick) -> u32 {
        let applied = self.combat.take_damage(damage);
        if self.health() == 0 {
            self.periodic_recovery = [None; 2];
            let position = self.position();
            self.movement = Movement::described(position, None, self.movement.speed());
            self.respawn_at = Some(Tick::new(tick.number() + RESPAWN_TICKS));
        }
        applied
    }

    pub(crate) fn receive_healing(&mut self, amount: u32) -> Result<u32, HealDenial> {
        if self.health() == 0 {
            return Err(HealDenial::Dead);
        }
        Ok(self.combat.heal(amount))
    }

    pub(crate) fn heal(&mut self) -> Result<u32, HealDenial> {
        self.receive_healing(self.maximum_health())?;
        Ok(self.health())
    }

    pub(crate) fn respawn_if_due(
        &mut self,
        ground: &(impl Ground + ?Sized),
        spawn: Vec2,
        tick: Tick,
    ) -> Option<Vec3> {
        if tick < self.respawn_at? {
            return None;
        }
        self.movement = Movement::standing(ground, spawn, self.movement.speed()).ok()?;
        self.respawn_at = None;
        self.reset_mana(tick);
        self.combat.restore();
        Some(self.position())
    }

    pub fn radius(&self) -> f32 {
        self.combat.radius()
    }

    pub fn facing(&self) -> Vec2 {
        self.facing.direction()
    }

    pub(crate) fn face_attack_target(&mut self, target: Vec3, radius: f32) -> Option<Vec2> {
        self.facing
            .at_melee_range(self.movement, target, self.combat.reach(radius))
    }

    pub(crate) fn attack_target(&self) -> Option<MonsterId> {
        self.attack.map(|(id, _)| id)
    }

    pub(crate) fn attack(&mut self, target: MonsterId) -> bool {
        if self.attack_target() == Some(target) {
            return false;
        }
        self.attack = Some((target, Chase::default()));
        self.pickup = None;
        true
    }

    pub(crate) fn cancel_approach(&mut self) -> bool {
        let active = self.has_approach();
        if active {
            self.attack = None;
            self.pickup = None;
            let at = self.position();
            self.movement = self.movement.walk_to(Vec2::new(at.x, at.z));
            true
        } else {
            false
        }
    }

    pub(crate) fn approach(&mut self, tick: Tick, at: Vec2, defender_radius: f32) -> bool {
        let from = self.position();
        let from = Vec2::new(from.x, from.z);
        let Some((_, chase)) = self.attack.as_mut() else {
            return false;
        };
        let goal = match chase.approach(
            tick,
            from,
            at,
            self.combat.reach(defender_radius),
            self.movement.is_walking(),
        ) {
            ChaseWalk::Hold => return false,
            ChaseWalk::Stop => from,
            ChaseWalk::MoveTo(goal) => goal,
        };
        let before = self.movement.move_goal();
        self.movement = self.movement.walk_to(goal);
        before != self.movement.move_goal()
    }

    pub(crate) fn approach_drop(&mut self, tick: Tick, at: Vec2, range: f32) -> bool {
        let from = self.position();
        let from = Vec2::new(from.x, from.z);
        let Some((_, chase)) = self.pickup.as_mut() else {
            return false;
        };
        let goal = match chase.approach_pickup(tick, from, at, range, self.movement.is_walking()) {
            ChaseWalk::Hold => return false,
            ChaseWalk::Stop => from,
            ChaseWalk::MoveTo(goal) => goal,
        };
        let before = self.movement.move_goal();
        self.movement = self.movement.walk_to(goal);
        before != self.movement.move_goal()
    }

    pub(crate) fn projectile_speed(&self) -> Option<f32> {
        self.usable_hand()?.equipment.weapon.projectile_speed
    }

    pub(crate) fn can_release(&self, tick: Tick, distance_squared: f32, radius: f32) -> bool {
        self.combat.can_begin_strike(tick, distance_squared, radius)
    }

    pub(crate) fn release(
        &mut self,
        tick: Tick,
        distance_squared: f32,
        radius: f32,
    ) -> Result<Option<(MeleeStats, AmmoCategory)>, InventoryDenial> {
        let category = self.ammo_category().ok_or(InventoryDenial::NoAmmunition)?;
        let stack = self
            .inventory
            .loaded(category)
            .ok_or(InventoryDenial::NoAmmunition)?;
        let bonus = self.ammunition_bonus(category, stack);
        let Some(mut attack) = self.combat.begin_strike(tick, distance_squared, radius) else {
            return Ok(None);
        };
        attack.attack += bonus;
        self.inventory.spend_round(category, stack);
        Ok(Some((attack, category)))
    }

    pub(crate) fn strike(
        &mut self,
        seed: u64,
        tick: Tick,
        target: MonsterId,
        distance_squared: f32,
        defence: MeleeDefence,
    ) -> Option<Strike> {
        self.combat.strike(
            seed,
            self.id.number(),
            target.number(),
            tick,
            distance_squared,
            defence,
        )
    }

    /// Where it stands, on the ground.
    pub fn position(&self) -> Vec3 {
        self.movement.position()
    }

    /// The point it walks to, if it is walking.
    pub fn move_goal(&self) -> Option<Vec2> {
        self.movement.move_goal()
    }

    /// Its walk from tick `start`, as it stands now: where it is, its goal and its speed.
    pub fn walk(&self, start: Tick) -> Walk {
        Walk {
            start,
            from: self.movement.position(),
            move_goal: self.movement.move_goal(),
            speed: self.movement.speed(),
        }
    }

    /// Told to walk to `goal` (x, z): the walking rule's `walk_to`, the new goal replacing any
    /// previous one (none if the goal is where it stands).
    pub(crate) fn walk_to(&mut self, goal: Vec2) {
        self.movement = self.movement.walk_to(goal);
    }

    /// One tick of walking on `ground`, by the walking rule (`rol-sim`): the tick `tick`. Returns
    /// the walk it now stands in if the ground stopped it short of its goal (steep ground, or no
    /// ground: a walk without a goal, from where it stopped, which is where it stood before this
    /// tick), so the space records it; nothing when it walked on, arrived or stood.
    pub(crate) fn step(&mut self, ground: &(impl Ground + ?Sized), tick: Tick) -> Option<Walk> {
        let before = self.walk(tick);
        self.movement = self.movement.step(ground);
        let at = self.movement.position();
        self.facing.observe_walk(before, at);
        let stopped_short = before.move_goal.is_some_and(|goal| {
            self.movement.move_goal().is_none() && Vec2::new(at.x, at.z) != goal
        });
        stopped_short.then_some(Walk {
            move_goal: None,
            ..before
        })
    }

    /// Moved at once to the ground at `to` (x, z), standing still, if there is walkable ground
    /// there; returns where it now stands.
    pub(crate) fn teleport(
        &mut self,
        ground: &(impl Ground + ?Sized),
        to: Vec2,
    ) -> Result<Vec3, TeleportDenial> {
        if self.health() == 0 {
            return Err(TeleportDenial::Dead);
        }
        let gradient = ground
            .gradient(to.x, to.y)
            .ok_or(TeleportDenial::NoGround)?;
        if !is_walkable(gradient) {
            return Err(TeleportDenial::NotWalkable);
        }
        let movement = Movement::standing(ground, to, self.movement.speed())
            .map_err(|_| TeleportDenial::NoGround)?;
        self.movement = movement;
        Ok(movement.position())
    }
}

/// Private character values at the same revision as the owner's inventory.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProgressionView {
    pub state: ProgressionState,
    pub attributes: PrimaryAttributes,
    pub health: u32,
    pub maximum_health: u32,
    pub melee: MeleeStats,
    pub speed: f32,
    pub passives: [Option<PassiveView>; PASSIVE_SLOTS],
}

#[derive(Debug)]
pub struct PassiveProfileError {
    pub ranks: [Option<(u16, u8)>; PASSIVE_SLOTS],
    pub reason: HandStatError,
}

/// The starting authored attributes and effective combat values assigned at entry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerProfile {
    pub attributes: PrimaryAttributes,
    pub combat: CombatProfile,
}

impl PlayerProfile {
    pub fn progressed(
        self,
        purchases: [u16; 6],
        (health, hit): (u32, u16),
    ) -> Result<Self, HandStatError> {
        let attributes = self
            .attributes
            .invested(purchases)
            .ok_or(HandStatError::Attributes)?;
        let mut combat = self.combat;
        combat.health = combat
            .health
            .checked_add(health)
            .ok_or(HandStatError::Vitality)?;
        let base_attack = combat
            .melee
            .attack
            .checked_sub(u32::from(self.attributes.strength) / 2)
            .and_then(|base| u16::try_from(base).ok())
            .ok_or(HandStatError::Attack)?;
        combat.melee = attributes.melee(base_attack);
        combat.melee.hit = combat
            .melee
            .hit
            .checked_add(hit)
            .ok_or(HandStatError::Attributes)?;
        combat.hand().validated()?;
        Ok(Self { attributes, combat })
    }

    pub fn hand_with(self, weapon: Weapon) -> Result<HandStats, HandStatError> {
        let stats = self.attributes;
        let (primary_attack, ranged) = match weapon.family {
            WeaponFamily::Waystaff => (u32::from(stats.strength) / 2, false),
            WeaponFamily::LightBlade => (u32::from(stats.dexterity) / 2, false),
            WeaponFamily::Bow | WeaponFamily::Crossbow => (u32::from(stats.dexterity) / 2, true),
            WeaponFamily::Launcher => (
                (u32::from(stats.strength) + u32::from(stats.concentration)) / 4,
                true,
            ),
        };
        let hand = HandStats::compose(
            primary_attack,
            weapon.base_attack,
            weapon.attack_bonus,
            weapon.base_period,
            weapon.speed_index,
            weapon.edge_reach,
        )?;
        match (ranged, weapon.projectile_speed) {
            (false, None) => hand.validated(),
            (true, Some(speed)) if (16.0..=32.0).contains(&speed) => hand.validated_ranged(),
            _ => Err(HandStatError::Delivery),
        }
    }

    fn effective_hand(
        self,
        weapon: Option<Weapon>,
        progression: Option<(&ProgressionRules, Progression)>,
    ) -> Result<(HandStats, f32), HandStatError> {
        let mut hand =
            weapon.map_or_else(|| Ok(self.combat.hand()), |weapon| self.hand_with(weapon))?;
        let (attack, speed_tenths) = progression.map_or((0, 0), |(rules, state)| {
            rules.passive_bonuses(
                state,
                self.attributes.values(),
                weapon.map(|weapon| weapon.family),
            )
        });
        if attack != 0 {
            hand.attack = hand
                .attack
                .checked_add(attack)
                .filter(|&value| value <= 28)
                .ok_or(HandStatError::Attack)?;
        }
        let speed = if speed_tenths == 0 {
            self.attributes.movement_speed()
        } else {
            let tenths =
                50 + 2 * (i32::from(self.attributes.dexterity) - 10) + i32::from(speed_tenths);
            if !(1..=76).contains(&tenths) {
                return Err(HandStatError::Speed);
            }
            tenths as f32 / 10.0
        };
        Ok((hand, speed))
    }

    fn equipped_profile(
        self,
        item: Option<ItemInstance>,
        progression: Option<(&ProgressionRules, Progression)>,
    ) -> Result<(CombatProfile, f32), HandStatError> {
        let item = item.filter(|item| !item.broken());
        let (mut hand, speed) =
            self.effective_hand(item.map(|item| item.equipment.weapon), progression)?;
        let mut profile = self.combat;
        if let Some(item) = item {
            hand.attack = hand
                .attack
                .checked_add(item.attack_bonus())
                .filter(|attack| *attack <= 34)
                .ok_or(HandStatError::Attack)?;
            profile.melee.hit = profile
                .melee
                .hit
                .checked_add(item.hit_bonus())
                .ok_or(HandStatError::Attributes)?;
        }
        profile.melee.attack = hand.attack;
        profile.range = hand.edge_reach;
        profile.interval_ticks = hand.interval_ticks;
        Ok((profile, speed))
    }

    pub fn validate_passives(
        self,
        rules: &ProgressionRules,
        level: u8,
        class: u16,
        weapon: Option<Weapon>,
        ammunition_quality: u16,
        upgrades: GradeBonus,
    ) -> Result<(), PassiveProfileError> {
        for state in rules.reachable_passive_states(level, class) {
            self.effective_hand(weapon, Some((rules, state)))
                .and_then(|(hand, speed)| {
                    let bonus = weapon
                        .and_then(|weapon| AmmoCategory::for_family(weapon.family))
                        .map_or(0, |category| {
                            category.attack_bonus(
                                ammunition_quality,
                                self.attributes.dexterity,
                                self.attributes.concentration,
                            )
                        });
                    let upgraded = hand.attack + u32::from(upgrades.attack);
                    if hand.attack + bonus > 29 || upgraded > 34 || upgraded + bonus > 35 {
                        return Err(HandStatError::Attack);
                    }
                    self.combat
                        .melee
                        .hit
                        .checked_add(u16::from(upgrades.hit))
                        .ok_or(HandStatError::Attributes)?;
                    Ok((hand, speed))
                })
                .map_err(|reason| PassiveProfileError {
                    ranks: state
                        .passive_view(rules, weapon.map(|weapon| weapon.family))
                        .map(|entry| {
                            entry
                                .filter(|passive| passive.active)
                                .map(|passive| (passive.skill, passive.rank))
                        }),
                    reason,
                })?;
        }
        Ok(())
    }
}

/// The only way the infrastructure gets a player (docs/CONVENTIONS.md, section 5.10): standing
/// at the spawn point, at the player's speed. The space uses it when a player enters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerFactory {
    spawn: Vec2,
    default: PlayerProfile,
    starting_class: u16,
    casting: CastingRules,
}

impl PlayerFactory {
    /// Players standing at `spawn` (x, z) when they enter.
    pub fn new(spawn: Vec2, default: PlayerProfile) -> Self {
        Self {
            spawn,
            default,
            starting_class: 0,
            casting: CastingRules::default(),
        }
    }

    pub fn with_casting(mut self, rules: CastingRules) -> Self {
        self.casting = rules;
        self
    }

    pub(crate) fn with_starting_class(mut self, class: u16) -> Self {
        self.starting_class = class;
        self
    }

    /// The spawn point (x, z).
    pub fn spawn(&self) -> Vec2 {
        self.spawn
    }

    /// A new player standing at the spawn point, or `None` if there is no ground there (the
    /// space checks it when it is made, so it never happens in play).
    pub fn create(
        &self,
        id: PlayerId,
        name: PlayerName,
        profile: Option<PlayerProfile>,
        ground: &(impl Ground + ?Sized),
    ) -> Option<Player> {
        let profile = profile.unwrap_or(self.default);
        let permanent_speed = profile.attributes.movement_speed();
        Some(Player {
            id,
            name,
            movement: Movement::standing(ground, self.spawn, permanent_speed).ok()?,
            combat: Combat::new(profile.combat),
            base: profile,
            profile,
            progression: Progression::new(self.starting_class),
            facing: Facing::default(),
            attack: None,
            pickup: None,
            respawn_at: None,
            money: 0,
            cast: None,
            cooldown_until: BTreeMap::new(),
            global_cooldown: Tick::ZERO,
            casting: self.casting,
            mana: self.casting.maximum_mana,
            recovery_at: after(Tick::ZERO, self.casting.recovery_ticks),
            effects: TimedEffects::default(),
            permanent_speed,
            inventory: Inventory::default(),
            item_cooldowns: BTreeMap::new(),
            periodic_recovery: [None; 2],
        })
    }
}
