//! The client online (milestone 13, D6 (a)): the connection's link, every player as a mirror,
//! the own one included, the client's clock, and the wiring between them. The boundary of the
//! client: the server's messages become mirrors' walks here, and clicks become messages.
//!
//! Its frame, inside the session's: in the **input** phase ([`Online::receive`]), what arrived is
//! drained from the link (never waiting) and applied: walks to the mirrors and the own
//! prediction, pongs to the clock; in the **update** ([`Online::update`]), the own prediction is
//! reconciled with the server's word (milestone 14, D4), the clock moves towards the server's
//! (D3), a ping goes when one is due, the click of the tick is applied **at once** to the own
//! prediction and sent as `WalkTo` tagged with the tick it applies at, the prediction steps up to
//! the clock plus the lead, and the mirrors are placed at the clock minus their delay (D1 (ii)):
//! the own character in the future, the others in the past. A lost connection is logged and
//! shown; the world stays drawn and the characters stand still (no reconnection before
//! milestone 30).

mod degree;

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use glam::{Vec2, Vec3};
use rol_sim::{ServerClock, Tick, Walk, check_goal};
use rol_world::Ground;

use super::click::InventoryClick;
use crate::debug::stats::NetworkOverlay;
use crate::net::{
    ClientMessage, CommandOutcome, GameMasterOrder, Link, NetEvent, Position, ServerMessage,
    Traffic, WalkState, Welcomed,
};
use crate::render::{MeshInstance, TerrainRing};
use crate::scene::animated_actors::{ActorVisualInput, Look, MotionEvent, VisualTime};
use crate::scene::effects::{CastTimeline, CastVisual};
use crate::scene::lod::Frustum;
use crate::scene::predicted::PredictedCharacter;
use crate::scene::projectiles::{ProjectileCounts, ProjectileVisual, Projectiles};
use crate::scene::{
    COIN_PICK_HEIGHT, COIN_PICK_RADIUS, actor_hit,
    character::{CHARACTER_HEIGHT, CHARACTER_RADIUS},
    coin_instance, corpse_instance,
};
use crate::scene::{Mirrors, MonsterLook};
use crate::ui::{Catalogs, Language, PlayerStatus, Target};
use rol_protocol::{
    Action, ActorKind, AmmoCategory, BagEntry, BagEntryIdentity, CastOutcome, CommandRefusal,
    EffectKind, EffectState, InventoryState, MeleeOutcome, Point, ProjectileEnd, ProjectileLaunch,
    ProjectileResult, SkillState,
};

fn vec3(position: Position) -> Vec3 {
    Vec3::new(position.x, position.y, position.z)
}

fn release_presentation(shot: ProjectileLaunch) -> rol_protocol::MeleePresentation {
    rol_protocol::MeleePresentation {
        visual: Some(shot.visual),
        interval_ticks: shot.interval_ticks,
    }
}

/// A walk as the protocol tells it, as `rol-sim` follows it.
pub fn walk_of(walk: WalkState) -> Walk {
    Walk {
        start: Tick::new(walk.tick),
        from: vec3(walk.from),
        move_goal: walk.goal.map(|goal| Vec2::new(goal.x, goal.z)),
        speed: walk.speed,
    }
}

/// The connection's state, as the overlay shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionState {
    Connected,
    Lost(String),
}

/// How often the overlay's bytes per second are measured.
const RATE_WINDOW: Duration = Duration::from_secs(1);
/// How often a ping goes once the clock has settled: twice a second (D3).
pub const PING_INTERVAL: Duration = Duration::from_millis(500);
/// The first pings go faster, so the clock settles within half a second of the welcome.
const FIRST_PING_INTERVAL: Duration = Duration::from_millis(100);
const FIRST_PINGS: u32 = 5;
/// Pings older than this are forgotten unanswered.
const MAX_PINGS_WAITING: usize = 32;

struct MonsterVisual {
    look: MonsterLook,
    name: String,
}

#[derive(Clone, Copy)]
enum Intent {
    Walk(Vec2),
    Action { request: u64, action: Action },
}

enum FightEvent {
    Approach(bool),
    ProjectileRelease(ProjectileLaunch),
    ProjectileEnd(ProjectileEnd),
    Strike {
        attacker: u64,
        defender: u64,
        outcome: rol_protocol::MeleeOutcome,
        anchor: Option<Vec3>,
        melee: Option<rol_protocol::MeleePresentation>,
    },
    Heal {
        target: u64,
        caster: u64,
        applied: u32,
        health: u32,
    },
    Effect {
        actor: u64,
        effect: EffectState,
        active: bool,
    },
    Death {
        actor: u64,
        position: Vec3,
    },
    RestoreHealth {
        actor: u64,
        health: u32,
        maximum: Option<u32>,
    },
    Respawn {
        player: u64,
        position: Vec3,
        health: u32,
    },
    DropAppeared {
        id: u64,
        position: Vec3,
        equipment: Option<u16>,
        stack: Option<(u16, u16)>,
    },
    Equipment {
        actor: u64,
        visual: Option<u16>,
    },
    DropDisappeared(u64),
    MoneyChanged(u64),
}

struct SkillDisplay {
    name: String,
    target: SkillTarget,
    cooldown_ticks: u64,
}

struct SupplyDisplay {
    kind: rol_data::SupplyKind,
    details: String,
}

#[derive(Clone, Copy)]
enum SkillTarget {
    Ground(f32),
    SelfTarget,
    Selected,
    SelfOrSelected,
}

struct ClassDisplay {
    name: String,
    promotion: String,
}

struct Feedback {
    actor: u64,
    outcome: crate::ui::CombatFeedback,
    shown_at: Duration,
    anchor: Vec3,
}

/// The client online.
pub struct Online {
    link: Box<dyn Link>,
    /// The server's address, as the overlay shows it.
    server: Arc<str>,
    pub mirrors: Mirrors,
    actors: BTreeMap<u64, (ActorKind, u32, u32)>,
    appearance_ticks: BTreeMap<u64, u64>,
    monster_visuals: BTreeMap<u16, MonsterVisual>,
    drops: BTreeMap<u64, Vec3>,
    equipment_drops: BTreeMap<u64, u16>,
    stack_drops: BTreeMap<u64, String>,
    equipment: BTreeMap<u64, u16>,
    inventory: InventoryState,
    character_labels: Option<crate::ui::CharacterLabels>,
    classes: BTreeMap<u16, ClassDisplay>,
    progression_notices: VecDeque<(String, Duration)>,
    progression_request: Option<u64>,
    progression_refusal: Option<(CommandRefusal, Duration)>,
    skill_book: Option<crate::ui::SkillBook>,
    passive_request: Option<u64>,
    passive_feedback: Option<(CommandOutcome, Duration)>,
    hand_stats: String,
    item_names: BTreeMap<u16, String>,
    item_icons: BTreeMap<u16, u16>,
    supplies: BTreeMap<u16, SupplyDisplay>,
    ammo_for_weapon: BTreeMap<u16, AmmoCategory>,
    discard: Option<Action>,
    degree: degree::DegreePanel,
    loot_names: BTreeMap<u16, String>,
    skills: BTreeMap<u16, SkillDisplay>,
    timeline: CastTimeline,
    pending_cast: Option<(u64, u16)>,
    skill_state: SkillState,
    timed_effects: BTreeMap<(u64, EffectKind), EffectState>,
    cast_cancelled: Option<Duration>,
    refusal: Option<(CommandRefusal, Duration)>,
    skill_labels: Option<crate::ui::SkillLabels>,
    loot_label: String,
    health_label: String,
    miss_label: String,
    critical_label: String,
    respawn_label: String,
    coins_label: String,
    money: String,
    selected: Option<u64>,
    /// The own character, predicted (D4).
    own: PredictedCharacter,
    /// The server's word about the own character changed: reconcile at the next update.
    heard: bool,
    state: ConnectionState,
    /// Why the connection was lost, as the overlay shows it.
    lost: Option<Arc<str>>,
    /// What arrived this frame, in memory reused between frames.
    events: Vec<NetEvent>,
    /// The client's own time since it went online: the frames' times added up.
    local: Duration,
    /// The client's estimate of the server's clock (D3).
    clock: ServerClock,
    /// Pings waiting for their pong: (id, when sent).
    pings: VecDeque<(u32, Duration)>,
    next_ping: u32,
    last_ping: Option<Duration>,
    /// Explicit actions retain their order around the surviving walk of each tick.
    intents: VecDeque<Intent>,
    next_request: u64,
    following: bool,
    /// The latest server state, which can arrive before its visual effect is due.
    server_approach: bool,
    /// An attack or pickup the server has yet to acknowledge.
    pending_approach: Option<u64>,
    fight_events: VecDeque<(u64, FightEvent)>,
    feedback: Vec<Feedback>,
    motion_events: Vec<MotionEvent>,
    projectiles: Projectiles,
    projectile_visuals: BTreeMap<u16, ProjectileVisual>,
    projectile_impacts: Vec<ProjectileEnd>,
    own_vitality_tick: f64,
    /// The last click sent: its tag and its goal, marked on the ground until the own player
    /// stops or the server refuses it.
    requested: Option<(u64, Vec2)>,
    /// The radius of the area of interest, from the welcome (D2): `I` draws it.
    area_of_interest: f32,
    /// The bytes per second of the last window, and the window under way.
    rates: (f64, f64),
    window: (Duration, Traffic),
}

