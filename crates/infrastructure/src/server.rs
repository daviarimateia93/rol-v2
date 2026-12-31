//! The running server: the space on its tick thread, and the listener and the connections on a
//! `tokio` runtime (milestone 13, D3 (a)).
//!
//! **An async runtime** runs many tasks on a few threads: a task waiting for its socket gives
//! its thread to another until the operating system says the socket is ready. Hundreds of
//! connections then cost hundreds of small tasks, not hundreds of threads. The space does not
//! run there: it ticks on a plain thread of its own, deterministic and without locks, and talks
//! to the tasks through channels (PLAN 3).

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;

use log::{info, warn};
use rol_server::{
    CombatProfile, MeleeStats, MonsterFactory, PlayerFactory, PlayerName, PlayerProfile,
    PrimaryAttributes, SPAWN_POINT, Space, SpaceError, melee_interval,
};
use tokio::net::TcpListener;
use tokio::runtime::Runtime;

use crate::clock::Clock;
use crate::config::Config;
use crate::connection::{self, Inbound, Open, Shared};
use crate::console::ConsoleCommand;
use crate::metrics::{TickSignal, Traffic};
use crate::outbox::Outbox;
use crate::region::LoadedRegion;
use crate::tick_loop::TickLoop;

fn combat(data: &rol_data::Combat, melee: MeleeStats) -> CombatProfile {
    CombatProfile {
        health: data.health,
        melee,
        interval_ticks: melee_interval(data.base_period_ms, data.attack_speed_index)
            .expect("validated cadence fits whole ticks"),
        range: data.attack_range,
        radius: data.radius,
    }
}

fn player_profile(data: &rol_data::Player, primary: rol_data::PrimaryAttributes) -> PlayerProfile {
    let attributes = PrimaryAttributes {
        strength: primary.strength,
        dexterity: primary.dexterity,
        intelligence: primary.intelligence,
        concentration: primary.concentration,
        charm: primary.charm,
        sense: primary.sense,
    };
    PlayerProfile {
        attributes,
        combat: combat(&data.combat, attributes.melee(data.unarmed_base_attack)),
    }
}

fn weapon_family(family: rol_data::WeaponFamily) -> rol_server::WeaponFamily {
    match family {
        rol_data::WeaponFamily::Waystaff => rol_server::WeaponFamily::Waystaff,
        rol_data::WeaponFamily::LightBlade => rol_server::WeaponFamily::LightBlade,
        rol_data::WeaponFamily::Bow => rol_server::WeaponFamily::Bow,
        rol_data::WeaponFamily::Crossbow => rol_server::WeaponFamily::Crossbow,
        rol_data::WeaponFamily::Launcher => rol_server::WeaponFamily::Launcher,
    }
}

fn passive_definition(data: &rol_data::Passive) -> rol_server::Passive {
    use rol_data::{PassiveEffect, ScalingPrimary};
    use rol_server::Attribute;
    rol_server::Passive {
        id: data.id,
        class_line: data.class_line,
        weapon: data.weapon.map(weapon_family),
        ranks: std::array::from_fn(|index| {
            let rank = data.ranks[index];
            rol_server::PassiveRank {
                minimum_level: rank.minimum_level,
                cost: rank.cost,
                effect: match rank.effect {
                    PassiveEffect::FlatAttack(value) => {
                        rol_server::PassiveEffect::FlatAttack(value)
                    }
                    PassiveEffect::SpeedTenths(value) => {
                        rol_server::PassiveEffect::SpeedTenths(value)
                    }
                    PassiveEffect::ScaledAttack(primary, percent) => {
                        rol_server::PassiveEffect::ScaledAttack(
                            match primary {
                                ScalingPrimary::Strength => Attribute::Strength,
                                ScalingPrimary::Dexterity => Attribute::Dexterity,
                                ScalingPrimary::Intelligence => Attribute::Intelligence,
                                ScalingPrimary::Concentration => Attribute::Concentration,
                                ScalingPrimary::Charm => Attribute::Charm,
                                ScalingPrimary::Sense => Attribute::Sense,
                            },
                            percent,
                        )
                    }
                },
            }
        }),
    }
}

