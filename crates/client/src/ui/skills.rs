//! The bilingual skill and equipment views. Input uses the same panel rectangles as drawing.

use glam::Vec2;
use rol_protocol::{BAG_SLOTS, CommandRefusal, EffectKind, HandStats};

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

pub struct SkillSlot<'a> {
    pub name: &'a str,
    pub status: &'a str,
    pub progress: Option<f32>,
}

#[derive(Clone, Copy)]
pub struct EffectView<'a> {
    pub kind: EffectKind,
    pub name: &'a str,
    pub ticks: u64,
}

pub struct SkillView<'a> {
    pub name: &'a str,
    pub status: &'a str,
    pub progress: Option<f32>,
    pub refusal: Option<&'a str>,
    pub others: [Option<SkillSlot<'a>>; 3],
    pub mana: Option<(&'a str, u16, u16)>,
    pub effects: [Option<EffectView<'a>>; 3],
}

const SKILL_WIDTH: f32 = 260.0;
const ACTIVE_ROW: f32 = 31.0;
const PRIMARY_HEIGHT: f32 = 52.0;
const SKILL_HEIGHT: f32 = PRIMARY_HEIGHT + 3.0 * ACTIVE_ROW;
const MANA_ROW: f32 = 23.0;
const NOTICE_ROW: f32 = 21.0;
const EFFECT_SIZE: Vec2 = Vec2::new(158.0, 16.0);
const EFFECT_STEP: f32 = 18.0;

fn skill_origin(size: Vec2) -> Vec2 {
    Vec2::new(12.0, (size.y - 82.0 - SKILL_HEIGHT).max(0.0))
}

fn skill_status_height(view: &SkillView<'_>) -> f32 {
    let mana = if view.mana.is_some() { MANA_ROW } else { 0.0 };
    let notice = if view.refusal.is_some() {
        NOTICE_ROW
    } else {
        0.0
    };
    mana + notice
}

fn skill_effect_origin(view: &SkillView<'_>, origin: Vec2) -> Vec2 {
    let rows = view.effects.iter().flatten().count() as f32;
    origin - Vec2::Y * (skill_status_height(view) + (EFFECT_STEP + 2.0) * rows)
}

fn effect_rows_contain(cursor: Vec2, origin: Vec2, rows: [Option<EffectView<'_>>; 3]) -> bool {
    rows.into_iter().flatten().enumerate().any(|(index, _)| {
        let offset = cursor - origin - Vec2::Y * EFFECT_STEP * index as f32;
        offset.cmpge(Vec2::ZERO).all() && offset.cmplt(EFFECT_SIZE).all()
    })
}

pub fn skill_panel_contains(view: &SkillView<'_>, cursor: Vec2, size: Vec2) -> bool {
    let origin = skill_origin(size);
    let offset = cursor - origin;
    ((0.0..SKILL_WIDTH).contains(&offset.x)
        && (-skill_status_height(view)..SKILL_HEIGHT).contains(&offset.y))
        || effect_rows_contain(cursor, skill_effect_origin(view, origin), view.effects)
}

pub fn draw_effect_rows(
    rows: [Option<EffectView<'_>>; 3],
    mut at: Vec2,
    out: &mut Vec<GlyphInstance>,
) {
    for row in rows.into_iter().flatten() {
        let color = match row.kind {
            EffectKind::Haste => [0.14, 0.48, 0.59],
            EffectKind::Slow => [0.38, 0.30, 0.56],
            EffectKind::Poison => [0.25, 0.44, 0.20],
        };
        rectangle(out, at, EFFECT_SIZE, PANEL);
        rectangle(out, at, Vec2::new(3.0, EFFECT_SIZE.y), color);
        let seconds = row.ticks.div_ceil(u64::from(rol_sim::TICKS_PER_SECOND));
        let time = format!(" {seconds}s");
        line(
            at + Vec2::new(8.0, 4.0),
            row.name.chars().chain(time.chars()),
            18,
            out,
        );
        at.y += EFFECT_STEP;
    }
}

fn target_effect_origin(size: Vec2) -> Vec2 {
    Vec2::new((size.x - 240.0).max(0.0), 62.0)
}

pub fn target_effects_contain(rows: [Option<EffectView<'_>>; 3], cursor: Vec2, size: Vec2) -> bool {
    effect_rows_contain(cursor, target_effect_origin(size), rows)
}

pub fn draw_target_effects(
    rows: [Option<EffectView<'_>>; 3],
    size: Vec2,
    out: &mut Vec<GlyphInstance>,
) {
    draw_effect_rows(rows, target_effect_origin(size), out);
}

pub fn draw_skill(view: SkillView<'_>, size: Vec2, out: &mut Vec<GlyphInstance>) {
    let at = skill_origin(size);
    let mut top = at;
    for (index, slot) in view.others.iter().enumerate() {
        let Some(slot) = slot else { continue };
        let row = at + Vec2::Y * (PRIMARY_HEIGHT + ACTIVE_ROW * index as f32);
        rectangle(out, row, Vec2::new(SKILL_WIDTH, ACTIVE_ROW - 2.0), PANEL);
        let key = char::from(b'2' + index as u8);
        line(
            row + Vec2::new(9.0, 4.0),
            [key, ' '].into_iter().chain(slot.name.chars()),
            30,
            out,
        );
        line(row + Vec2::new(9.0, 16.0), slot.status.chars(), 29, out);
        if let Some(progress) = slot.progress {
            draw_progress(row + Vec2::new(171.0, 17.0), 80.0, progress, out);
        }
    }
    if let Some((label, current, capacity)) = view.mana {
        top.y -= MANA_ROW;
        rectangle(out, top, Vec2::new(SKILL_WIDTH, 21.0), PANEL);
        let amount = format!(" {current}/{capacity}");
        line(
            top + Vec2::new(9.0, 6.0),
            label.chars().chain(amount.chars()),
            18,
            out,
        );
        draw_progress(
            top + Vec2::new(154.0, 7.0),
            97.0,
            f32::from(current) / f32::from(capacity),
            out,
        );
    }
    if let Some(notice) = view.refusal {
        top.y -= NOTICE_ROW;
        rectangle(out, top, Vec2::new(SKILL_WIDTH, 19.0), PANEL);
        line(top + Vec2::new(9.0, 5.0), notice.chars(), 30, out);
    }
    draw_effect_rows(view.effects, skill_effect_origin(&view, at), out);
    rectangle(out, at, Vec2::new(SKILL_WIDTH, PRIMARY_HEIGHT - 2.0), PANEL);
    line(
        at + Vec2::new(9.0, 7.0),
        ['1', ' '].into_iter().chain(view.name.chars()),
        30,
        out,
    );
    line(at + Vec2::new(9.0, 21.0), view.status.chars(), 30, out);
    if let Some(progress) = view.progress {
        draw_progress(at + Vec2::new(9.0, 37.0), 242.0, progress, out);
    }
}

fn draw_progress(at: Vec2, width: f32, progress: f32, out: &mut Vec<GlyphInstance>) {
    rectangle(out, at, Vec2::new(width, 5.0), [0.16, 0.20, 0.25]);
    let width = progress.clamp(0.0, 1.0) * width;
    if width > 0.0 {
        rectangle(out, at, Vec2::new(width, 5.0), [0.25, 0.72, 0.94]);
    }
}

pub struct SkillLabels {
    pub ready: String,
    pub aiming: String,
    pub pending: String,
    pub casting: String,
    pub cooldown: String,
    pub shared: String,
    pub mana: String,
    pub cancelled: String,
    effects: [String; 3],
    pub inventory: String,
    pub hand: String,
    pub empty: String,
    attack: String,
    interval: String,
    reach: String,
    language: Language,
    refusals: Vec<(&'static str, String)>,
}

const REFUSAL_KEYS: [&str; 29] = [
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
    "denial-global-cooldown",
    "denial-mana",
    "denial-skill-target",
    "denial-target-dead",
    "denial-target-invulnerable",
    "denial-ranged-terrain",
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
            shared: text("skill-shared-cooldown")?,
            mana: text("hud-mana")?,
            cancelled: text("skill-cancelled")?,
            effects: [
                text("effect-haste")?,
                text("effect-slow")?,
                text("effect-poison")?,
            ],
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

    pub fn effect_name(&self, kind: EffectKind) -> &str {
        &self.effects[kind as usize]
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
            CommandRefusal::GlobalCooldown => "denial-global-cooldown",
            CommandRefusal::InsufficientMana => "denial-mana",
            CommandRefusal::InvalidSkillTarget => "denial-skill-target",
            CommandRefusal::TargetDead => "denial-target-dead",
            CommandRefusal::TargetInvulnerable => "denial-target-invulnerable",
            CommandRefusal::RangedTerrainBlocked => "denial-ranged-terrain",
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_effect_rows_capture_hud_clicks() {
        let size = Vec2::new(980.0, 610.0);
        let haste = EffectView {
            kind: EffectKind::Haste,
            name: "Haste",
            ticks: 60,
        };
        let mut view = SkillView {
            name: "Ground Burst",
            status: "Ready",
            progress: None,
            refusal: Some("Cast cancelled"),
            others: [None, None, None],
            mana: Some(("Mana", 18, 24)),
            effects: [Some(haste), None, None],
        };

        let own_effect = Vec2::new(25.0, 327.0);
        let target_effect = Vec2::new(750.0, 70.0);
        assert!(skill_panel_contains(&view, own_effect, size));
        assert!(target_effects_contain(view.effects, target_effect, size));
        assert!(!target_effects_contain(
            view.effects,
            target_effect + Vec2::Y * EFFECT_STEP,
            size,
        ));

        view.effects = [None; 3];
        assert!(!skill_panel_contains(&view, own_effect, size));
        assert!(!target_effects_contain(view.effects, target_effect, size));
    }
}