impl Online {
    /// Online from a welcome: every player in view becomes a mirror, and the clock starts at the
    /// welcome's tick.
    pub fn new(link: Box<dyn Link>, server: String, welcomed: &Welcomed) -> Self {
        let clock = ServerClock::new(Duration::ZERO, welcomed.tick);
        let own_walk = walk_of(
            welcomed
                .actors
                .iter()
                .find(|present| present.id == welcomed.player)
                .expect("the welcome includes the own player")
                .walk,
        );
        let mut mirrors = Mirrors::welcome(
            welcomed.player,
            welcomed.tick as f64 - clock.mirror_delay(),
            welcomed
                .actors
                .iter()
                .map(|present| (present.id, walk_of(present.walk))),
        );
        for actor in &welcomed.actors {
            mirrors.initial_facing(actor.id, Vec2::from_array(actor.facing));
        }
        log::info!(
            "online at {server} as player {}, tick {}, {} actor(s) in view",
            welcomed.player,
            welcomed.tick,
            welcomed.actors.len()
        );
        Self {
            link,
            server: server.into(),
            mirrors,
            actors: welcomed
                .actors
                .iter()
                .map(|actor| {
                    (
                        actor.id,
                        (actor.what.clone(), actor.health, actor.maximum_health),
                    )
                })
                .collect(),
            appearance_ticks: BTreeMap::new(),
            monster_visuals: BTreeMap::new(),
            drops: BTreeMap::new(),
            equipment_drops: BTreeMap::new(),
            stack_drops: BTreeMap::new(),
            equipment: welcomed
                .actors
                .iter()
                .filter_map(|actor| actor.equipment.map(|visual| (actor.id, visual)))
                .collect(),
            inventory: InventoryState::default(),
            character_labels: None,
            classes: BTreeMap::new(),
            progression_notices: VecDeque::new(),
            progression_request: None,
            progression_refusal: None,
            skill_book: None,
            passive_request: None,
            passive_feedback: None,
            hand_stats: String::new(),
            item_names: BTreeMap::new(),
            item_icons: BTreeMap::new(),
            supplies: BTreeMap::new(),
            ammo_for_weapon: BTreeMap::new(),
            discard: None,
            degree: degree::DegreePanel::default(),
            loot_names: BTreeMap::new(),
            skills: BTreeMap::new(),
            timeline: CastTimeline::default(),
            pending_cast: None,
            skill_state: SkillState::default(),
            timed_effects: BTreeMap::new(),
            cast_cancelled: None,
            refusal: None,
            skill_labels: None,
            loot_label: String::new(),
            health_label: String::new(),
            miss_label: String::new(),
            critical_label: String::new(),
            respawn_label: String::new(),
            coins_label: String::new(),
            money: String::from("0"),
            selected: None,
            own: PredictedCharacter::new(own_walk),
            heard: false,
            state: ConnectionState::Connected,
            lost: None,
            events: Vec::new(),
            local: Duration::ZERO,
            clock,
            pings: VecDeque::new(),
            next_ping: 0,
            last_ping: None,
            intents: VecDeque::new(),
            next_request: 1,
            following: false,
            server_approach: false,
            pending_approach: None,
            fight_events: VecDeque::new(),
            feedback: Vec::new(),
            motion_events: Vec::new(),
            projectiles: Projectiles::default(),
            projectile_visuals: BTreeMap::new(),
            projectile_impacts: Vec::new(),
            own_vitality_tick: welcomed.tick as f64,
            requested: None,
            area_of_interest: welcomed.area_of_interest,
            rates: (0.0, 0.0),
            window: (Duration::ZERO, Traffic::default()),
        }
    }

    pub fn set_combat_presentation(
        &mut self,
        tables: &rol_data::Tables,
        catalogs: &Catalogs,
        language: Language,
    ) -> Result<(), String> {
        self.loot_label = catalogs.text(language, "loot-coins", &[])?;
        self.health_label = catalogs.text(language, "hud-health", &[])?;
        self.miss_label = catalogs.text(language, "hud-miss", &[])?;
        self.critical_label = catalogs.text(language, "hud-critical", &[])?;
        self.respawn_label = catalogs.text(language, "hud-respawning", &[])?;
        self.coins_label = catalogs.text(language, "hud-coins", &[])?;
        let labels = crate::ui::SkillLabels::read(catalogs, language)?;
        self.hand_stats = labels.hand_stats(self.inventory.hand);
        self.skill_labels = Some(labels);
        self.character_labels = Some(crate::ui::CharacterLabels::read(catalogs, language)?);
        self.skill_book = Some(crate::ui::SkillBook::read(tables, catalogs, language)?);
        let level = catalogs.text(language, "character-level-short", &[])?;
        self.classes = tables
            .progression()
            .classes
            .iter()
            .map(|class| {
                let name = catalogs.text(language, &class.name, &[])?;
                let promotion = format!("{name} {level}{}", class.minimum_level);
                Ok::<_, String>((class.id, ClassDisplay { name, promotion }))
            })
            .collect::<Result<_, _>>()?;
        self.degree.load(tables);
        for item in tables.items() {
            let name = catalogs.text(language, &item.name, &[])?;
            self.loot_names.insert(item.visual_id, name.clone());
            self.item_names.insert(item.id, name);
            self.item_icons.insert(item.id, item.visual_id);
            if let Some(category) = item.weapon.ammunition {
                let category = match category {
                    rol_data::AmmoCategory::Arrow => AmmoCategory::Arrow,
                    rol_data::AmmoCategory::Shell => AmmoCategory::Shell,
                };
                self.ammo_for_weapon.insert(item.id, category);
            }
            let projectile = match item.weapon.family {
                rol_data::WeaponFamily::Bow => Some(ProjectileVisual::Arrow),
                rol_data::WeaponFamily::Crossbow => Some(ProjectileVisual::Bolt),
                rol_data::WeaponFamily::Launcher => Some(ProjectileVisual::Stone),
                rol_data::WeaponFamily::Waystaff | rol_data::WeaponFamily::LightBlade => None,
            };
            if let Some(look) = projectile
                && self
                    .projectile_visuals
                    .insert(item.visual_id, look)
                    .is_some_and(|known| known != look)
            {
                return Err(format!(
                    "items.ron: conflicting projectile looks for visual {}",
                    item.visual_id
                ));
            }
        }
        let text = |key| catalogs.text(language, key, &[]);
        let resource_label = |resource| {
            text(match resource {
                rol_data::Resource::Health => "hud-health",
                rol_data::Resource::Mana => "hud-mana",
            })
        };
        let seconds = |milliseconds: u64| milliseconds as f64 / 1000.0;
        for supply in tables.supplies() {
            use rol_data::{ItemCooldown, RecoveryEffect, SupplyKind};
            self.item_names.insert(supply.id, text(&supply.name)?);
            let details = match supply.kind {
                SupplyKind::Material => String::new(),
                SupplyKind::Gem { hit, .. } => format!("+{hit} {}", text("equipment-hit-short")?),
                SupplyKind::Ammunition { quality, .. } => {
                    format!("{} {quality}", text("inventory-quality")?)
                }
                SupplyKind::Consumable {
                    effect,
                    cooldown,
                    minimum_level,
                } => {
                    let mut detail = match effect {
                        RecoveryEffect::Restore { resource, amount } => {
                            format!("+{amount} {}", resource_label(resource)?)
                        }
                        RecoveryEffect::Recover {
                            resource,
                            amount,
                            interval_ms,
                            duration_ms,
                        } => format!(
                            "+{amount} {} / {}s, {}s",
                            resource_label(resource)?,
                            seconds(interval_ms),
                            seconds(duration_ms)
                        ),
                        RecoveryEffect::Haste {
                            percent,
                            duration_ms,
                        } => format!(
                            "+{percent}% {} {}s",
                            text("inventory-speed-effect")?,
                            seconds(duration_ms)
                        ),
                    };
                    use std::fmt::Write as _;
                    if minimum_level > 0 {
                        let _ = write!(detail, " {}{minimum_level}", text("inventory-level")?);
                    }
                    match cooldown {
                        ItemCooldown::None => {}
                        ItemCooldown::Group { duration_ms, .. } => {
                            let _ = write!(
                                detail,
                                " {} {}s",
                                text("inventory-shared-item-cooldown")?,
                                seconds(duration_ms)
                            );
                        }
                        ItemCooldown::Individual { duration_ms } => {
                            let _ = write!(
                                detail,
                                " {} {}s",
                                text("inventory-individual-item-cooldown")?,
                                seconds(duration_ms)
                            );
                        }
                    }
                    detail
                }
            };
            self.supplies.insert(
                supply.id,
                SupplyDisplay {
                    kind: supply.kind,
                    details,
                },
            );
        }
        for skill in tables.skills() {
            self.skills.insert(
                skill.id,
                SkillDisplay {
                    name: catalogs.text(language, &skill.name, &[])?,
                    target: match skill.effect {
                        rol_data::SkillEffect::GroundDamage { radius, .. } => {
                            SkillTarget::Ground(radius)
                        }
                        rol_data::SkillEffect::Heal { .. } => SkillTarget::SelfOrSelected,
                        rol_data::SkillEffect::Haste { .. } => SkillTarget::SelfTarget,
                        rol_data::SkillEffect::Binding { .. } => SkillTarget::Selected,
                    },
                    cooldown_ticks: skill.cooldown_ms / rol_sim::TICK.as_millis() as u64,
                },
            );
        }
        for kind in tables.monsters() {
            let name = catalogs.text(language, &kind.name, &[])?;
            let look = MonsterLook::new(kind.visual_id, kind.combat.radius).ok_or_else(|| {
                format!(
                    "unknown monster visual {} for kind {}",
                    kind.visual_id, kind.id
                )
            })?;
            self.monster_visuals
                .insert(kind.id, MonsterVisual { look, name });
        }
        Ok(())
    }