fn progression_rules(tables: &rol_data::Tables) -> rol_server::ProgressionRules {
    let data = tables.progression();
    rol_server::ProgressionRules::new(
        data.starting_class,
        data.thresholds.clone(),
        data.attribute_points_per_level,
        data.skill_points_per_level,
        data.health_per_level,
        data.classes.iter().map(|class| rol_server::Class {
            id: class.id,
            parent: class.parent,
            minimum_level: class.minimum_level,
            health_bonus: class.health_bonus,
            hit_bonus: class.hit_bonus,
        }),
    )
    .with_passives(std::array::from_fn(|index| {
        tables.passives().get(index).map(passive_definition)
    }))
}

fn equipment_definitions(
    tables: &rol_data::Tables,
) -> Result<BTreeMap<u16, rol_server::Equipment>, StartError> {
    let items: BTreeMap<_, _> = tables
        .items()
        .iter()
        .map(|item| {
            let rol_data::EquipmentSlot::MainHand = item.slot;
            let weapon = &item.weapon;
            let definition = rol_server::Equipment {
                definition: item.id,
                visual: item.visual_id,
                degree: item.degree.map_or_else(Default::default, |degree| {
                    rol_server::EquipmentDegree {
                        maximum: degree.maximum,
                        wear_chance: degree.wear_chance,
                        wear_loss: degree.wear_loss,
                        schedule: degree.schedule,
                        repair_rate: degree.repair_rate,
                    }
                }),
                requirements: rol_server::EquipmentRequirements {
                    level: item.requirements.level,
                    class: item.requirements.class.map(|class| match class {
                        rol_data::RequiredClass::Exact(id) => rol_server::RequiredClass::Exact(id),
                        rol_data::RequiredClass::Line(id) => rol_server::RequiredClass::Line(id),
                    }),
                    primaries: [
                        item.requirements.primaries.strength,
                        item.requirements.primaries.dexterity,
                        item.requirements.primaries.intelligence,
                        item.requirements.primaries.concentration,
                        item.requirements.primaries.charm,
                        item.requirements.primaries.sense,
                    ],
                },
                weapon: rol_server::Weapon {
                    family: weapon_family(weapon.family),
                    base_attack: weapon.base_attack,
                    attack_bonus: weapon.attack_bonus,
                    base_period: std::time::Duration::from_millis(weapon.base_period_ms),
                    speed_index: weapon.speed_index,
                    edge_reach: weapon.edge_reach,
                    projectile_speed: weapon.projectile_speed,
                },
            };
            (item.id, definition)
        })
        .collect();
    let data = tables.player();
    for (name, attributes) in [("strength", data.strength), ("mobility", data.mobility)] {
        let profile = player_profile(data, attributes);
        profile.combat.hand().validated().map_err(|reason| {
            StartError::CombatContent(format!("player.ron: {name}, empty hand: {reason:?}"))
        })?;
        for (id, item) in &items {
            if !item.requirements.allows(
                1,
                tables.progression().starting_class,
                None,
                profile.attributes.values(),
            ) {
                continue;
            }
            profile.hand_with(item.weapon).map_err(|reason| {
                StartError::CombatContent(format!("items.ron: {name}, item {id}: {reason:?}"))
            })?;
        }
    }
    validate_progressed_hands(tables, &items)?;
    validate_passive_profiles(tables, &items)?;
    Ok(items)
}

