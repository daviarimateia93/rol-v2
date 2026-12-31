//! The bilingual skill and equipment views. Input uses the same panel rectangles as drawing.

use glam::Vec2;
use rol_protocol::{BAG_SLOTS, CommandRefusal, HandStats};

use super::localization::{Catalogs, Language};
use super::target::{line, rectangle};
use crate::render::text::GlyphInstance;

const WIDTH: f32 = 244.0;
pub(super) const INVENTORY_RESERVED_WIDTH: f32 = WIDTH + 12.0;
const HEADER: f32 = 28.0;
const ROW: f32 = 22.0;
const PANEL: [f32; 3] = [0.025, 0.034, 0.047];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EquipmentSlot {
    MainHand,
    Bag(usize),
}

#[derive(Clone, Copy)]
pub struct InventoryRow<'a> {
    pub name: &'a str,
    pub icon: Option<char>,
}

pub struct InventoryView<'a> {
    pub title: &'a str,
    pub hand_label: &'a str,
    pub hand: InventoryRow<'a>,
    pub bag: [InventoryRow<'a>; BAG_SLOTS],
    pub hand_stats: &'a str,
}

fn inventory_origin(size: Vec2) -> Vec2 {
    Vec2::new((size.x - INVENTORY_RESERVED_WIDTH).max(0.0), 70.0)
}

fn inventory_height() -> f32 {
    HEADER + ROW * (BAG_SLOTS + 2) as f32 + 6.0
}

/// Outer Some captures the gesture even on an inactive region of the panel.
pub fn inventory_hit(cursor: Vec2, size: Vec2) -> Option<Option<EquipmentSlot>> {
    let local = cursor - inventory_origin(size);
    if !local.cmpge(Vec2::ZERO).all() || local.x >= WIDTH || local.y >= inventory_height() {
        return None;
    }
    let row = (local.y - HEADER) / ROW;
    Some(if row < 0.0 || row >= (BAG_SLOTS + 1) as f32 {
        None
    } else if row < 1.0 {
        Some(EquipmentSlot::MainHand)
    } else {
        Some(EquipmentSlot::Bag(row as usize - 1))
    })
}

pub fn draw_inventory(view: InventoryView<'_>, size: Vec2, out: &mut Vec<GlyphInstance>) {
    let origin = inventory_origin(size);
    rectangle(out, origin, Vec2::new(WIDTH, inventory_height()), PANEL);
    line(origin + Vec2::new(8.0, 9.0), view.title.chars(), 28, out);
    let rows = std::iter::once(view.hand).chain(view.bag);
    for (index, row) in rows.enumerate() {
        let at = origin + Vec2::new(5.0, HEADER + ROW * index as f32);
        rectangle(
            out,
            at,
            Vec2::new(WIDTH - 10.0, ROW - 2.0),
            [0.067, 0.084, 0.11],
        );
        let label = if index == 0 { view.hand_label } else { "" };
        let prefix = (!label.is_empty())
            .then_some([' ', ' '])
            .into_iter()
            .flatten();
        line(
            at + Vec2::new(5.0, 6.0),
            label
                .chars()
                .chain(prefix)
                .chain(row.icon)
                .chain([' '])
                .chain(row.name.chars()),
            28,
            out,
        );
    }
    line(
        origin + Vec2::new(10.0, HEADER + ROW * (BAG_SLOTS + 1) as f32 + 6.0),
        view.hand_stats.chars(),
        28,
        out,
    );
}

pub struct SkillView<'a> {
    pub name: &'a str,
    pub status: &'a str,
    pub progress: Option<f32>,
    pub refusal: Option<&'a str>,
}

pub fn draw_skill(view: SkillView<'_>, size: Vec2, out: &mut Vec<GlyphInstance>) {
    let at = Vec2::new(12.0, (size.y - 134.0).max(0.0));
    rectangle(out, at, Vec2::new(260.0, 52.0), PANEL);
    line(
        at + Vec2::new(9.0, 7.0),
        ['1', ' '].into_iter().chain(view.name.chars()),
        30,
        out,
    );
    line(
        at + Vec2::new(9.0, 21.0),
        view.refusal.unwrap_or(view.status).chars(),
        30,
        out,
    );
    if let Some(progress) = view.progress {
        let bar = at + Vec2::new(9.0, 37.0);
        rectangle(out, bar, Vec2::new(242.0, 5.0), [0.16, 0.20, 0.25]);
        let width = progress.clamp(0.0, 1.0) * 242.0;
        if width > 0.0 {
            rectangle(out, bar, Vec2::new(width, 5.0), [0.25, 0.72, 0.94]);
        }
    }
}