    pub fn pointed_entity(&self, eye: Vec3, ray: Vec3, ground_distance: f32) -> Option<u64> {
        self.mirrors
            .iter()
            .filter(|&(id, _)| id != self.own_id())
            .filter_map(|(id, mirror)| {
                let (radius, height) = self.actor_shape(id)?;
                let distance = actor_hit(eye, ray, mirror.drawn(), radius, height)?;
                Some((id, distance))
            })
            .chain(self.drops.iter().filter_map(|(&id, &at)| {
                let (radius, height) = if self.equipment_drops.contains_key(&id) {
                    (0.45, 0.95)
                } else {
                    (COIN_PICK_RADIUS, COIN_PICK_HEIGHT)
                };
                actor_hit(eye, ray, at, radius, height).map(|distance| (id, distance))
            }))
            .filter(|&(_, distance)| distance <= ground_distance)
            .min_by(|(left, distance), (right, other)| {
                distance.total_cmp(other).then(left.cmp(right))
            })
            .map(|(id, _)| id)
    }

    fn actor_shape(&self, id: u64) -> Option<(f32, f32)> {
        let (kind, health, _) = self.actors.get(&id)?;
        let (radius, height) = match kind {
            ActorKind::Player { .. } => (CHARACTER_RADIUS, CHARACTER_HEIGHT),
            ActorKind::Monster { kind } => self.monster_visuals.get(kind)?.look.shape(),
        };
        Some((radius, if *health == 0 { height * 0.08 } else { height }))
    }

    pub fn select(&mut self, actor: Option<u64>) {
        self.selected =
            actor.filter(|id| self.actors.contains_key(id) || self.drops.contains_key(id));
    }

    pub fn click_entity(&mut self, id: u64) {
        if self.state != ConnectionState::Connected || self.own_health() == 0 {
            return;
        }
        if self.selected == Some(id) {
            if matches!(
                self.actors.get(&id),
                Some((ActorKind::Monster { .. }, _, _))
            ) {
                self.queue_action(Action::Attack { target: id });
            } else if self.drops.contains_key(&id) {
                self.queue_action(Action::PickUp { drop: id });
            }
        } else {
            self.select(Some(id));
            if self.server_approach
                || self.pending_approach.is_some()
                || self.intents.iter().any(|intent| {
                    matches!(
                        intent,
                        Intent::Action {
                            action: Action::Attack { .. } | Action::PickUp { .. },
                            ..
                        }
                    )
                })
            {
                self.queue_action(Action::CancelApproach);
            }
        }
    }

    pub fn selected_ring(&self) -> Option<TerrainRing> {
        let id = self.selected?;
        let (at, radius) = if let Some(&at) = self.drops.get(&id) {
            (at, COIN_PICK_RADIUS)
        } else {
            (self.mirrors.get(id)?.drawn(), self.actor_shape(id)?.0)
        };
        Some(TerrainRing {
            center: Vec2::new(at.x, at.z),
            radius,
            half_width: 0.045,
        })
    }