fn validate_passive_profiles(
    tables: &rol_data::Tables,
    items: &BTreeMap<u16, rol_server::Equipment>,
) -> Result<(), StartError> {
    let quality = |family| {
        let category = rol_server::AmmoCategory::for_family(family);
        tables
            .supplies()
            .iter()
            .filter_map(|supply| match supply.kind {
                rol_data::SupplyKind::Ammunition {
                    category: authored,
                    quality,
                } if Some(ammo_category(authored)) == category => Some(quality),
                _ => None,
            })
            .max()
            .unwrap_or(0)
    };
    let upgrades: BTreeMap<_, _> = tables
        .items()
        .iter()
        .map(|item| {
            let mut bonus = rol_server::GradeBonus::default();
            if let Some(degree) = item.degree {
                if let Some(schedule) = tables
                    .refinement()
                    .iter()
                    .find(|rule| rule.id == degree.schedule)
                {
                    for step in &schedule.steps {
                        bonus.attack = bonus.attack.max(step.attack);
                        bonus.hit = bonus.hit.max(step.hit);
                    }
                }
                if degree.sockets > 0 {
                    bonus.hit += tables
                        .supplies()
                        .iter()
                        .filter_map(|supply| match supply.kind {
                            rol_data::SupplyKind::Gem { hit, families }
                                if families.allows(item.weapon.family) =>
                            {
                                Some(hit as u8)
                            }
                            _ => None,
                        })
                        .max()
                        .unwrap_or(0);
                }
            }
            (item.id, bonus)
        })
        .collect();
    let data = tables.progression();
    let levels = data.thresholds.len() as u8;
    let budget = data.attribute_points_per_level * u16::from(levels);
    let level = levels + 1;
    let rules = progression_rules(tables);
    // Bonuses are nonnegative. At the cap, each line and all reachable rank
    // selections remain available. Spending the remaining attribute points also
    // keeps any lower-level equipment requirements satisfied.
    let purchases = (0..=budget).flat_map(|strength| {
        (0..=budget - strength).flat_map(move |dexterity| {
            let remaining = budget - strength - dexterity;
            (0..=remaining).map(move |concentration| {
                [
                    strength,
                    dexterity,
                    0,
                    concentration,
                    0,
                    remaining - concentration,
                ]
            })
        })
    });
    for (origin, base) in [
        ("strength", tables.player().strength),
        ("mobility", tables.player().mobility),
    ] {
        let profile = player_profile(tables.player(), base);
        for purchases in purchases.clone() {
            for class in &data.classes {
                let grown = profile
                    .progressed(purchases, (0, class.hit_bonus))
                    .map_err(|reason| {
                        StartError::CombatContent(format!(
                            "player.ron: {origin}, primaries {purchases:?}: {reason:?}"
                        ))
                    })?;
                let line = class.parent.map(|parent| {
                    if parent == data.starting_class {
                        class.id
                    } else {
                        parent
                    }
                });
                let hands = std::iter::once(None).chain(
                    items
                        .values()
                        .filter(|item| {
                            item.requirements.allows(
                                level,
                                class.id,
                                line,
                                grown.attributes.values(),
                            )
                        })
                        .map(Some),
                );
                for item in hands {
                    grown.validate_passives(&rules, level, class.id, item.map(|item| item.weapon),
                        item.map_or(0, |item| quality(item.weapon.family)),
                        item.map_or_else(Default::default, |item| upgrades[&item.definition])).map_err(|error| {
                        let ranks: Vec<_> = error.ranks.into_iter().flatten().collect();
                        StartError::CombatContent(format!(
                            "passives.ron: ranks {ranks:?}.effect for {origin}, class {}, hand {:?}, compatible supplies.ron quality: {:?}",
                            class.id, item.map(|item| item.definition), error.reason,
                        ))
                    })?;
                }
            }
        }
    }
    Ok(())
}

fn ammo_category(category: rol_data::AmmoCategory) -> rol_server::AmmoCategory {
    match category {
        rol_data::AmmoCategory::Arrow => rol_server::AmmoCategory::Arrow,
        rol_data::AmmoCategory::Shell => rol_server::AmmoCategory::Shell,
    }
}