pub struct SkillLabels {
    pub ready: String,
    pub aiming: String,
    pub pending: String,
    pub casting: String,
    pub cooldown: String,
    pub inventory: String,
    pub hand: String,
    pub empty: String,
    attack: String,
    interval: String,
    reach: String,
    language: Language,
    refusals: Vec<(&'static str, String)>,
}

const REFUSAL_KEYS: [&str; 23] = [
    "denial-dead",
    "denial-busy",
    "denial-cooldown",
    "denial-ground",
    "denial-range",
    "denial-full",
    "denial-stale-item",
    "denial-drop-owner",
    "denial-interrupted",
    "denial-unavailable",
    "denial-queue",
    "denial-no-cast",
    "denial-equipment-requirements",
    "denial-invalid-promotion",
    "denial-class-level",
    "denial-read-only-attribute",
    "denial-no-attribute-points",
    "denial-ineligible-hand",
    "denial-unknown-passive",
    "denial-passive-rank",
    "denial-passive-learned",
    "denial-passive-class",
    "denial-no-skill-points",
];

impl SkillLabels {
    pub fn read(catalogs: &Catalogs, language: Language) -> Result<Self, String> {
        let text = |key| catalogs.text(language, key, &[]);
        Ok(Self {
            ready: text("skill-ready")?,
            aiming: text("skill-aiming")?,
            pending: text("skill-pending")?,
            casting: text("skill-casting")?,
            cooldown: text("skill-cooldown")?,
            inventory: text("inventory-title")?,
            hand: text("inventory-hand")?,
            empty: text("inventory-empty")?,
            attack: text("inventory-attack")?,
            interval: text("inventory-interval")?,
            reach: text("inventory-reach")?,
            language,
            refusals: REFUSAL_KEYS
                .into_iter()
                .map(|key| text(key).map(|value| (key, value)))
                .collect::<Result<_, _>>()?,
        })
    }

    pub fn hand_stats(&self, hand: HandStats) -> String {
        if hand.interval_ticks == 0 {
            return String::new();
        }
        let seconds = hand.interval_ticks as f64 / f64::from(rol_sim::TICKS_PER_SECOND);
        let seconds = self.decimal(format!("{seconds:.2}"));
        let reach = self.decimal(format!("{:.1}", hand.edge_reach));
        format!(
            "{} {}  {} {}s  {} {}m",
            self.attack, hand.attack, self.interval, seconds, self.reach, reach
        )
    }

    fn decimal(&self, value: String) -> String {
        match self.language {
            Language::English => value,
            Language::BrazilianPortuguese => value.replace('.', ","),
        }
    }

    pub fn denial(&self, reason: CommandRefusal) -> &str {
        let key = match reason {
            CommandRefusal::Dead => "denial-dead",
            CommandRefusal::Casting | CommandRefusal::PickupPending => "denial-busy",
            CommandRefusal::CoolingDown => "denial-cooldown",
            CommandRefusal::InvalidGround
            | CommandRefusal::GoalWithoutGround
            | CommandRefusal::GoalOutsideRegion => "denial-ground",
            CommandRefusal::CastOutOfReach
            | CommandRefusal::TargetTooFar
            | CommandRefusal::GoalTooFar => "denial-range",
            CommandRefusal::BagFull | CommandRefusal::MoneyLimit => "denial-full",
            CommandRefusal::ItemNotInBag | CommandRefusal::ItemNotInHand => "denial-stale-item",
            CommandRefusal::NotDropOwner => "denial-drop-owner",
            CommandRefusal::PickupInterrupted => "denial-interrupted",
            CommandRefusal::ActionQueueFull | CommandRefusal::TickTooFarAhead => "denial-queue",
            CommandRefusal::NoCast => "denial-no-cast",
            CommandRefusal::EquipmentRequirements => "denial-equipment-requirements",
            CommandRefusal::UnknownClass | CommandRefusal::InvalidPromotion => {
                "denial-invalid-promotion"
            }
            CommandRefusal::LevelRequired => "denial-class-level",
            CommandRefusal::ReadOnlyAttribute => "denial-read-only-attribute",
            CommandRefusal::NoAttributePoints => "denial-no-attribute-points",
            CommandRefusal::IneligibleHand => "denial-ineligible-hand",
            CommandRefusal::UnknownPassive => "denial-unknown-passive",
            CommandRefusal::InvalidPassiveRank => "denial-passive-rank",
            CommandRefusal::PassiveAlreadyLearned => "denial-passive-learned",
            CommandRefusal::PassiveClassRequired => "denial-passive-class",
            CommandRefusal::NoSkillPoints => "denial-no-skill-points",
            _ => "denial-unavailable",
        };
        self.refusals
            .iter()
            .find(|(id, _)| *id == key)
            .map_or("", |(_, label)| label)
    }
}
