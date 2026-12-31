//! The messages, version 14. Plain data with primitives and ids only: the server
//! translates them into domain commands, and domain events into them, at its boundary
//! (docs/PLAN.md, section 2); nothing here is a rule.
//!
//! Version 4 checks the combat tables independently of the region and rules. Since version 3,
//! the server no longer sends every player's position every tick;
//! it tells **walks** (D1 (b)), once each, and every client follows them with `rol-sim`'s
//! arithmetic. A client's `WalkTo` carries the server's tick it should apply at (D3 (a)), and is
//! acknowledged; `Ping` and `Pong` measure the round trip and the server's clock; `Hello` carries
//! the rules' version (D8 (b')); players come into and go out of a client's view (D2).
//!
//! **Changing a message changes the wire format**: bump [`crate::PROTOCOL_VERSION`], and the
//! fixed-bytes test (`messages_encode_to_their_recorded_bytes`) fails until its recorded bytes
//! are updated on purpose. `postcard` writes an enum's variant as its index, so variants are
//! only ever added at the end within one version.

use serde::{Deserialize, Serialize};

/// An actor's id on the wire. The space never reuses ids (milestone 15, D12).
pub type ActorId = u64;
/// A ground drop's id from the same space counter as actor ids.
pub type DropId = u64;
/// A ranged shot's identity, independent of other wire ids.
pub type ProjectileId = u64;

/// A point in the region, in meters: the server's `f32` exactly, never rounded (D5 (a)), so a
/// client replays from the very numbers the server has.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Position {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// A point on the ground seen from above (x, z), in meters: a move goal.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f32,
    pub z: f32,
}

/// A player's walk (D1 (b); `rol_sim::Walk`): from tick `tick`, it walks from `from`, where it
/// stands before that tick's step, to `goal` at `speed` meters per second; without a goal it
/// stands at `from`. Every client computes the walk tick by tick from these numbers.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WalkState {
    pub tick: u64,
    pub from: Position,
    pub goal: Option<Point>,
    pub speed: f32,
}