fn supply_definition(supply: &rol_data::Supply) -> rol_server::StackDefinition {
    use rol_data::{ItemCooldown as Cooldown, RecoveryEffect as Effect, SupplyKind as Kind};
    use rol_server::{Consumable, ConsumableEffect, ItemCooldown, StackKind};
    let resource = |resource| match resource {
        rol_data::Resource::Health => rol_server::Resource::Health,
        rol_data::Resource::Mana => rol_server::Resource::Mana,
    };
    let ticks = |milliseconds| milliseconds / rol_sim::TICK.as_millis() as u64;
    let kind = match supply.kind {
        Kind::Material => StackKind::Material,
        Kind::Gem { hit, families } => StackKind::Gem(rol_server::Gem {
            hit,
            families: [
                families.waystaff,
                families.light_blade,
                families.bow,
                families.crossbow,
                families.launcher,
            ],
        }),
        Kind::Ammunition { category, quality } => StackKind::Ammunition {
            category: ammo_category(category),
            quality,
        },
        Kind::Consumable {
            minimum_level,
            effect,
            cooldown,
        } => {
            let effect = match effect {
                Effect::Restore {
                    resource: to,
                    amount,
                } => ConsumableEffect::Restore {
                    resource: resource(to),
                    amount,
                },
                Effect::Recover {
                    resource: to,
                    amount,
                    interval_ms,
                    duration_ms,
                } => ConsumableEffect::Recover {
                    resource: resource(to),
                    amount,
                    interval: ticks(interval_ms),
                    duration: ticks(duration_ms),
                },
                Effect::Haste {
                    percent,
                    duration_ms,
                } => ConsumableEffect::Haste {
                    percent,
                    duration: ticks(duration_ms),
                },
            };
            let cooldown = match cooldown {
                Cooldown::None => ItemCooldown::None,
                Cooldown::Individual { duration_ms } => ItemCooldown::Individual {
                    ticks: ticks(duration_ms),
                },
                Cooldown::Group { group, duration_ms } => ItemCooldown::Group {
                    group,
                    ticks: ticks(duration_ms),
                },
            };
            StackKind::Consumable(Consumable {
                minimum_level,
                effect,
                cooldown,
            })
        }
    };
    rol_server::StackDefinition {
        id: supply.id,
        limit: supply.limit,
        kind,
    }
}

fn validate_progressed_hands(
    tables: &rol_data::Tables,
    items: &BTreeMap<u16, rol_server::Equipment>,
) -> Result<(), StartError> {
    let data = tables.progression();
    let budget = data.attribute_points_per_level * data.thresholds.len() as u16;
    let level = data.thresholds.len() as u8 + 1;
    for (origin, primaries) in [
        ("strength", tables.player().strength),
        ("mobility", tables.player().mobility),
    ] {
        let profile = player_profile(tables.player(), primaries);
        let fail = |file, detail| StartError::CombatContent(format!("{file}: {origin}, {detail}"));
        // Each effective value is monotone in its relevant primary. The full budget in
        // each allocatable primary checks the reachable endpoints for the empty hand.
        for index in [0, 1, 3, 5] {
            let mut purchases = [0; 6];
            purchases[index] = budget;
            for class in &data.classes {
                let maximum_bonus =
                    u32::from(level - 1) * data.health_per_level + class.health_bonus;
                profile
                    .progressed(purchases, (maximum_bonus, class.hit_bonus))
                    .map_err(|reason| {
                        fail(
                            "player.ron",
                            format!("class {}, growth in primary {index}: {reason:?}", class.id),
                        )
                    })?;
            }
        }
        for item in items.values() {
            let index = match item.weapon.family {
                rol_server::WeaponFamily::Waystaff | rol_server::WeaponFamily::Launcher => 0,
                rol_server::WeaponFamily::LightBlade
                | rol_server::WeaponFamily::Bow
                | rol_server::WeaponFamily::Crossbow => 1,
            };
            // Minimum primaries reserve their necessary investment before the remainder
            // can raise a weapon's attack. A read-only minimum may rule a profile out.
            let mut minimum = [0; 6];
            for (index, (base, required)) in profile
                .attributes
                .values()
                .into_iter()
                .zip(item.requirements.primaries)
                .enumerate()
            {
                minimum[index] = required.saturating_sub(base);
            }
            if minimum[2] > 0 || minimum[4] > 0 {
                continue;
            }
            let spent: u32 = minimum.into_iter().map(u32::from).sum();
            if spent > u32::from(budget) {
                continue;
            }
            let mut maximum = minimum;
            maximum[index] += budget - spent as u16;
            // Only attack depends on the growth; cadence and reach are validated in
            // equipment_definitions before this check.
            for purchases in [minimum, maximum] {
                let attributes = profile.attributes.invested(purchases).ok_or_else(|| {
                    fail(
                        "items.ron",
                        format!(
                            "item {}: permanent primary requirement overflows",
                            item.definition
                        ),
                    )
                })?;
                PlayerProfile {
                    attributes,
                    ..profile
                }
                .hand_with(item.weapon)
                .map_err(|reason| {
                    fail(
                        "items.ron",
                        format!("item {}, reachable hand: {reason:?}", item.definition),
                    )
                })?;
            }
        }
    }
    Ok(())
}

