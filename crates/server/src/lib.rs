//! The game's domain (milestone 13): the authoritative rules of a space, in **DDD with a rich
//! model** (docs/CONVENTIONS.md, section 5). Pure and deterministic: no clock (time is the
//! [`rol_sim::Tick`], advanced by whoever runs the loop), no IO, no threads, no network and no
//! wire format. `rol-infrastructure` turns messages into calls on the [`Space`] and the
//! [`DomainEvent`]s it records into messages, at its boundary (docs/PLAN.md, section 2).
//!
//! The modules are layers (D11 (c); docs/CONVENTIONS.md, section 5.1, checked by
//! `cargo xtask arch`), lowest first: ids and value types (`id`, `name`, `area`), then rule
//! contexts (`spatial`, milestone 14: who stands near whom; the walking rule lives in
//! `rol-sim`), then aggregates (`player`), then the [`Space`] on top, which owns every aggregate
//! and orchestrates the operations between them.

mod area;
mod combat;
mod facing;
mod id;
mod item;
mod monster;
mod name;
mod player;
mod progression;
mod random;
mod skill;
mod space;
mod spatial;

pub use area::Area;
pub use combat::{
    CombatProfile, HandStatError, HandStats, MeleeOutcome, MeleePresentation, MeleeStats,
    PrimaryAttributes, melee_interval,
};
pub use id::{
    ActorId, CastId, DropId, ItemInstanceId, MonsterId, PlayerId, ProjectileId, WeaponFamily,
};
pub use item::{
    AmmoCategory, BAG_SLOTS, BagEntry, BagEntryIdentity, Consumable, ConsumableEffect, Equipment,
    EquipmentAction, EquipmentChange, EquipmentDegree, EquipmentDenial, EquipmentDrop,
    EquipmentOutcome, EquipmentRequirements, Gem, GradeBonus, InventoryDenial, InventoryState,
    ItemCooldown, ItemInstance, ItemLocation, ItemStack, RefinementStep, RequiredClass, Resource,
    Socket, StackDefinition, StackKind, Weapon,
};
pub use monster::{Monster, MonsterFactory, SpawnMonsterDenial};
pub use name::{InvalidName, MAX_NAME_LENGTH, PlayerName};
pub use player::{
    HealDenial, PassiveProfileError, Player, PlayerFactory, PlayerProfile, ProgressionView,
    SPAWN_POINT, TeleportDenial,
};
pub use progression::{
    Attribute, Class, PASSIVE_SLOTS, Passive, PassiveEffect, PassiveRank, PassiveView,
    ProgressionChange, ProgressionDenial, ProgressionRules, ProgressionState,
};
pub use skill::{
    Cast, CastDenial, CastPhase, CastTarget, CastingRules, EffectKind, Skill, SkillEffect,
    TimedEffect,
};
pub use space::{
    AttackDenial, DomainEvent, DropContents, EnterDenial, GroundDrop, LeaveDenial, PickupDenial,
    ProjectileEnd, ProjectileLaunch, ProjectileResult, Space, SpaceError, WalkToDenial,
};
pub use spatial::{BUCKET, SpatialIndex};