/// Messages sent by a client (the game or a bot).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ClientMessage {
    /// The first message, after the preamble: who the client is, which data and which rules it
    /// has. The server answers `Welcome` or `Rejected`.
    Hello {
        /// The cooked region's `source` stamp (milestone 13, D8 (a)): both sides must walk on
        /// the same ground.
        data_hash: u64,
        /// The versioned combat tables' hash (milestone 15, D8).
        tables_hash: u64,
        /// `rol_sim::RULES_VERSION` (D8 (b')): both sides must walk by the same rules.
        rules_version: u64,
        name: String,
    },
    /// Walk to this point on the ground (x, z), from the server's tick `tick` (D3 (a)): the
    /// `move_goal`, movement as intent, never a position. The client sends at most one a tick,
    /// so the tick identifies it (D12 (a)); the server answers `Acknowledged`.
    WalkTo { tick: u64, x: f32, z: f32 },
    /// A game master's order, accepted only from a name the server lists (milestone 13, D9).
    GameMaster(GameMasterOrder),
    /// Nothing to say, but still here: sent after a while without any other message, so the
    /// server's idle limit tells a silent client from a lost one.
    KeepAlive,
    /// Asks for a `Pong` with the same `id` (D3): the round trip and the server's tick.
    Ping { id: u32 },
    /// An ordered intent with a private, connection-scoped result.
    Action {
        tick: u64,
        request: u64,
        action: Action,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Action {
    Attack {
        target: ActorId,
    },
    CancelApproach,
    PickUp {
        drop: DropId,
    },
    Cast {
        skill: u16,
        at: Point,
    },
    CancelCast,
    Equip {
        item: u64,
    },
    Unequip {
        item: u64,
    },
    Allocate {
        attribute: Attribute,
    },
    Promote {
        class: u16,
    },
    LearnPassive {
        skill: u16,
        rank: u8,
    },
    CastOn {
        skill: u16,
        target: Option<ActorId>,
    },
    UseConsumable {
        slot: u8,
        definition: u16,
    },
    LoadAmmunition {
        slot: u8,
        definition: u16,
    },
    UnloadAmmunition {
        category: AmmoCategory,
        definition: u16,
    },
    Discard {
        slot: u8,
        entry: BagEntryIdentity,
    },
    ModifyEquipment {
        item: u64,
        action: EquipmentAction,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EquipmentAction {
    Refine { grade: u8 },
    Socket { slot: u8, definition: u16 },
    Repair { quote: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EquipmentOutcome {
    Refined,
    RefinementFailed,
    Socketed,
    Repaired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Attribute {
    Strength,
    Dexterity,
    Intelligence,
    Concentration,
    Charm,
    Sense,
}

/// Public phases share one execution id. The connection's request id stays private.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CastState {
    pub execution: u64,
    pub caster: ActorId,
    pub skill: u16,
    pub epicenter: Position,
    pub start: u64,
    pub due: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CastPhase {
    Started,
    Cancelled,
    Completed,
}

pub const ACTIVE_SKILL_SLOTS: usize = 4;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillState {
    pub mana: u16,
    pub maximum_mana: u16,
    pub global_ready: u64,
    pub cooldowns: [Option<SkillCooldown>; ACTIVE_SKILL_SLOTS],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillCooldown {
    pub skill: u16,
    pub ready: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CastOutcome {
    Completed,
    Cancelled,
    Failed(CommandRefusal),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum EffectKind {
    Haste,
    Slow,
    Poison,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectState {
    pub kind: EffectKind,
    pub source: ActorId,
    pub start: u64,
    pub expiry: u64,
}

pub const BAG_SLOTS: usize = 16;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SocketState {
    #[default]
    Absent,
    Empty,
    Filled(u16),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemState {
    pub instance: u64,
    pub definition: u16,
    pub condition: u16,
    pub repair_quote: u64,
    pub grade: u8,
    pub socket: SocketState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EquipmentWear {
    pub condition: u16,
    pub repair_quote: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AmmoCategory {
    Arrow,
    Shell,
}

impl AmmoCategory {
    pub const fn index(self) -> usize {
        self as usize
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackState {
    pub definition: u16,
    pub quantity: u16,
    pub ready: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BagEntry {
    Equipment(ItemState),
    Stack(StackState),
}

impl BagEntry {
    pub fn equipment(self) -> Option<ItemState> {
        match self {
            Self::Equipment(item) => Some(item),
            Self::Stack(_) => None,
        }
    }

    pub fn stack(self) -> Option<StackState> {
        match self {
            Self::Equipment(_) => None,
            Self::Stack(stack) => Some(stack),
        }
    }

    pub fn identity(self) -> BagEntryIdentity {
        match self {
            Self::Equipment(item) => BagEntryIdentity::Equipment(item.instance),
            Self::Stack(stack) => BagEntryIdentity::Stack {
                definition: stack.definition,
                quantity: stack.quantity,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BagEntryIdentity {
    Equipment(u64),
    Stack { definition: u16, quantity: u16 },
}

/// The comparison values of the equipped hand in one owner revision.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct HandStats {
    pub attack: u32,
    pub interval_ticks: u64,
    pub edge_reach: f32,
}

pub const PASSIVE_SLOTS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PassiveState {
    pub skill: u16,
    pub rank: u8,
    pub active: bool,
    pub can_buy: bool,
}

/// A private progression view sharing the inventory revision.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ProgressionState {
    pub level: u8,
    pub class: u16,
    pub experience: u32,
    pub threshold: Option<u32>,
    pub attribute_points: u16,
    pub skill_points: u16,
    pub attributes: [u16; 6],
    pub destinations: [Option<u16>; 4],
    pub maximum_health: u32,
    pub defence: u32,
    pub hit: u16,
    pub dodge: u16,
    pub critical_chance: u8,
    pub speed: f32,
    pub passives: [Option<PassiveState>; PASSIVE_SLOTS],
}

/// A size-bounded owner snapshot. Transfers and progression share one revision.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct InventoryState {
    pub revision: u64,
    pub bag: [Option<BagEntry>; BAG_SLOTS],
    pub main_hand: Option<ItemState>,
    pub hand: HandStats,
    pub progression: Option<ProgressionState>,
    pub loaded: [Option<StackState>; 2],
    pub wallet: Option<u64>,
}

impl InventoryState {
    /// Applies ammunition and condition together against the previous private revision.
    pub fn ammunition_spent(
        &mut self,
        revision: u64,
        category: AmmoCategory,
        quantity: u16,
        attack: u32,
        wear: Option<EquipmentWear>,
    ) -> bool {
        let index = category.index();
        let Some(stack) = self.loaded[index] else {
            return false;
        };
        if self.revision.checked_add(1) != Some(revision)
            || stack.quantity.checked_sub(1) != Some(quantity)
        {
            return false;
        }
        if let Some(wear) = wear {
            let Some(item) = self.worn_item(wear) else {
                return false;
            };
            self.main_hand = Some(item);
        }
        self.loaded[index] = (quantity != 0).then_some(StackState { quantity, ..stack });
        self.revision = revision;
        self.hand.attack = attack;
        true
    }

    pub fn equipment_worn(&mut self, revision: u64, wear: EquipmentWear) -> bool {
        if self.revision.checked_add(1) != Some(revision) {
            return false;
        }
        let Some(item) = self.worn_item(wear) else {
            return false;
        };
        self.main_hand = Some(item);
        self.revision = revision;
        true
    }

    fn worn_item(&self, wear: EquipmentWear) -> Option<ItemState> {
        let item = self.main_hand?;
        (wear.condition != 0
            && wear.condition < item.condition
            && wear.repair_quote >= item.repair_quote)
            .then_some(ItemState {
                condition: wear.condition,
                repair_quote: wear.repair_quote,
                ..item
            })
    }
}

/// What a game master may order from the game (milestone 13, D9); the console has more.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum GameMasterOrder {
    /// Teleport oneself to this point (x, z), on walkable ground.
    TeleportSelf { x: f32, z: f32 },
}

/// A player as a client is told about it when it comes into view: everything a mirror needs to
/// draw it at once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActorPresent {
    pub id: ActorId,
    pub what: ActorKind,
    pub walk: WalkState,
    pub health: u32,
    pub maximum_health: u32,
    /// Horizontal direction in x, z order.
    pub facing: [f32; 2],
    pub equipment: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActorKind {
    Player { name: String },
    Monster { kind: u16 },
}

/// Applied damage and remaining health are present only when the strike makes contact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MeleeOutcome {
    Miss,
    Hit { damage: u32, health: u32 },
    Critical { damage: u32, health: u32 },
}

/// The equipment binding and rounded playback duration at the resolved attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeleePresentation {
    pub visual: Option<u16>,
    pub interval_ticks: u64,
}

/// Two fallback positions and the release binding for a flight on the server clock.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ProjectileLaunch {
    pub id: ProjectileId,
    pub attacker: ActorId,
    pub defender: ActorId,
    pub origin: Position,
    pub aim: Position,
    pub release: u64,
    pub due: u64,
    pub visual: u16,
    pub interval_ticks: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectileResult {
    Attack(MeleeOutcome),
    Blocked,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ProjectileEnd {
    pub id: ProjectileId,
    pub attacker: ActorId,
    pub defender: ActorId,
    pub position: Position,
    pub tick: u64,
    pub result: ProjectileResult,
}

/// Messages sent by the server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ServerMessage {
    /// The answer to an accepted `Hello`: the client's own player, the server's tick, the radius
    /// of its area of interest (D2, for the debug drawing) and the actors in view, the newcomer
    /// included.
    Welcome {
        player: ActorId,
        tick: u64,
        area_of_interest: f32,
        actors: Vec<ActorPresent>,
    },
    /// The answer to a refused `Hello`; the server closes the connection after it.
    Rejected {
        reason: RejectReason,
    },
    /// A player came into this client's view (D2): it entered the space nearby, or walked or was
    /// teleported within the area of interest.
    ActorAppeared(ActorPresent),
    /// A player went out of this client's view: it left the space, or went beyond the area of
    /// interest.
    ActorDisappeared {
        id: ActorId,
    },
    /// A player's walk changed (D1 (b)): it started one, was told a new goal, or stopped short of
    /// its goal (a walk without a goal). Arriving at the goal is implied by the walk itself.
    ActorWalked {
        id: ActorId,
        walk: WalkState,
    },
    /// Someone was teleported (milestone 13, D17): a discontinuity, so a mirror jumps to
    /// `position` at `tick` instead of flying across the map; it stands there.
    PlayerTeleported {
        id: ActorId,
        position: Position,
        tick: u64,
    },
    /// The answer to this client's `WalkTo` tagged `tagged` (D3): applied at a tick, or refused
    /// with a reason. Cumulative: it answers every older `WalkTo` too.
    Acknowledged {
        tagged: u64,
        outcome: CommandOutcome,
    },
    /// The answer to `Ping { id }` (D3): the server's last tick run, and how long ago it ran, in
    /// microseconds, when the `Pong` left.
    Pong {
        id: u32,
        tick: u64,
        into_tick: u32,
    },
    /// The server is closing this connection, and why.
    Disconnected {
        reason: DisconnectReason,
    },
    ApproachChanged {
        active: bool,
        tick: u64,
    },
    Strike {
        attacker: ActorId,
        defender: ActorId,
        outcome: MeleeOutcome,
        presentation: MeleePresentation,
        tick: u64,
    },
    Death {
        actor: ActorId,
        position: Position,
        tick: u64,
    },
    PlayerRespawned {
        player: ActorId,
        position: Position,
        health: u32,
        tick: u64,
    },
    DropAppeared {
        id: DropId,
        position: Position,
        tick: u64,
        equipment: Option<u16>,
    },
    DropDisappeared {
        id: DropId,
        tick: u64,
    },
    HealthRestored {
        actor: ActorId,
        health: u32,
        tick: u64,
    },
    MoneyChanged {
        money: u64,
        tick: u64,
    },
    /// Stationary facing, applied on the attacker's visual timeline before a strike at this tick.
    ActorTurned {
        id: ActorId,
        facing: [f32; 2],
        tick: u64,
    },
    ActionResult {
        request: u64,
        outcome: CommandOutcome,
    },
    CastCue {
        cast: CastState,
        phase: CastPhase,
        tick: u64,
    },
    SkillHit {
        execution: u64,
        caster: ActorId,
        defender: ActorId,
        damage: u32,
        health: u32,
        tick: u64,
    },
    Inventory(Box<InventoryState>),
    EquipmentChanged {
        actor: ActorId,
        visual: Option<u16>,
        tick: u64,
    },
    ProgressionCue {
        level: Option<u8>,
        class: Option<u16>,
        tick: u64,
    },
    VitalityChanged {
        actor: ActorId,
        health: u32,
        maximum_health: u32,
        tick: u64,
    },
    SkillState(SkillState),
    CastFinished {
        request: u64,
        execution: u64,
        outcome: CastOutcome,
        tick: u64,
    },
    SkillHeal {
        execution: u64,
        caster: ActorId,
        target: ActorId,
        applied: u32,
        health: u32,
        tick: u64,
    },
    PoisonPulse {
        source: ActorId,
        target: ActorId,
        damage: u32,
        health: u32,
        tick: u64,
    },
    EffectChanged {
        actor: ActorId,
        effect: EffectState,
        active: bool,
        tick: u64,
    },
    ProjectileLaunched(ProjectileLaunch),
    ProjectileEnded(ProjectileEnd),
    RangedAttackBlocked {
        defender: ActorId,
        tick: u64,
    },
    StackAppeared {
        id: DropId,
        position: Position,
        tick: u64,
        definition: u16,
        quantity: u16,
    },
    AmmunitionSpent {
        revision: u64,
        category: AmmoCategory,
        quantity: u16,
        attack: u32,
        wear: Option<EquipmentWear>,
    },
    RangedAttackEmpty {
        tick: u64,
    },
    EquipmentWorn {
        revision: u64,
        wear: EquipmentWear,
    },
}

/// What became of a `WalkTo`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CommandOutcome {
    /// Applied at this tick: its own tick, or a later one when it arrived late.
    Applied { tick: u64 },
    /// Refused; the player goes on as before.
    Refused(CommandRefusal),
    Equipment {
        tick: u64,
        outcome: EquipmentOutcome,
    },
}

/// Why a `WalkTo` was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CommandRefusal {
    /// The goal is outside the region, or not a point.
    GoalOutsideRegion,
    /// There is no ground at the goal (D7).
    GoalWithoutGround,
    /// The goal is farther than the rules allow (D7 (i)).
    GoalTooFar,
    /// Its tick is further ahead of the server's than the server holds commands for (D3 (2)): a
    /// clock that ran ahead for a moment, not a misbehaving client.
    TickTooFarAhead,
    Dead,
    UnknownTarget,
    TargetDead,
    NotHostile,
    TargetTooFar,
    UnknownDrop,
    NotDropOwner,
    MoneyLimit,
    ActionQueueFull,
    PickupPending,
    PickupInterrupted,
    Casting,
    UnknownSkill,
    NoCast,
    CoolingDown,
    InvalidGround,
    CastOutOfReach,
    ItemNotInBag,
    ItemNotInHand,
    BagFull,
    InvalidEquipmentProfile,
    EquipmentRequirements,
    UnknownClass,
    InvalidPromotion,
    LevelRequired,
    ReadOnlyAttribute,
    NoAttributePoints,
    IneligibleHand,
    InvalidProgressionProfile,
    UnknownPassive,
    InvalidPassiveRank,
    PassiveAlreadyLearned,
    PassiveClassRequired,
    NoSkillPoints,
    GlobalCooldown,
    InsufficientMana,
    InvalidSkillTarget,
    TargetInvulnerable,
    RangedTerrainBlocked,
    StaleBagEntry,
    NotAmmunition,
    NoAmmunition,
    AmmunitionFull,
    NotConsumable,
    ItemCoolingDown,
    ResourceFull,
    AlreadyRecovering,
    BrokenWeapon,
    StaleEquipment,
    GradeCap,
    InsufficientMaterial,
    InsufficientCoins,
    SocketUnavailable,
    IncompatibleGem,
    FullCondition,
}

/// Why a `Hello` was refused. (A client of another protocol version is told so by the server's
/// preamble, before any message: milestone 13, D15.)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RejectReason {
    /// The client's data hash is not the server's: another cooked region.
    DataMismatch { server_data_hash: u64 },
    /// The space has no room left.
    ServerFull,
    /// Someone online already has this name (letters compared regardless of case).
    NameTaken,
    /// The name is not 1 to 24 ASCII letters, digits, `_` or `-`.
    InvalidName,
    /// The client walks by other rules (D8 (b')): another `rol_sim::RULES_VERSION`.
    RulesMismatch { server_rules_version: u64 },
    /// The client has a different set of combat tables (milestone 15, D8).
    TablesMismatch { server_tables_hash: u64 },
}

/// Why the server closes a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DisconnectReason {
    /// A game master kicked the player.
    Kicked,
    /// A message that does not decode, or a length over the limit.
    MalformedMessage,
    /// A message not allowed in the connection's state (for example `WalkTo` before `Hello`).
    UnexpectedMessage,
    /// More messages than the rate allows.
    TooManyMessages,
    /// No `Hello` within the handshake's time limit.
    HandshakeTimedOut,
    /// No message within the idle limit.
    Idle,
    /// A game master's order from a name the server does not list.
    NotAGameMaster,
    /// A command tagged absurdly far from the server's tick (more than a minute ahead): no clock
    /// overshoots that far (D3 (2)).
    AbsurdTick,
}