fn test_profiles(
    config: &Config,
    data: &rol_data::Player,
) -> Result<BTreeMap<String, PlayerProfile>, StartError> {
    let error = |message| StartError::TestProfile(format!("--test-profile: {message}"));
    if !config.test_profiles.is_empty() && !config.listen.ip().is_loopback() {
        return Err(error(
            "the test setup requires a loopback listen address".into(),
        ));
    }
    let mut profiles = BTreeMap::new();
    for entry in &config.test_profiles {
        let (name, profile) = entry
            .split_once('=')
            .ok_or_else(|| error(format!("expected name=profile, got {entry:?}")))?;
        let name = PlayerName::new(name)
            .map_err(|_| error(format!("{name:?} is not a valid player name")))?;
        let primary = data
            .profile(profile)
            .ok_or_else(|| error(format!("unknown profile {profile:?} for {name}")))?;
        if profiles
            .insert(
                name.as_str().to_ascii_lowercase(),
                player_profile(data, primary),
            )
            .is_some()
        {
            return Err(error(format!("duplicate player mapping for {name}")));
        }
    }
    Ok(profiles)
}

/// Why the server could not start.
#[derive(Debug)]
pub enum StartError {
    /// The region cannot hold a space (no ground at the spawn point...).
    Space(SpaceError),
    TestProfile(String),
    CombatContent(String),
    /// The runtime or the listener could not be made.
    Io(std::io::Error),
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Space(error) => write!(f, "the region cannot hold the space: {error}"),
            Self::TestProfile(message) | Self::CombatContent(message) => f.write_str(message),
            Self::Io(error) => write!(f, "cannot listen: {error}"),
        }
    }
}

impl std::error::Error for StartError {}

/// Sends console commands to a running server from another thread.
#[derive(Debug, Clone)]
pub struct ConsoleSender {
    inbox: mpsc::Sender<Inbound>,
}

impl ConsoleSender {
    /// Sends `command`, its answer arriving through the receiver; `None` once the server has
    /// stopped.
    pub fn send(&self, command: ConsoleCommand) -> Option<mpsc::Receiver<String>> {
        let (reply, answer) = mpsc::channel();
        self.inbox.send(Inbound::Console { command, reply }).ok()?;
        Some(answer)
    }
}

/// A server taking connections. Dropping it stops it.
pub struct Server {
    local_addr: SocketAddr,
    /// The tick loop's inbox, for the console's commands.
    inbox: mpsc::Sender<Inbound>,
    signal: Arc<TickSignal>,
    traffic: Arc<Traffic>,
    stop: Arc<AtomicBool>,
    tick_thread: Option<JoinHandle<()>>,
    runtime: Option<Runtime>,
}