    pub fn selected_target(&self) -> Option<Target<'_>> {
        let id = self.selected?;
        if self.drops.contains_key(&id) {
            return Some(Target {
                name: self
                    .equipment_drops
                    .get(&id)
                    .and_then(|visual| self.loot_names.get(visual))
                    .or_else(|| self.stack_drops.get(&id))
                    .map_or(self.loot_label.as_str(), String::as_str),
                health: 0,
                maximum: 0,
            });
        }
        let (what, health, maximum) = self.actors.get(&id)?;
        let name = match what {
            ActorKind::Player { name } => name.as_str(),
            ActorKind::Monster { kind } => self.monster_visuals.get(kind)?.name.as_str(),
        };
        Some(Target {
            name,
            health: *health,
            maximum: *maximum,
        })
    }

    fn own_health(&self) -> u32 {
        self.actors
            .get(&self.own_id())
            .map_or(0, |(_, health, _)| *health)
    }

    pub fn player_status(&self) -> PlayerStatus<'_> {
        let health = self.own_health();
        PlayerStatus {
            vitality: Target {
                name: if health == 0 {
                    &self.respawn_label
                } else {
                    &self.health_label
                },
                health,
                maximum: self
                    .actors
                    .get(&self.own_id())
                    .map_or(0, |(_, _, maximum)| *maximum),
            },
            coins_label: &self.coins_label,
            coins: &self.money,
        }
    }

    #[cfg(test)]
    pub fn state(&self) -> &ConnectionState {
        &self.state
    }

    /// The input phase: `frame_time` passed since the last frame, and what arrived since is
    /// applied.
    pub fn receive(&mut self, frame_time: Duration) {
        self.local += frame_time;
        let mut events = std::mem::take(&mut self.events);
        self.link.receive(&mut events);
        for event in events.drain(..) {
            match event {
                NetEvent::Message(message) => self.apply(message),
                NetEvent::Lost(reason) => {
                    if self.state == ConnectionState::Connected {
                        log::error!("the connection to {} is lost: {reason}", self.server);
                        self.lose(reason);
                    }
                }
            }
        }
        self.events = events;
    }

    fn lose(&mut self, reason: String) {
        self.lost = Some(reason.as_str().into());
        self.state = ConnectionState::Lost(reason);
        self.requested = None;
        self.discard_intents();
        self.projectiles = Projectiles::default();
    }

    fn apply(&mut self, message: ServerMessage) {
        match message {
            ServerMessage::ActorWalked { id, walk } => {
                let walk = walk_of(walk);
                if id == self.own_id() {
                    self.own.server_walk(walk);
                    self.heard = true;
                }
                self.mirrors.walked(id, walk);
            }
            ServerMessage::ActorAppeared(present) => {
                log::info!("actor {} came into view: {:?}", present.id, present.what);
                self.appearance_ticks.insert(present.id, present.walk.tick);
                self.actors.insert(
                    present.id,
                    (present.what, present.health, present.maximum_health),
                );
                self.set_equipment(present.id, present.equipment);
                self.mirrors.appeared(present.id, walk_of(present.walk));
                self.mirrors
                    .initial_facing(present.id, Vec2::from_array(present.facing));
                self.motion_events.push(MotionEvent::Reset(present.id));
            }
            ServerMessage::ActorTurned { id, facing, tick } => {
                self.mirrors.turned(id, tick, Vec2::from_array(facing));
            }
            ServerMessage::ActorDisappeared { id } => {
                log::info!("actor {id} went out of view");
                if let Some(anchor) = self.damage_anchor(id) {
                    for number in self.feedback.iter_mut().filter(|number| number.actor == id) {
                        number.anchor = anchor;
                    }
                }
                self.mirrors.disappeared(id);
                self.actors.remove(&id);
                self.timed_effects.retain(|(actor, _), _| *actor != id);
                self.appearance_ticks.remove(&id);
                self.equipment.remove(&id);
                if self.selected == Some(id) {
                    self.select(None);
                }
            }
            ServerMessage::PlayerTeleported { id, position, tick } => {
                self.mirrors.teleported(id, vec3(position), tick);
                if id == self.own_id() {
                    // never predicted: the prediction restarts where the server put it, and the
                    // commands tagged after it are replayed on it at the next update
                    self.own.teleported(vec3(position), tick);
                    self.motion_events.push(MotionEvent::Reset(id));
                    self.heard = true;
                    self.requested = None;
                }
            }
            ServerMessage::Acknowledged { tagged, outcome } => {
                if let CommandOutcome::Refused(refusal) = outcome {
                    log::info!("the command of tick {tagged} was refused: {refusal:?}");
                }
                self.own.acknowledged(tagged);
                self.heard = true;
            }
            ServerMessage::ActionResult { request, outcome } => {
                if self.equipment_feedback(request, outcome) {
                    return;
                }
                if self.passive_request == Some(request) {
                    self.passive_request = None;
                    self.passive_feedback = Some((outcome, self.local));
                    return;
                }
                if self.progression_request == Some(request) {
                    self.progression_request = None;
                    if let CommandOutcome::Refused(reason) = outcome {
                        self.progression_refusal = Some((reason, self.local));
                    }
                    return;
                }
                if self.pending_approach == Some(request) {
                    self.pending_approach = None;
                }
                if self
                    .pending_cast
                    .is_some_and(|(pending, _)| pending == request)
                {
                    self.pending_cast = None;
                }
                if let CommandOutcome::Refused(reason) = outcome {
                    self.refusal = Some((reason, self.local));
                }
            }
            ServerMessage::CastCue { cast, phase, tick } => {
                self.timeline.receive(cast, phase, tick)
            }
            ServerMessage::SkillState(state) => self.skill_state = state,
            ServerMessage::CastFinished {
                request, outcome, ..
            } => {
                if self
                    .pending_cast
                    .is_some_and(|(pending, _)| pending == request)
                {
                    self.pending_cast = None;
                }
                match outcome {
                    CastOutcome::Completed => {}
                    CastOutcome::Cancelled => self.cast_cancelled = Some(self.local),
                    CastOutcome::Failed(reason) => self.refusal = Some((reason, self.local)),
                }
            }
            ServerMessage::SkillHit {
                caster,
                defender,
                damage,
                health,
                tick,
                ..
            }
            | ServerMessage::PoisonPulse {
                source: caster,
                target: defender,
                damage,
                health,
                tick,
            } => {
                self.queue_fight(
                    tick,
                    FightEvent::Strike {
                        attacker: caster,
                        defender,
                        outcome: rol_protocol::MeleeOutcome::Hit { damage, health },
                        melee: None,
                        anchor: self
                            .damage_anchor(defender)
                            .or_else(|| self.damage_anchor(caster)),
                    },
                );
            }
            ServerMessage::SkillHeal {
                caster,
                target,
                applied,
                health,
                tick,
                ..
            } => {
                self.queue_fight(
                    tick,
                    FightEvent::Heal {
                        caster,
                        target,
                        applied,
                        health,
                    },
                );
            }
            ServerMessage::EffectChanged {
                actor,
                effect,
                active,
                tick,
            } => {
                self.queue_fight(
                    tick,
                    FightEvent::Effect {
                        actor,
                        effect,
                        active,
                    },
                );
            }
            ServerMessage::Inventory(inventory) => {
                if inventory.revision >= self.inventory.revision {
                    if let Some(labels) = &self.skill_labels {
                        self.hand_stats = labels.hand_stats(inventory.hand);
                    }
                    if let Some(wallet) = inventory.wallet {
                        self.fight_events
                            .retain(|(_, event)| !matches!(event, FightEvent::MoneyChanged(_)));
                        self.money = wallet.to_string();
                    }
                    self.inventory = *inventory;
                    self.refresh_degree();
                }
            }
            ServerMessage::EquipmentWorn { revision, wear } => {
                if self.inventory.equipment_worn(revision, wear) {
                    self.refresh_degree();
                }
            }
            ServerMessage::AmmunitionSpent {
                revision,
                category,
                quantity,
                attack,
                wear,
            } => {
                if self
                    .inventory
                    .ammunition_spent(revision, category, quantity, attack, wear)
                {
                    if let Some(labels) = &self.skill_labels {
                        self.hand_stats = labels.hand_stats(self.inventory.hand);
                    }
                    self.refresh_degree();
                }
            }
            ServerMessage::RangedAttackEmpty { .. } => {
                self.refusal = Some((CommandRefusal::NoAmmunition, self.local));
            }
            ServerMessage::ProgressionCue { level, class, .. } => {
                if let Some(labels) = &self.character_labels {
                    let notice = level
                        .map(|level| format!("{} {level}", labels.level_gained))
                        .or_else(|| {
                            class
                                .and_then(|class| self.classes.get(&class))
                                .map(|class| format!("{} {}", labels.promoted, class.name))
                        });
                    if let Some(notice) = notice {
                        let start = self
                            .progression_notices
                            .back()
                            .map_or(self.local, |(_, start)| {
                                (*start + Duration::from_secs(2)).max(self.local)
                            });
                        self.progression_notices.push_back((notice, start));
                    }
                }
            }
            ServerMessage::VitalityChanged {
                actor,
                health,
                maximum_health,
                tick,
            } => {
                self.queue_fight(
                    tick,
                    FightEvent::RestoreHealth {
                        actor,
                        health,
                        maximum: Some(maximum_health),
                    },
                );
            }
            ServerMessage::EquipmentChanged {
                actor,
                visual,
                tick,
            } => {
                self.queue_fight(tick, FightEvent::Equipment { actor, visual });
            }
            ServerMessage::ApproachChanged { active, tick } => {
                self.server_approach = active;
                self.queue_fight(tick, FightEvent::Approach(active));
            }
            ServerMessage::Strike {
                attacker,
                defender,
                outcome,
                presentation,
                tick,
            } => {
                self.motion_events.push(MotionEvent::Swing {
                    attacker,
                    defender,
                    tick,
                    presentation,
                });
                self.queue_fight(
                    tick,
                    FightEvent::Strike {
                        attacker,
                        defender,
                        outcome,
                        melee: Some(presentation),
                        anchor: self
                            .damage_anchor(defender)
                            .or_else(|| self.damage_anchor(attacker)),
                    },
                );
            }
            ServerMessage::ProjectileLaunched(shot) => {
                if let Some(&look) = self.projectile_visuals.get(&shot.visual)
                    && self.projectiles.launch(shot, look)
                {
                    if shot.attacker == self.own_id()
                        && self.refusal.is_some_and(|(reason, _)| {
                            matches!(
                                reason,
                                CommandRefusal::RangedTerrainBlocked | CommandRefusal::NoAmmunition
                            )
                        })
                    {
                        self.refusal = None;
                    }
                    self.motion_events.push(MotionEvent::Swing {
                        attacker: shot.attacker,
                        defender: shot.defender,
                        tick: shot.release,
                        presentation: release_presentation(shot),
                    });
                    self.queue_fight(shot.release, FightEvent::ProjectileRelease(shot));
                }
            }
            ServerMessage::ProjectileEnded(shot) => {
                self.projectiles.aim_at_block(shot);
                self.queue_fight(shot.tick, FightEvent::ProjectileEnd(shot));
            }
            ServerMessage::RangedAttackBlocked { .. } => {
                self.refusal = Some((CommandRefusal::RangedTerrainBlocked, self.local));
            }
            ServerMessage::Death {
                actor,
                position,
                tick,
            } => {
                self.queue_fight(
                    tick,
                    FightEvent::Death {
                        actor,
                        position: vec3(position),
                    },
                );
            }
            ServerMessage::HealthRestored {
                actor,
                health,
                tick,
            } => {
                self.queue_fight(
                    tick,
                    FightEvent::RestoreHealth {
                        actor,
                        health,
                        maximum: None,
                    },
                );
            }
            ServerMessage::PlayerRespawned {
                player,
                position,
                health,
                tick,
            } => {
                let position = vec3(position);
                if self
                    .appearance_ticks
                    .get(&player)
                    .is_none_or(|&start| tick >= start)
                {
                    self.mirrors.teleported(player, position, tick);
                }
                self.queue_fight(
                    tick,
                    FightEvent::Respawn {
                        player,
                        position,
                        health,
                    },
                );
            }
            ServerMessage::DropAppeared {
                id,
                position,
                tick,
                equipment,
            } => {
                self.queue_fight(
                    tick,
                    FightEvent::DropAppeared {
                        id,
                        position: vec3(position),
                        equipment,
                        stack: None,
                    },
                );
            }
            ServerMessage::StackAppeared {
                id,
                position,
                tick,
                definition,
                quantity,
            } => {
                self.queue_fight(
                    tick,
                    FightEvent::DropAppeared {
                        id,
                        position: vec3(position),
                        equipment: None,
                        stack: Some((definition, quantity)),
                    },
                );
            }
            ServerMessage::DropDisappeared { id, tick } => {
                self.queue_fight(tick, FightEvent::DropDisappeared(id));
            }
            ServerMessage::MoneyChanged { money, tick } => {
                self.queue_fight(tick, FightEvent::MoneyChanged(money));
            }
            ServerMessage::Pong {
                id,
                tick,
                into_tick,
            } => {
                if let Some(index) = self.pings.iter().position(|&(sent, _)| sent == id) {
                    let (_, sent) = self.pings[index];
                    self.pings.drain(..=index);
                    let into = Duration::from_micros(u64::from(into_tick));
                    self.clock.pong(sent, self.local, tick, into);
                }
            }
            ServerMessage::Disconnected { reason } => {
                log::error!("the server disconnected this client: {reason:?}");
                self.lose(format!("disconnected: {reason:?}"));
            }
            ServerMessage::Welcome { .. } | ServerMessage::Rejected { .. } => {
                log::warn!("a second welcome or a refusal while playing, ignored");
            }
        }
    }

    fn queue_fight(&mut self, tick: u64, event: FightEvent) {
        let index = self
            .fight_events
            .partition_point(|(queued, _)| *queued <= tick);
        self.fight_events.insert(index, (tick, event));
    }

    fn show_fight_through(&mut self, drawn: f64, predicted: f64) {
        let own = self.own_id();
        self.projectiles.advance(drawn);
        let mut index = 0;
        let mut waiting_for_vitality = false;
        while let Some((tick, event)) = self.fight_events.get(index) {
            let own_vitality = match event {
                FightEvent::Strike { defender, .. } => *defender == own,
                FightEvent::Death { actor, .. } | FightEvent::RestoreHealth { actor, .. } => {
                    *actor == own
                }
                FightEvent::Respawn { player, .. } => *player == own,
                FightEvent::Heal { target, .. } => *target == own,
                _ => false,
            };
            let subject_time = if (own_vitality
                || matches!(event, FightEvent::Effect { actor, .. } if *actor == own))
                && !self.following
                && !matches!(event, FightEvent::Respawn { .. })
            {
                predicted
            } else {
                drawn
            };
            // The predicted clock must not let a hit overtake a respawn on the mirror clock.
            if *tick as f64 > subject_time || (own_vitality && waiting_for_vitality) {
                waiting_for_vitality |= own_vitality;
                index += 1;
                continue;
            }
            let (tick, event) = self.fight_events.remove(index).expect("a due event");
            match event {
                FightEvent::Approach(active) => self.following = active,
                FightEvent::ProjectileRelease(shot) => {
                    self.mirrors.face_through(shot.attacker, tick);
                    self.motion_events.push(MotionEvent::Release {
                        attacker: shot.attacker,
                        tick,
                        presentation: release_presentation(shot),
                    });
                }
                FightEvent::ProjectileEnd(shot) => {
                    if !self.projectiles.end(shot) {
                        continue;
                    }
                    if let ProjectileResult::Attack(outcome) = shot.result {
                        let anchor = self
                            .damage_anchor(shot.defender)
                            .or(Some(vec3(shot.position)));
                        self.show_physical_feedback(shot.defender, outcome, anchor, tick);
                    }
                    if matches!(
                        shot.result,
                        ProjectileResult::Blocked
                            | ProjectileResult::Attack(
                                MeleeOutcome::Hit { .. } | MeleeOutcome::Critical { .. }
                            )
                    ) {
                        self.projectile_impacts.push(shot);
                    }
                }
                FightEvent::Strike {
                    attacker,
                    defender,
                    outcome,
                    anchor,
                    melee,
                } => {
                    if let Some(presentation) = melee {
                        self.mirrors.face_through(attacker, tick);
                        self.motion_events.push(if outcome == MeleeOutcome::Miss {
                            MotionEvent::Miss {
                                attacker,
                                tick,
                                presentation,
                            }
                        } else {
                            MotionEvent::Contact {
                                attacker,
                                defender,
                                tick,
                                presentation,
                            }
                        });
                    }
                    let anchor = self
                        .damage_anchor(defender)
                        .or_else(|| self.damage_anchor(attacker))
                        .or(anchor);
                    self.show_physical_feedback(defender, outcome, anchor, tick);
                }
                FightEvent::Heal {
                    target,
                    caster,
                    applied,
                    health,
                } => {
                    if self
                        .appearance_ticks
                        .get(&target)
                        .is_none_or(|&start| tick >= start)
                        && let Some((_, current, _)) = self.actors.get_mut(&target)
                    {
                        *current = health;
                    }
                    if let Some(anchor) = self
                        .damage_anchor(target)
                        .or_else(|| self.damage_anchor(caster))
                    {
                        self.feedback.push(Feedback {
                            actor: target,
                            outcome: crate::ui::CombatFeedback::Heal(applied),
                            shown_at: self.local,
                            anchor,
                        });
                    }
                }
                FightEvent::Effect {
                    actor,
                    effect,
                    active,
                } => {
                    if !self.actors.contains_key(&actor)
                        || self
                            .appearance_ticks
                            .get(&actor)
                            .is_some_and(|&start| tick.saturating_add(1) < start)
                    {
                        continue;
                    }
                    let key = (actor, effect.kind);
                    if active && (effect.expiry as f64) > subject_time {
                        self.timed_effects.insert(key, effect);
                    } else if self
                        .timed_effects
                        .get(&key)
                        .is_some_and(|shown| shown.start <= effect.start)
                    {
                        self.timed_effects.remove(&key);
                    }
                }
                FightEvent::Death { actor, position } => {
                    if self
                        .appearance_ticks
                        .get(&actor)
                        .is_some_and(|&start| tick < start)
                    {
                        continue;
                    }
                    self.mirrors.teleported(actor, position, tick);
                    if actor == own {
                        self.own.reset(Walk::standing(
                            Tick::new(tick + 1),
                            position,
                            self.own.prediction().server_speed(),
                        ));
                        self.discard_intents();
                        self.requested = None;
                    }
                }
                FightEvent::RestoreHealth {
                    actor,
                    health,
                    maximum,
                } => {
                    if self
                        .appearance_ticks
                        .get(&actor)
                        .is_none_or(|&start| tick >= start)
                        && let Some((_, current, current_maximum)) = self.actors.get_mut(&actor)
                    {
                        *current = health;
                        if let Some(maximum) = maximum {
                            *current_maximum = maximum;
                        }
                    }
                }
                FightEvent::Respawn {
                    player,
                    position,
                    health,
                } => {
                    if self
                        .appearance_ticks
                        .get(&player)
                        .is_some_and(|&start| tick < start)
                    {
                        continue;
                    }
                    self.motion_events.push(MotionEvent::Reset(player));
                    if let Some((_, current, _)) = self.actors.get_mut(&player) {
                        *current = health;
                    }
                    if player == own {
                        let spawn = Walk::standing(
                            Tick::new(tick + 1),
                            position,
                            self.own.prediction().server_speed(),
                        );
                        let walk = self
                            .mirrors
                            .own()
                            .map(|mirror| mirror.walk())
                            .filter(|walk| walk.start > spawn.start)
                            .unwrap_or(spawn);
                        self.own.reset(walk);
                        self.discard_intents();
                        self.requested = None;
                    }
                }
                FightEvent::DropAppeared {
                    id,
                    position,
                    equipment,
                    stack,
                } => {
                    self.drops.insert(id, position);
                    if let Some(visual) = equipment {
                        self.equipment_drops.insert(id, visual);
                    }
                    if let Some((definition, quantity)) = stack
                        && let Some(name) = self.item_names.get(&definition)
                    {
                        self.stack_drops.insert(id, format!("{name} ×{quantity}"));
                    }
                }
                FightEvent::Equipment { actor, visual } => {
                    if self
                        .appearance_ticks
                        .get(&actor)
                        .is_none_or(|&start| tick >= start)
                    {
                        self.set_equipment(actor, visual);
                    }
                }
                FightEvent::DropDisappeared(id) => {
                    self.drops.remove(&id);
                    self.equipment_drops.remove(&id);
                    self.stack_drops.remove(&id);
                    if self.selected == Some(id) {
                        self.select(None);
                    }
                }
                FightEvent::MoneyChanged(money) => self.money = money.to_string(),
            }
        }
        self.feedback
            .retain(|number| self.local - number.shown_at < Duration::from_secs(1));
    }

    fn show_physical_feedback(
        &mut self,
        defender: u64,
        outcome: MeleeOutcome,
        anchor: Option<Vec3>,
        tick: u64,
    ) {
        use crate::ui::CombatFeedback;
        let feedback = match outcome {
            MeleeOutcome::Miss => CombatFeedback::Miss,
            MeleeOutcome::Hit { damage, health } | MeleeOutcome::Critical { damage, health } => {
                if self
                    .appearance_ticks
                    .get(&defender)
                    .is_none_or(|&start| tick >= start)
                    && let Some((_, current, _)) = self.actors.get_mut(&defender)
                {
                    *current = health;
                }
                if matches!(outcome, MeleeOutcome::Critical { .. }) {
                    CombatFeedback::Critical(damage)
                } else {
                    CombatFeedback::Hit(damage)
                }
            }
        };
        if let Some(anchor) = anchor {
            self.feedback.push(Feedback {
                actor: defender,
                outcome: feedback,
                shown_at: self.local,
                anchor,
            });
        }
    }

    #[cfg(test)]
    pub fn flight_progress(&self, attacker: u64, defender: u64) -> Option<f64> {
        self.projectiles.flight_progress(attacker, defender)
    }

    pub fn place_projectile_origins(&mut self, hand: impl Fn(u64) -> Option<Vec3>) {
        self.projectiles.place_origins(hand);
    }

    pub fn projectile_instances(
        &self,
        frustum: &Frustum,
        out: &mut Vec<MeshInstance>,
    ) -> ProjectileCounts {
        self.projectiles.extract(
            frustum,
            self.effect_audience(),
            |id| self.mirrors.get(id).map(|mirror| mirror.drawn() + Vec3::Y),
            out,
        )
    }

    pub fn projectile_impacts(&self) -> &[ProjectileEnd] {
        &self.projectile_impacts
    }

    fn damage_anchor(&self, id: u64) -> Option<Vec3> {
        let mirror = self.mirrors.get(id)?;
        let height = self
            .actor_shape(id)
            .map_or(CHARACTER_HEIGHT, |(_, height)| height);
        let feet = if id == self.own_id() {
            self.own_drawn()
        } else {
            mirror.drawn()
        };
        Some(feet + Vec3::Y * (height + 0.25))
    }

    /// Feedback follows the defender while visible, with the attacker's last anchor as fallback.
    pub fn combat_feedback(
        &self,
    ) -> impl Iterator<Item = (Vec3, crate::ui::CombatFeedback, f32)> + '_ {
        self.feedback.iter().map(|number| {
            let age = (self.local - number.shown_at).as_secs_f32().min(1.0);
            let anchor = self.damage_anchor(number.actor).unwrap_or(number.anchor);
            (anchor + Vec3::Y * (age * 0.5), number.outcome, age)
        })
    }

    pub fn combat_labels(&self) -> (&str, &str) {
        (&self.miss_label, &self.critical_label)
    }

    #[cfg(test)]
    pub fn damage_numbers(&self) -> impl Iterator<Item = (Vec3, u32, f32)> + '_ {
        self.combat_feedback()
            .filter_map(|(anchor, feedback, age)| match feedback {
                crate::ui::CombatFeedback::Hit(damage)
                | crate::ui::CombatFeedback::Critical(damage) => Some((anchor, damage, age)),
                crate::ui::CombatFeedback::Miss | crate::ui::CombatFeedback::Heal(_) => None,
            })
    }

    pub fn effect_audience(&self) -> crate::scene::effects::EffectAudience {
        crate::scene::effects::EffectAudience {
            own: Some(self.own_id()),
            target: self.selected,
        }
    }

    pub(super) fn effect_feet(&self, id: u64, frustum: &Frustum) -> Option<Vec3> {
        let (radius, height) = self.actor_shape(id)?;
        let feet = if id == self.own_id() {
            self.own_drawn()
        } else {
            self.mirrors.get(id)?.drawn()
        };
        let below = feet - Vec3::new(radius, 0.0, radius);
        let above = feet + Vec3::new(radius, height, radius);
        frustum.intersects(below, above).then_some(feet)
    }

    fn own_id(&self) -> u64 {
        self.mirrors.own_id()
    }

    /// A click: the own player walks to `goal` (x, z), once the server says so. The goal is
    /// checked first with the rule the server checks (D7), on the ground the client has: a goal
    /// the server would refuse is not sent. The last click of a tick is the one sent (D12 (a)).
    pub fn walk_to(&mut self, goal: Vec2, ground: &(impl Ground + ?Sized)) {
        if self.state != ConnectionState::Connected || self.own_health() == 0 {
            return;
        }
        let here = self.own_now();
        match check_goal(ground, here, goal) {
            Ok(()) => {
                self.intents
                    .retain(|intent| !matches!(intent, Intent::Walk(_)));
                self.intents.push_back(Intent::Walk(goal));
            }
            Err(refusal) => log::info!("walk to ({}, {}) refused: {refusal:?}", goal.x, goal.y),
        }
    }

    /// The `T` key (milestone 13, D9): asks the server to teleport the own player to `to`
    /// (x, z). The server refuses, by disconnecting, a name its configuration does not list.
    pub fn teleport(&mut self, to: Vec2) {
        if self.state == ConnectionState::Connected {
            log::info!("game master: teleport to ({}, {})", to.x, to.y);
            self.link
                .send(&ClientMessage::GameMaster(GameMasterOrder::TeleportSelf {
                    x: to.x,
                    z: to.y,
                }));
            self.requested = None;
            self.discard_intents();
        }
    }

    /// The update: the own prediction reconciles with what was heard, the clock moves towards the
    /// server's, a ping goes when due, the tick's click is applied to the prediction and sent,
    /// the prediction steps up to the clock plus the lead on the loaded ground (`loaded` says
    /// whether a point is on a loaded cell), and every character is placed (not once the
    /// connection is lost: the characters then stand still); the overlay's rates are measured
    /// over `frame_time`.
    pub fn update(
        &mut self,
        frame_time: Duration,
        ground: &(impl Ground + ?Sized),
        loaded: &impl Fn(Vec2) -> bool,
    ) {
        self.progression_notices
            .retain(|(_, when)| self.local.saturating_sub(*when) < Duration::from_secs(2));
        if self.state == ConnectionState::Connected {
            if self.clock.update(self.local) {
                log::debug!("the clock snapped to the server's tick");
            }
            self.ping_if_due();
            let now = self.clock.now(self.local);
            let own_time = now + self.clock.lead();
            let drawn = now - self.clock.mirror_delay();
            self.show_fight_through(drawn, own_time - 1.0);
            self.timeline.advance(self.own_id(), now, drawn);
            self.own_vitality_tick = if self.following {
                drawn
            } else {
                own_time - 1.0
            };
            if std::mem::take(&mut self.heard) && self.own.reconcile(ground, loaded) {
                log::debug!(
                    "the own prediction was corrected ({} so far)",
                    self.own.prediction().corrections()
                );
            }
            let target = own_time.max(0.0).floor() as u64;
            let predicted = self.own.prediction().tick();
            if target > predicted {
                let tag = predicted + 1;
                while let Some(intent) = self.intents.pop_front() {
                    let message = match intent {
                        Intent::Walk(goal) => {
                            self.own.command(tag, goal);
                            self.following = false;
                            self.requested = Some((tag, goal));
                            ClientMessage::WalkTo {
                                tick: tag,
                                x: goal.x,
                                z: goal.y,
                            }
                        }
                        Intent::Action { request, action } => {
                            if matches!(action, Action::Attack { .. } | Action::PickUp { .. }) {
                                self.pending_approach = Some(request);
                                self.requested = None;
                            }
                            ClientMessage::Action {
                                tick: tag,
                                request,
                                action,
                            }
                        }
                    };
                    self.link.send(&message);
                }
            }
            if self.own_health() != 0 {
                self.own.advance_to(target, ground, loaded);
            }
            self.mirrors.place(drawn, ground);
            let held_at = self.mirrors.own().map(|mirror| mirror.drawn());
            self.own.place(own_time, ground, held_at, self.following);
            self.forget_reached_goal();
        }
        self.window.0 += frame_time;
        if self.window.0 >= RATE_WINDOW {
            let now = self.link.traffic();
            let seconds = self.window.0.as_secs_f64();
            self.rates = (
                (now.bytes_in - self.window.1.bytes_in) as f64 / seconds,
                (now.bytes_out - self.window.1.bytes_out) as f64 / seconds,
            );
            self.window = (Duration::ZERO, now);
        }
    }

    fn ping_if_due(&mut self) {
        let interval = if self.next_ping < FIRST_PINGS {
            FIRST_PING_INTERVAL
        } else {
            PING_INTERVAL
        };
        if self
            .last_ping
            .is_some_and(|last| self.local.saturating_sub(last) < interval)
        {
            return;
        }
        let id = self.next_ping;
        self.next_ping = self.next_ping.wrapping_add(1);
        self.link.send(&ClientMessage::Ping { id });
        if self.pings.len() == MAX_PINGS_WAITING {
            self.pings.pop_front();
        }
        self.pings.push_back((id, self.local));
        self.last_ping = Some(self.local);
    }

    /// The goal's marker goes once the prediction no longer walks to it: arrived, stopped short,
    /// refused by the server (the reconciliation then put it back), or replaced by a new click.
    fn forget_reached_goal(&mut self) {
        if let Some((tag, goal)) = self.requested {
            let prediction = self.own.prediction();
            if prediction.tick() >= tag && prediction.movement().move_goal() != Some(goal) {
                self.requested = None;
            }
        }
    }

    /// Where the own character is drawn.
    pub fn own_drawn(&self) -> Vec3 {
        self.own.drawn()
    }

    /// The point the chase camera aims at: the own character's head, as drawn.
    pub fn own_aim_point(&self) -> Vec3 {
        self.own.aim_point()
    }

    /// Where the own character is predicted now (x, z): the streaming's center.
    pub fn own_now(&self) -> Vec2 {
        let at = self.own.position();
        Vec2::new(at.x, at.z)
    }

    /// The own character's prediction.
    #[cfg(test)]
    pub fn predicted(&self) -> &PredictedCharacter {
        &self.own
    }

    /// The radius of the area of interest (D2), from the welcome.
    pub fn area_of_interest(&self) -> f32 {
        self.area_of_interest
    }

    /// The goal of the last click, while the own player has not reached it.
    pub fn move_goal(&self) -> Option<Vec2> {
        self.requested.map(|(_, goal)| goal)
    }

    /// The client's clock now, in ticks (a fraction into the server's tick).
    pub fn clock_now(&self) -> f64 {
        self.clock.now(self.local)
    }

    /// The client's estimate of the server's tick now.
    pub fn server_tick(&self) -> u64 {
        self.clock.now(self.local).max(0.0).floor() as u64
    }

    pub fn visual_inputs(&self, out: &mut Vec<ActorVisualInput>) {
        let own = self.own_id();
        out.extend(self.mirrors.iter().filter_map(|(id, mirror)| {
            let (kind, health, _) = self.actors.get(&id)?;
            let look = match kind {
                ActorKind::Player { .. } => Look::Player,
                ActorKind::Monster { kind } => self.monster_visuals.get(kind)?.look.animated(),
            };
            let predicted = id == own && !self.following && !self.own.prediction().held();
            let discontinuity = if predicted {
                self.own.discontinuity()
            } else {
                mirror.discontinuity()
            };
            Some(ActorVisualInput {
                id,
                look,
                feet: if id == own {
                    self.own_drawn()
                } else {
                    mirror.drawn()
                },
                facing: mirror.facing(),
                alive: *health > 0,
                predicted,
                discontinuity,
                equipment: self.equipment.get(&id).copied(),
                cast: self.timeline.pose(id),
            })
        }));
    }

    pub fn visual_time(&self, frame_time: Duration) -> VisualTime {
        VisualTime {
            own: self.own_id(),
            remote_tick: self.mirrors.time(),
            own_vitality_tick: self.own_vitality_tick,
            own_cast_tick: self.clock_now(),
            elapsed: self.local.as_secs_f64(),
            delta: frame_time.as_secs_f32(),
        }
    }

    pub fn motion_events(&self) -> &[MotionEvent] {
        &self.motion_events
    }

    pub fn clear_motion_events(&mut self) {
        self.motion_events.clear();
        self.projectile_impacts.clear();
    }

    #[cfg(test)]
    pub fn actor_equipment(&self, actor: u64) -> Option<u16> {
        self.equipment.get(&actor).copied()
    }

    fn set_equipment(&mut self, actor: u64, visual: Option<u16>) {
        if let Some(visual) = visual {
            self.equipment.insert(actor, visual);
        } else {
            self.equipment.remove(&actor);
        }
    }

    fn discard_intents(&mut self) {
        let queued = |request| {
            self.intents.iter().any(|intent| matches!(intent, Intent::Action { request: queued, .. } if *queued == request))
        };
        if self.progression_request.is_some_and(queued) {
            self.progression_request = None;
        }
        if self.passive_request.is_some_and(queued) {
            self.passive_request = None;
        }
        if self
            .pending_cast
            .is_some_and(|(request, _)| queued(request))
        {
            self.pending_cast = None;
        }
        self.intents.clear();
    }

    fn queue_action(&mut self, action: Action) -> u64 {
        let request = self.next_request;
        self.next_request += 1;
        self.intents.push_back(Intent::Action { request, action });
        request
    }

    pub fn can_aim(&self) -> bool {
        self.state == ConnectionState::Connected
            && self.own_health() > 0
            && self.aim_radius().is_some()
    }

    pub fn confirm_cast(&mut self, at: Vec2) {
        if self.can_aim()
            && let Some((&skill, _)) = self.skills.first_key_value()
        {
            self.queue_cast(
                skill,
                Action::Cast {
                    skill,
                    at: Point { x: at.x, z: at.y },
                },
            );
        }
    }

    pub fn cast_slot(&mut self, slot: usize) {
        if self.state != ConnectionState::Connected || self.own_health() == 0 {
            return;
        }
        let Some((&skill, display)) = self.skills.iter().nth(slot) else {
            return;
        };
        let target = match display.target {
            SkillTarget::Ground(_) => return,
            SkillTarget::SelfTarget => None,
            SkillTarget::Selected | SkillTarget::SelfOrSelected => self.selected,
        };
        self.queue_cast(skill, Action::CastOn { skill, target });
    }

    fn queue_cast(&mut self, skill: u16, action: Action) {
        self.refusal = None;
        self.cast_cancelled = None;
        let request = self.queue_action(action);
        self.pending_cast = Some((request, skill));
    }

    pub fn cancel_cast(&mut self) {
        if self.pending_cast.is_some() || self.timeline.active(self.own_id()).is_some() {
            self.queue_action(Action::CancelCast);
        }
    }

    pub fn character_state(&self) -> Option<rol_protocol::ProgressionState> {
        self.inventory.progression
    }

    pub fn character_action(&mut self, action: Action) {
        if self.progression_request.is_none() && self.state == ConnectionState::Connected {
            self.progression_refusal = None;
            self.progression_request = Some(self.queue_action(action));
        }
    }

    pub fn passive_action(&mut self, action: Action) {
        if self.passive_request.is_none() && self.state == ConnectionState::Connected {
            self.passive_feedback = None;
            self.passive_request = Some(self.queue_action(action));
        }
    }

    pub fn skill_book_view(&self) -> Option<crate::ui::SkillBookView<'_>> {
        let book = self.skill_book.as_ref()?;
        let feedback = self
            .passive_feedback
            .filter(|&(_, when)| self.local.saturating_sub(when) < Duration::from_secs(2))
            .map(|(outcome, _)| outcome);
        let denial = if let Some(CommandOutcome::Refused(reason)) = feedback {
            book.denial(reason).or_else(|| {
                self.skill_labels
                    .as_ref()
                    .map(|labels| labels.denial(reason))
            })
        } else {
            None
        };
        Some(crate::ui::SkillBookView {
            book,
            state: self.character_state()?,
            feedback,
            denial,
        })
    }

    pub fn progression_notice(&self) -> Option<&str> {
        self.progression_notices
            .iter()
            .find(|(_, when)| *when <= self.local && self.local - *when < Duration::from_secs(2))
            .map(|(notice, _)| notice.as_str())
    }

    pub fn character_view(&self) -> Option<crate::ui::CharacterView<'_>> {
        let state = self.character_state()?;
        let labels = self.character_labels.as_ref()?;
        let class = &self.classes.get(&state.class)?.name;
        let refusal = self
            .progression_refusal
            .filter(|&(_, when)| self.local.saturating_sub(when) < Duration::from_secs(2))
            .and_then(|(reason, _)| {
                self.skill_labels
                    .as_ref()
                    .map(|labels| labels.denial(reason))
            });
        Some(crate::ui::CharacterView {
            labels,
            state,
            class,
            destinations: state.destinations.map(|class| {
                class.and_then(|class| {
                    self.classes
                        .get(&class)
                        .map(|display| display.promotion.as_str())
                })
            }),
            hand: &self.hand_stats,
            refusal,
        })
    }

    pub fn inventory_click(&self, slot: crate::ui::EquipmentSlot) -> Option<InventoryClick> {
        use crate::ui::EquipmentSlot;
        let entry = |index: usize| self.inventory.bag.get(index).copied().flatten();
        let action = match slot {
            EquipmentSlot::InspectHand => {
                return self
                    .inventory
                    .main_hand
                    .map(|item| InventoryClick::InspectEquipment(item.instance));
            }
            EquipmentSlot::InspectBag(index) => {
                if let Some(item) = entry(index)?.equipment() {
                    return Some(InventoryClick::InspectEquipment(item.instance));
                }
                return self.inventory_click(EquipmentSlot::Bag(index));
            }
            EquipmentSlot::Upgrade(button) => {
                return self
                    .equipment_action(button)
                    .map(InventoryClick::AskEquipment);
            }
            EquipmentSlot::Bag(index) => match entry(index)? {
                BagEntry::Equipment(item) => Action::Equip {
                    item: item.instance,
                },
                BagEntry::Stack(stack) => {
                    let slot = u8::try_from(index).ok()?;
                    let definition = stack.definition;
                    match self.supplies.get(&definition)?.kind {
                        rol_data::SupplyKind::Ammunition { .. } => {
                            Action::LoadAmmunition { slot, definition }
                        }
                        rol_data::SupplyKind::Consumable { .. } => {
                            Action::UseConsumable { slot, definition }
                        }
                        rol_data::SupplyKind::Material | rol_data::SupplyKind::Gem { .. } => {
                            return None;
                        }
                    }
                }
            },
            EquipmentSlot::MainHand => Action::Unequip {
                item: self.inventory.main_hand?.instance,
            },
            EquipmentSlot::Loaded(category) => Action::UnloadAmmunition {
                category,
                definition: self.inventory.loaded[category.index()]?.definition,
            },
            EquipmentSlot::Discard(index) => {
                return Some(InventoryClick::AskDiscard(Action::Discard {
                    slot: u8::try_from(index).ok()?,
                    entry: entry(index)?.identity(),
                }));
            }
            EquipmentSlot::Confirm => {
                return self
                    .degree
                    .prompt
                    .map(InventoryClick::ConfirmEquipment)
                    .or_else(|| self.discard.map(InventoryClick::ConfirmDiscard));
            }
            EquipmentSlot::Cancel => {
                return self
                    .degree
                    .prompt
                    .map(|_| InventoryClick::CancelEquipment)
                    .or_else(|| self.discard.map(|_| InventoryClick::CancelDiscard));
            }
        };
        Some(InventoryClick::Action(action))
    }

    pub fn apply_inventory_click(&mut self, click: InventoryClick) {
        match click {
            InventoryClick::Action(action) => {
                self.discard = None;
                self.degree.prompt = None;
                self.queue_action(action);
            }
            InventoryClick::AskDiscard(action) => {
                self.degree.prompt = None;
                self.discard = Some(action);
            }
            InventoryClick::InspectEquipment(item) => {
                self.discard = None;
                self.select_equipment(item);
            }
            InventoryClick::AskEquipment(action) => {
                self.discard = None;
                self.degree.prompt = Some(action);
                self.refresh_degree();
            }
            InventoryClick::ConfirmEquipment(action) => {
                if self.degree.prompt.take() == Some(action)
                    && self.degree.pending.is_none()
                    && self.degree.actions.contains(&Some(action))
                {
                    self.degree.pending = Some(self.queue_action(action));
                    self.refresh_degree();
                }
            }
            InventoryClick::CancelEquipment => self.degree.prompt = None,
            InventoryClick::ConfirmDiscard(action) => {
                if self.discard.take() == Some(action) {
                    self.queue_action(action);
                }
            }
            InventoryClick::CancelDiscard => self.discard = None,
        }
    }

    fn hand_ammunition(&self) -> Option<AmmoCategory> {
        self.inventory
            .main_hand
            .filter(|item| item.condition != 0)
            .and_then(|item| self.ammo_for_weapon.get(&item.definition).copied())
    }

    pub fn ammunition_view(&self) -> Option<(&str, Option<u16>)> {
        let labels = self.skill_labels.as_ref()?;
        let category = self.hand_ammunition()?;
        let Some(stack) = self.inventory.loaded[category.index()] else {
            return Some((&labels.ammo_empty, None));
        };
        let name = self.item_names.get(&stack.definition)?;
        Some((name, Some(stack.quantity)))
    }

    #[cfg(test)]
    pub fn inventory_snapshot(&self) -> InventoryState {
        self.inventory
    }

    pub fn skill_view(&self, aiming: bool) -> Option<crate::ui::SkillView<'_>> {
        let labels = self.skill_labels.as_ref()?;
        let mut skills = self.skills.iter();
        let (&id, skill) = skills.next()?;
        let now = self.clock_now();
        let cast = self.own_cast();
        let describe = |id, skill: &SkillDisplay| {
            let (status, progress) = if let Some(cast) = cast.filter(|cast| cast.skill == id) {
                let elapsed = now - cast.start as f64;
                let duration = (cast.due - cast.start).max(1) as f64;
                (labels.casting.as_str(), Some((elapsed / duration) as f32))
            } else if let Some(end) = self
                .skill_state
                .cooldowns
                .iter()
                .flatten()
                .find(|cooldown| cooldown.skill == id)
                .map(|cooldown| cooldown.ready as f64)
                .filter(|&end| end > now)
            {
                (
                    labels.cooldown.as_str(),
                    Some(((end - now) / skill.cooldown_ticks.max(1) as f64) as f32),
                )
            } else if self.pending_cast.is_some_and(|(_, skill)| skill == id) {
                (labels.pending.as_str(), None)
            } else if aiming && matches!(skill.target, SkillTarget::Ground(_)) {
                (labels.aiming.as_str(), None)
            } else if self.skill_state.global_ready as f64 > now {
                (labels.shared.as_str(), None)
            } else {
                (labels.ready.as_str(), None)
            };
            (status, progress)
        };
        let (status, progress) = describe(id, skill);
        let refusal = self
            .refusal
            .filter(|&(_, when)| self.local.saturating_sub(when) < Duration::from_secs(2))
            .map(|(reason, _)| labels.denial(reason))
            .or_else(|| {
                self.cast_cancelled
                    .filter(|&when| self.local.saturating_sub(when) < Duration::from_secs(2))
                    .map(|_| labels.cancelled.as_str())
            });
        Some(crate::ui::SkillView {
            name: &skill.name,
            status,
            progress,
            refusal,
            others: std::array::from_fn(|_| {
                skills.next().map(|(&id, skill)| {
                    let (status, progress) = describe(id, skill);
                    crate::ui::SkillSlot {
                        name: &skill.name,
                        status,
                        progress,
                    }
                })
            }),
            mana: (self.skill_state.maximum_mana > 0).then_some((
                labels.mana.as_str(),
                self.skill_state.mana,
                self.skill_state.maximum_mana,
            )),
            effects: self.effect_view(self.own_id()),
        })
    }

    fn effect_view(&self, actor: u64) -> [Option<crate::ui::EffectView<'_>>; 3] {
        let Some(labels) = &self.skill_labels else {
            return [None; 3];
        };
        let now = if actor == self.own_id() && !self.following {
            self.clock_now()
        } else {
            self.mirrors.time()
        };
        let mut active = self
            .timed_effects
            .range((actor, EffectKind::Haste)..=(actor, EffectKind::Poison))
            .map(|(_, effect)| effect)
            .filter(|effect| (effect.expiry as f64) > now);
        std::array::from_fn(|_| {
            active.next().map(|effect| crate::ui::EffectView {
                kind: effect.kind,
                name: labels.effect_name(effect.kind),
                ticks: (effect.expiry as f64 - now).ceil() as u64,
            })
        })
    }

    pub fn selected_effects(&self) -> [Option<crate::ui::EffectView<'_>>; 3] {
        self.selected
            .map_or([None; 3], |actor| self.effect_view(actor))
    }

    pub fn inventory_view<'a>(
        &'a self,
        catalog: &'a crate::scene::effects::EffectCatalog,
    ) -> Option<crate::ui::InventoryView<'a>> {
        let labels = self.skill_labels.as_ref()?;
        let row = |item: Option<rol_protocol::ItemState>, action: Option<&'a str>| {
            let name = item
                .and_then(|item| self.item_names.get(&item.definition))
                .map_or(labels.empty.as_str(), String::as_str);
            let icon = item
                .and_then(|item| self.item_icons.get(&item.definition))
                .and_then(|id| catalog.equipment.get(id))
                .map(|entry| entry.icon);
            crate::ui::InventoryRow {
                name,
                icon,
                action: item.and(action),
                quantity: None,
                details: "",
                remaining_ticks: 0,
            }
        };
        let stack_row = |stack: rol_protocol::StackState, loaded| {
            let display = self.supplies.get(&stack.definition);
            let action = match display.map(|item| item.kind) {
                Some(rol_data::SupplyKind::Ammunition { .. }) => Some(if loaded {
                    labels.unload.as_str()
                } else {
                    labels.load.as_str()
                }),
                Some(rol_data::SupplyKind::Consumable { .. }) => Some(labels.use_item.as_str()),
                _ => None,
            };
            crate::ui::InventoryRow {
                name: self
                    .item_names
                    .get(&stack.definition)
                    .map_or(labels.empty.as_str(), String::as_str),
                icon: None,
                quantity: Some(stack.quantity),
                action,
                details: display.map_or("", |item| item.details.as_str()),
                remaining_ticks: stack.ready.saturating_sub(self.server_tick()),
            }
        };
        let discard_name = self.discard.and_then(|action| {
            let Action::Discard { slot, entry } = action else {
                return None;
            };
            let definition = match entry {
                BagEntryIdentity::Equipment(_) => {
                    self.inventory.bag[usize::from(slot)]
                        .filter(|current| current.identity() == entry)?
                        .equipment()?
                        .definition
                }
                BagEntryIdentity::Stack { definition, .. } => definition,
            };
            self.item_names.get(&definition).map(String::as_str)
        });
        Some(crate::ui::InventoryView {
            labels,
            title: &labels.inventory,
            hand_label: &labels.hand,
            hand: row(self.inventory.main_hand, Some(&labels.unload)),
            bag: self.inventory.bag.map(|entry| match entry {
                Some(BagEntry::Stack(stack)) => stack_row(stack, false),
                _ => row(entry.and_then(BagEntry::equipment), Some(&labels.equip)),
            }),
            loaded: self
                .inventory
                .loaded
                .map(|entry| entry.map_or_else(|| row(None, None), |stack| stack_row(stack, true))),
            hand_stats: if self
                .hand_ammunition()
                .is_some_and(|category| self.inventory.loaded[category.index()].is_none())
            {
                &labels.ammo_empty
            } else {
                &self.hand_stats
            },
            discard_name,
            equipment: self.degree.view(),
        })
    }

    pub fn aim_radius(&self) -> Option<f32> {
        self.skills
            .first_key_value()
            .and_then(|(&id, _)| self.skill_radius(id))
    }

    pub fn skill_radius(&self, skill: u16) -> Option<f32> {
        match self.skills.get(&skill)?.target {
            SkillTarget::Ground(radius) => Some(radius),
            _ => None,
        }
    }

    pub fn own_cast(&self) -> Option<rol_protocol::CastState> {
        self.timeline.active(self.own_id())
    }

    pub fn cast_visuals(&self) -> &[CastVisual] {
        self.timeline.visuals()
    }

    /// The offscreen stress camera follows its scripted position without adding a crowd actor.
    pub(super) fn omit_viewer_model(&mut self) {
        self.actors.remove(&self.own_id());
    }

    pub fn equipment_drops(&self) -> impl Iterator<Item = (u16, Vec3)> + '_ {
        self.equipment_drops
            .iter()
            .filter_map(|(id, visual)| self.drops.get(id).map(|&at| (*visual, at)))
    }

    pub fn drop_instances(&self, out: &mut Vec<MeshInstance>) {
        out.extend(
            self.drops
                .iter()
                .filter(|(id, _)| !self.equipment_drops.contains_key(id))
                .map(|(_, &at)| coin_instance(at)),
        );
    }

    /// Every player's capsule, appended to `out`: the others' mirrors and the own prediction.
    pub fn instances(&self, out: &mut Vec<MeshInstance>) {
        let own = self.own_id();
        out.extend(
            self.mirrors
                .iter()
                .filter(|&(id, _)| id != own)
                .filter_map(|(id, mirror)| {
                    let (kind, health, _) = self.actors.get(&id)?;
                    let instance = match kind {
                        ActorKind::Monster { kind } => self
                            .monster_visuals
                            .get(kind)?
                            .look
                            .instance(mirror.drawn()),
                        ActorKind::Player { .. } => mirror.instance(),
                    };
                    Some(corpse_instance(instance, *health == 0))
                }),
        );
        out.push(corpse_instance(self.own.instance(), self.own_health() == 0));
        self.drop_instances(out);
    }

    /// The overlay's lines.
    pub fn overlay(&self) -> NetworkOverlay {
        NetworkOverlay {
            server: Arc::clone(&self.server),
            lost: self.lost.clone(),
            tick: self.server_tick(),
            actors: self.mirrors.iter().len(),
            bytes_in_per_second: self.rates.0,
            bytes_out_per_second: self.rates.1,
            round_trip: self.clock.round_trip(),
            lead: self.clock.lead(),
            mirror_delay: self.clock.mirror_delay(),
            corrections: self.own.prediction().corrections(),
        }
    }
}

#[cfg(test)]
mod tests;