impl Server {
    /// Starts the space on `region`, the tick loop on `clock`, and listens as `config` says.
    pub fn start(
        config: &Config,
        region: LoadedRegion,
        tables: &rol_data::Tables,
        clock: impl Clock,
    ) -> Result<Self, StartError> {
        let profiles = test_profiles(config, tables.player())?;
        let items = equipment_definitions(tables)?;
        let data_hash = region.data_hash();
        let tables_hash = tables.hash();
        let area = region.area();
        let ticks = |ms: u64| ms / rol_sim::TICK.as_millis() as u64;
        let casting = &tables.player().casting;
        let mut space = Space::new(
            region.cells,
            area,
            config.limits.capacity,
            PlayerFactory::new(
                SPAWN_POINT,
                player_profile(tables.player(), tables.player().strength),
            )
            .with_casting(rol_server::CastingRules {
                maximum_mana: casting.maximum_mana,
                mana_recovery: casting.mana_recovery,
                recovery_ticks: ticks(casting.recovery_ms),
                global_cooldown_ticks: ticks(casting.global_cooldown_ms),
            }),
        )
        .map_err(StartError::Space)?
        .with_progression(progression_rules(tables))
        .with_refinement(tables.refinement().iter().map(|schedule| {
            (
                schedule.id,
                schedule
                    .steps
                    .iter()
                    .map(|step| rol_server::RefinementStep {
                        bonus: rol_server::GradeBonus {
                            attack: step.attack,
                            hit: step.hit,
                        },
                        material: step
                            .material
                            .map(|material| (material.definition, material.quantity)),
                        coins: step.coins,
                        chance: step.chance,
                        downgrade: step.downgrade,
                    })
                    .collect(),
            )
        }))
        .with_skills(tables.skills().iter().map(|skill| {
            use rol_data::SkillEffect as Authored;
            use rol_server::SkillEffect;
            let effect = match skill.effect {
                Authored::GroundDamage {
                    radius,
                    damage,
                    target_cap,
                } => SkillEffect::GroundDamage {
                    radius,
                    damage,
                    target_cap,
                },
                Authored::Heal { health } => SkillEffect::Heal { health },
                Authored::Haste {
                    percent,
                    duration_ms,
                } => SkillEffect::Haste {
                    percent,
                    duration: ticks(duration_ms),
                },
                Authored::Binding {
                    damage,
                    slow_percent,
                    slow_ms,
                    poison_damage,
                    poison_ms,
                    pulse_ms,
                } => SkillEffect::Binding {
                    damage,
                    slow_percent,
                    slow_duration: ticks(slow_ms),
                    poison_damage,
                    poison_duration: ticks(poison_ms),
                    pulse_interval: ticks(pulse_ms),
                },
            };
            rol_server::Skill {
                id: skill.id,
                reach: skill.range,
                cast_ticks: ticks(skill.cast_ms),
                cooldown_ticks: ticks(skill.cooldown_ms),
                mana_cost: skill.mana_cost,
                effect,
            }
        }));
        let supplies: BTreeMap<_, _> = tables
            .supplies()
            .iter()
            .map(|supply| (supply.id, supply_definition(supply)))
            .collect();
        let kinds: BTreeMap<_, _> = tables
            .monsters()
            .iter()
            .map(|kind| {
                let drop = tables
                    .drops()
                    .iter()
                    .find(|drop| drop.id == kind.drop_table)
                    .expect("validated kinds reference an existing drop table");
                let equipment = drop.item.map(|id| items[&id]);
                let factory = MonsterFactory {
                    kind: kind.id,
                    magical_resistance: kind.magical_resistance,
                    combat: combat(
                        &kind.combat,
                        MeleeStats {
                            attack: kind.melee.attack,
                            defence: kind.melee.defence,
                            hit: kind.melee.hit,
                            dodge: kind.melee.dodge,
                            critical_chance: kind.melee.critical_chance,
                            variance: [kind.melee.variance_min, kind.melee.variance_max],
                        },
                    ),
                    walking_speed: kind.walking_speed,
                    chasing_speed: kind.chasing_speed,
                    notice_distance: match kind.temperament {
                        rol_data::Temperament::Retaliating => None,
                        rol_data::Temperament::Aggressive => Some(kind.notice_distance),
                    },
                    leash: kind.leash_distance,
                    respawn_ticks: Some(kind.respawn_ms / rol_sim::TICK.as_millis() as u64),
                    coins: [drop.coins_min, drop.coins_max],
                    experience: kind.experience,
                    equipment,
                    equipment_drop: rol_server::EquipmentDrop {
                        condition: drop.equipment.condition,
                        socket_chance: drop.equipment.socket_chance,
                    },
                    supplies: std::array::from_fn(|index| {
                        let authored = drop.supplies.get(index)?;
                        rol_server::ItemStack::new(
                            supplies[&authored.definition],
                            authored.quantity,
                        )
                    }),
                    center: glam::Vec2::ZERO,
                    radius: kind.leash_distance,
                };
                (kind.id, factory)
            })
            .collect();
        let spawns = tables.spawns().iter().flat_map(|area| {
            area.groups.iter().map(|group| {
                let factory = MonsterFactory {
                    center: glam::Vec2::from_array(area.center),
                    radius: area.radius,
                    ..kinds[&group.kind]
                };
                (factory, group.count)
            })
        });
        space
            .populate_monsters(spawns, config.seed)
            .map_err(StartError::Space)?;
        info!("simulation seed {}", config.seed);
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_io()
            .enable_time()
            .thread_name("rol-network")
            .build()
            .map_err(StartError::Io)?;
        let listener = runtime
            .block_on(TcpListener::bind(config.listen))
            .map_err(StartError::Io)?;
        let local_addr = listener.local_addr().map_err(StartError::Io)?;

        let (inbox, received) = mpsc::channel();
        let traffic = Arc::new(Traffic::default());
        let open = Arc::new(AtomicUsize::new(0));
        let signal = Arc::new(TickSignal::default());
        let now = {
            let clock = clock.clone();
            Arc::new(move || clock.now())
        };
        let shared = Arc::new(Shared {
            limits: config.limits.clone(),
            data_hash,
            tables_hash,
            game_masters: config.game_masters.clone(),
            inbox: inbox.clone(),
            traffic: Arc::clone(&traffic),
            open: Arc::clone(&open),
            signal: Arc::clone(&signal),
            now,
        });
        let stop = Arc::new(AtomicBool::new(false));
        let tick_loop = TickLoop::new(
            space,
            received,
            clock,
            Arc::clone(&traffic),
            Arc::clone(&open),
            Arc::clone(&signal),
            config.area_of_interest,
        )
        .with_monster_kinds(kinds)
        .with_test_profiles(profiles);
        let tick_thread = std::thread::Builder::new()
            .name("rol-tick".into())
            .spawn({
                let stop = Arc::clone(&stop);
                move || tick_loop.run(&stop)
            })
            .map_err(StartError::Io)?;
        runtime.spawn(accept(listener, shared));
        info!(
            "listening on {local_addr} (region hash {data_hash:#x}, tables hash {tables_hash:#x})"
        );
        Ok(Self {
            local_addr,
            inbox,
            signal,
            traffic,
            stop,
            tick_thread: Some(tick_thread),
            runtime: Some(runtime),
        })
    }

    /// Where it listens (the port the system chose, when started on port 0).
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// A game master's command from the console, carried out at the next tick; the lines of
    /// its answer arrive through the receiver.
    pub fn console(&self, command: ConsoleCommand) -> mpsc::Receiver<String> {
        let (reply, answer) = mpsc::channel();
        let _ = self.inbox.send(Inbound::Console { command, reply });
        answer
    }

    /// A sender of console commands for another thread (the standard input's reader).
    pub fn console_sender(&self) -> ConsoleSender {
        ConsoleSender {
            inbox: self.inbox.clone(),
        }
    }

    /// The last tick run.
    pub fn tick(&self) -> u64 {
        self.signal.tick()
    }

    /// (bytes read and passed on, bytes queued to be written) since the server started: a test
    /// compares them with what its clients sent and received to know nothing is in flight.
    pub fn traffic_totals(&self) -> (u64, u64) {
        self.traffic.totals()
    }

    /// Waits until tick `tick` has run, for at most `timeout`: whether it has.
    pub fn wait_for_tick(&self, tick: u64, timeout: std::time::Duration) -> bool {
        self.signal.wait_for(tick, timeout)
    }

    /// Blocks until the tick loop ends.
    pub fn wait(mut self) {
        if let Some(thread) = self.tick_thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.tick_thread.take() {
            let _ = thread.join();
        }
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

/// Takes connections for as long as the server runs, refusing those beyond the cap (D18).
async fn accept(listener: TcpListener, shared: Arc<Shared>) {
    let next = AtomicU64::new(1);
    loop {
        let (stream, peer) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(error) => {
                // for example too many open files: wait a little rather than spin on it
                warn!("cannot accept a connection: {error}");
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                continue;
            }
        };
        let max = shared.limits.max_connections;
        if shared.open.load(Ordering::Relaxed) >= max {
            warn!("refused {peer}: {max} connections already open");
            drop(stream);
            continue;
        }
        let open = Open::count(&shared.open);
        let connection = next.fetch_add(1, Ordering::Relaxed);
        let outbox = Outbox::counted(
            shared.limits.outgoing_queue_bytes,
            Some(Arc::clone(&shared.traffic)),
        );
        let task = tokio::spawn(connection::run(
            stream,
            connection,
            Arc::clone(&outbox),
            Arc::clone(&shared),
            open,
        ));
        outbox.attach(task.abort_handle());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reachable_ammunition_quality_above_the_attack_limit_is_refused() {
        let tables = rol_data::Tables::read_with(rol_sim::TICK, |file| {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/tables");
            if file == "supplies.ron" {
                return std::fs::read_to_string(path.join(file)).map(|source| {
                    source
                        .replace("category: Shell, quality: 1", "category: Shell, quality: 2")
                        .into_bytes()
                });
            }
            std::fs::read(path.join(file))
        })
        .unwrap();
        assert!(
            matches!(equipment_definitions(&tables), Err(StartError::CombatContent(message))
            if message.contains("supplies.ron") && message.contains("hand Some(5)") && message.contains("Attack"))
        );
    }

    #[test]
    fn unsupported_effective_equipment_reports_the_source_profile_and_item() {
        let tables = rol_data::Tables::read_with(rol_sim::TICK, |file| {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/tables");
            let bytes = std::fs::read(path.join(file))?;
            if file == "player.ron" {
                let player = String::from_utf8(bytes).expect("fixture uses UTF-8");
                Ok(player.replace("strength: 12", "strength: 22").into_bytes())
            } else {
                Ok(bytes)
            }
        })
        .unwrap();
        assert!(matches!(
            equipment_definitions(&tables),
            Err(StartError::CombatContent(message)) if message == "items.ron: strength, item 1: Attack"
        ));
    }

    #[test]
    fn reachable_out_of_bounds_passive_effect_reports_its_row() {
        let tables = rol_data::Tables::read_with(rol_sim::TICK, |file| {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/tables");
            if file == "passives.ron" {
                std::fs::read_to_string(path.join(file)).map(|source| {
                    source
                        .replace("FlatAttack(4)", "FlatAttack(40)")
                        .into_bytes()
                })
            } else {
                std::fs::read(path.join(file))
            }
        })
        .unwrap();
        assert!(
            matches!(equipment_definitions(&tables), Err(StartError::CombatContent(message))
            if message.contains("passives.ron: ranks [(3, 2)].effect") && message.contains("Attack"))
        );
    }
}
