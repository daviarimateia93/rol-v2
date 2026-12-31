//! The bilingual skill and equipment views. Input uses the same panel rectangles as drawing.

use glam::Vec2;
use rol_protocol::{BAG_SLOTS, CommandRefusal, EffectKind, HandStats};

use super::localization::{Catalogs, Language};
use super::target::{line, rectangle};
use crate::render::text::GlyphInstance;

const WIDTH: f32 = 324.0;
const HEADER: f32 = 28.0;
const ROW: f32 = 22.0;
const QUANTITY_X: f32 = 170.0;
const ACTION_X: f32 = 222.0;
const DISCARD_X: f32 = 269.0;
const PANEL: [f32; 3] = [0.025, 0.034, 0.047];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EquipmentSlot {
    MainHand,
    Bag(usize),
    Loaded(rol_protocol::AmmoCategory),
    Discard(usize),
    InspectHand,
    InspectBag(usize),
    Upgrade(UpgradeButton),
    Confirm,
    Cancel,
    ConfirmUpgrade,
    CancelUpgrade,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpgradeButton {
    Refine,
    Socket,
    Repair,
}

impl UpgradeButton {
    pub const ALL: [Self; 3] = [Self::Refine, Self::Socket, Self::Repair];
}

pub struct EquipmentDetail<'a> {
    pub lines: [&'a str; 3],
    pub actions: [bool; 3],
    pub prompt: Option<&'a [String; 3]>,
}

#[derive(Clone, Copy)]
pub struct InventoryRow<'a> {
    pub name: &'a str,
    pub icon: Option<char>,
    pub quantity: Option<u16>,
    pub action: Option<&'a str>,
    pub details: &'a str,
    pub remaining_ticks: u64,
}

pub struct InventoryView<'a> {
    pub labels: &'a SkillLabels,
    pub title: &'a str,
    pub hand_label: &'a str,
    pub hand: InventoryRow<'a>,
    pub bag: [InventoryRow<'a>; BAG_SLOTS],
    pub loaded: [InventoryRow<'a>; 2],
    pub hand_stats: &'a str,
    pub discard_name: Option<&'a str>,
    pub equipment: Option<EquipmentDetail<'a>>,
}

const STACK_ROWS: usize = BAG_SLOTS + 3;
const FOOTER_ROWS: usize = 5;
const INSPECT_X: f32 = 157.0;

fn inventory_width(size: Vec2) -> f32 {
    if size.x < 900.0 { 244.0 } else { WIDTH }
}

pub(super) fn inventory_reserved_width(size: Vec2) -> f32 {
    inventory_width(size) + 12.0
}

fn inventory_origin(size: Vec2) -> Vec2 {
    Vec2::new(
        (size.x - inventory_reserved_width(size)).max(0.0),
        (size.y - inventory_height(size) - 8.0).clamp(0.0, 70.0),
    )
}

fn row_height(size: Vec2) -> f32 {
    ((size.y - HEADER - 14.0) / (STACK_ROWS + FOOTER_ROWS) as f32).clamp(11.0, ROW)
}

fn inventory_height(size: Vec2) -> f32 {
    HEADER + row_height(size) * (STACK_ROWS + FOOTER_ROWS) as f32 + 6.0
}

/// Outer Some captures the gesture even on an inactive region of the panel.
pub fn inventory_hit(cursor: Vec2, size: Vec2) -> Option<Option<EquipmentSlot>> {
    let local = cursor - inventory_origin(size);
    let width = inventory_width(size);
    if !local.cmpge(Vec2::ZERO).all() || local.x >= width || local.y >= inventory_height(size) {
        return None;
    }
    let x = local.x * WIDTH / width;
    let row = (local.y - HEADER) / row_height(size);
    if row < 0.0 {
        return Some(None);
    }
    let row = row as usize;
    let slot = match row {
        0 if (INSPECT_X..ACTION_X).contains(&x) => Some(EquipmentSlot::InspectHand),
        0 => Some(EquipmentSlot::MainHand),
        row if row <= BAG_SLOTS => Some(if x >= DISCARD_X {
            EquipmentSlot::Discard(row - 1)
        } else if (INSPECT_X..ACTION_X).contains(&x) {
            EquipmentSlot::InspectBag(row - 1)
        } else {
            EquipmentSlot::Bag(row - 1)
        }),
        row if row == BAG_SLOTS + 1 => {
            Some(EquipmentSlot::Loaded(rol_protocol::AmmoCategory::Arrow))
        }
        row if row == BAG_SLOTS + 2 => {
            Some(EquipmentSlot::Loaded(rol_protocol::AmmoCategory::Shell))
        }
        row if row == STACK_ROWS + 2 => Some(if x < WIDTH / 2.0 {
            EquipmentSlot::Confirm
        } else {
            EquipmentSlot::Cancel
        }),
        row if row == STACK_ROWS + 3 => Some(if x < WIDTH / 2.0 {
            EquipmentSlot::ConfirmUpgrade
        } else {
            EquipmentSlot::CancelUpgrade
        }),
        row if row == STACK_ROWS + 4 => UpgradeButton::ALL
            .get((x * 3.0 / WIDTH) as usize)
            .copied()
            .map(EquipmentSlot::Upgrade),
        _ => None,
    };
    Some(slot)
}

#[cfg(test)]
pub fn inventory_slot_center(slot: EquipmentSlot, size: Vec2) -> Vec2 {
    let (x, row) = match slot {
        EquipmentSlot::MainHand => (24.0, 0),
        EquipmentSlot::InspectHand => (INSPECT_X + 12.0, 0),
        EquipmentSlot::InspectBag(index) => (INSPECT_X + 12.0, index + 1),
        EquipmentSlot::Upgrade(button) => {
            ((button as usize as f32 + 0.5) * WIDTH / 3.0, STACK_ROWS + 4)
        }
        EquipmentSlot::Bag(index) => (24.0, index + 1),
        EquipmentSlot::Loaded(category) => (24.0, BAG_SLOTS + 1 + category.index()),
        EquipmentSlot::Discard(index) => (DISCARD_X + 12.0, index + 1),
        EquipmentSlot::Confirm => (24.0, STACK_ROWS + 2),
        EquipmentSlot::Cancel => (WIDTH / 2.0 + 24.0, STACK_ROWS + 2),
        EquipmentSlot::ConfirmUpgrade => (24.0, STACK_ROWS + 3),
        EquipmentSlot::CancelUpgrade => (WIDTH / 2.0 + 24.0, STACK_ROWS + 3),
    };
    inventory_origin(size)
        + Vec2::new(
            x * inventory_width(size) / WIDTH,
            HEADER + row_height(size) * (row as f32 + 0.5),
        )
}

#[cfg(test)]
pub fn inventory_quantity_point(slot: EquipmentSlot, size: Vec2) -> Vec2 {
    let width = inventory_width(size);
    inventory_slot_center(slot, size) + Vec2::new(5.0 + (QUANTITY_X - 16.0) * width / WIDTH, 0.0)
}

#[cfg(test)]
pub fn inventory_attack_point(size: Vec2) -> Vec2 {
    inventory_origin(size) + Vec2::new(58.0, HEADER + row_height(size) * STACK_ROWS as f32 + 9.0)
}

#[test]
fn inventory_input_matches_displayed_entries() {
    for size in [
        Vec2::new(800.0, 400.0),
        Vec2::new(768.0, 480.0),
        Vec2::new(1920.0, 1080.0),
    ] {
        for slot in [
            EquipmentSlot::MainHand,
            EquipmentSlot::Bag(0),
            EquipmentSlot::Bag(BAG_SLOTS - 1),
            EquipmentSlot::Loaded(rol_protocol::AmmoCategory::Arrow),
            EquipmentSlot::Loaded(rol_protocol::AmmoCategory::Shell),
            EquipmentSlot::Discard(BAG_SLOTS - 1),
            EquipmentSlot::Confirm,
            EquipmentSlot::Cancel,
            EquipmentSlot::ConfirmUpgrade,
            EquipmentSlot::CancelUpgrade,
            EquipmentSlot::Upgrade(UpgradeButton::Repair),
        ] {
            let point = inventory_slot_center(slot, size);
            assert!(point.cmplt(size).all());
            assert_eq!(inventory_hit(point, size), Some(Some(slot)));
        }
        assert_eq!(
            inventory_hit(inventory_origin(size) + Vec2::ONE, size),
            Some(None)
        );
        assert_eq!(inventory_hit(Vec2::ZERO, size), None);
    }
}

pub fn draw_inventory(view: InventoryView<'_>, size: Vec2, out: &mut Vec<GlyphInstance>) {
    let origin = inventory_origin(size);
    let row_height = row_height(size);
    let width = inventory_width(size);
    let x = |at| at * width / WIDTH;
    rectangle(out, origin, Vec2::new(width, inventory_height(size)), PANEL);
    line(origin + Vec2::new(8.0, 9.0), view.title.chars(), 38, out);
    let rows = std::iter::once(view.hand)
        .chain(view.bag)
        .chain(view.loaded);
    for (index, row) in rows.enumerate() {
        let at = origin + Vec2::new(5.0, HEADER + row_height * index as f32);
        rectangle(
            out,
            at,
            Vec2::new(width - 10.0, row_height - 2.0),
            [0.067, 0.084, 0.11],
        );
        let label = match index {
            0 => view.hand_label,
            index if index == BAG_SLOTS + 1 && row.quantity.is_none() => &view.labels.arrow_slot,
            index if index == BAG_SLOTS + 2 && row.quantity.is_none() => &view.labels.shell_slot,
            _ => "",
        };
        let prefix = (!label.is_empty())
            .then_some([' ', ' '])
            .into_iter()
            .flatten();
        let name = label
            .chars()
            .chain(prefix)
            .chain(row.icon)
            .chain(row.name.chars());
        let text_start = out.len();
        let text_height = row_height.max(20.0);
        let second_line = !row.details.is_empty();
        line(
            at + Vec2::new(
                5.0,
                if second_line {
                    2.0
                } else {
                    (text_height - 8.0) * 0.5
                },
            ),
            name,
            (x(if row.quantity.is_none() { 145.0 } else { 162.0 }) / 8.0) as usize,
            out,
        );
        if let Some(quantity) = row.quantity {
            line(
                at + Vec2::new(x(QUANTITY_X), 3.0),
                std::iter::once('×').chain(decimal_digits(u64::from(quantity))),
                5,
                out,
            );
        }
        if row.remaining_ticks > 0 {
            let remaining = row.remaining_ticks / u64::from(rol_sim::TICKS_PER_SECOND);
            line(
                at + Vec2::new(x(ACTION_X), 3.0),
                (remaining == 0)
                    .then_some('<')
                    .into_iter()
                    .chain(decimal_digits(remaining.max(1)))
                    .chain(['s']),
                4,
                out,
            );
        } else if let Some(action) = row.action {
            line(at + Vec2::new(x(ACTION_X), 3.0), action.chars(), 4, out);
        }
        if row.quantity.is_none() && row.action.is_some() {
            line(
                at + Vec2::new(x(INSPECT_X + 4.0), 3.0),
                view.labels.inspect.chars(),
                5,
                out,
            );
        }
        if (1..=BAG_SLOTS).contains(&index) && (row.action.is_some() || row.quantity.is_some()) {
            line(
                at + Vec2::new(x(268.0), 3.0),
                view.labels.discard.chars(),
                6,
                out,
            );
        }
        if second_line {
            line(
                at + Vec2::new(5.0, 12.0),
                row.details.chars(),
                ((width - 14.0) / 8.0) as usize,
                out,
            );
        }
        // Keep both text lines inside the row when the window is short.
        let vertical_scale = row_height / text_height;
        for glyph in &mut out[text_start..] {
            glyph.position[1] = at.y + (glyph.position[1] - at.y) * vertical_scale;
            glyph.size[1] *= vertical_scale;
        }
    }
    let footer = origin + Vec2::new(10.0, HEADER + row_height * STACK_ROWS as f32 + 6.0);
    let footer_columns = ((width - 20.0) / 8.0) as usize;
    let prompt = if let Some(name) = view.discard_name {
        Some(([view.labels.discard_prompt.as_str(), name, ""], 2))
    } else {
        view.equipment
            .as_ref()
            .and_then(|detail| detail.prompt)
            .map(|lines| (lines.each_ref().map(String::as_str), 3))
    };
    if let Some((lines, buttons)) = prompt {
        for (index, label) in lines.into_iter().take(buttons).enumerate() {
            line(
                footer + Vec2::new(0.0, row_height * index as f32),
                label.chars(),
                footer_columns,
                out,
            );
        }
        let button_columns = ((width / 2.0 - 10.0) / 8.0) as usize;
        for (index, label) in [&view.labels.confirm, &view.labels.cancel]
            .into_iter()
            .enumerate()
        {
            line(
                footer + Vec2::new(index as f32 * width / 2.0, row_height * buttons as f32),
                label.chars(),
                button_columns,
                out,
            );
        }
    } else {
        line(footer, view.hand_stats.chars(), footer_columns, out);
        if let Some(detail) = view.equipment {
            for (index, label) in detail.lines.into_iter().enumerate() {
                line(
                    footer + Vec2::new(0.0, row_height * (index + 1) as f32),
                    label.chars(),
                    footer_columns,
                    out,
                );
            }
            for (index, button) in detail.actions.into_iter().enumerate() {
                if button {
                    let x = index as f32 * width / 3.0;
                    line(
                        footer + Vec2::new(x, row_height * 4.0),
                        view.labels.upgrade[index].chars(),
                        ((width / 3.0 - 10.0) / 8.0) as usize,
                        out,
                    );
                }
            }
        }
    }
}

pub fn draw_ammunition(
    label: &str,
    quantity: Option<u16>,
    size: Vec2,
    out: &mut Vec<GlyphInstance>,
) {
    let origin = Vec2::new((size.x - 240.0).max(0.0), (size.y - 32.0).max(0.0));
    rectangle(out, origin, Vec2::new(228.0, 20.0), PANEL);
    let suffix = quantity.into_iter().flat_map(|value| {
        [' ', ' ', '×']
            .into_iter()
            .chain(decimal_digits(u64::from(value)))
    });
    line(
        origin + Vec2::new(6.0, 6.0),
        label.chars().chain(suffix),
        27,
        out,
    );
}

fn decimal_digits(mut value: u64) -> impl Iterator<Item = char> {
    let mut digits = ['0'; 20];
    let mut start = digits.len();
    loop {
        start -= 1;
        digits[start] = char::from(b'0' + (value % 10) as u8);
        value /= 10;
        if value == 0 {
            return digits.into_iter().skip(start);
        }
    }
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
    pub arrow_slot: String,
    pub shell_slot: String,
    pub ammo_empty: String,
    pub use_item: String,
    pub load: String,
    pub unload: String,
    pub equip: String,
    pub inspect: String,
    pub upgrade: [String; 3],
    pub condition: String,
    pub broken: String,
    pub no_socket: String,
    pub empty_socket: String,
    pub gem_permanent: String,
    pub attack_short: String,
    pub hit_short: String,
    pub failure_grade: String,
    pub coins: String,
    pub upgrade_outcome: [String; 4],
    pub discard: String,
    pub discard_prompt: String,
    pub confirm: String,
    pub cancel: String,
    attack: String,
    interval: String,
    reach: String,
    language: Language,
    refusals: Vec<(&'static str, String)>,
}

const REFUSAL_KEYS: &[&str] = &[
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
    "denial-no-ammunition",
    "denial-ammunition-full",
    "denial-resource-full",
    "denial-already-recovering",
    "denial-broken-weapon",
    "denial-refining-cap",
    "denial-insufficient-material",
    "denial-insufficient-coins",
    "denial-socket-unavailable",
    "denial-incompatible-gem",
    "denial-full-condition",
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
            arrow_slot: text("inventory-arrows")?,
            shell_slot: text("inventory-shells")?,
            ammo_empty: text("denial-no-ammunition")?,
            use_item: text("inventory-use")?,
            load: text("inventory-load")?,
            unload: text("inventory-unload")?,
            equip: text("inventory-equip")?,
            inspect: text("equipment-inspect")?,
            upgrade: [
                text("equipment-refine")?,
                text("equipment-socket")?,
                text("equipment-repair")?,
            ],
            condition: text("equipment-condition")?,
            broken: text("equipment-broken")?,
            no_socket: text("equipment-no-socket")?,
            empty_socket: text("equipment-empty-socket")?,
            gem_permanent: text("equipment-gem-permanent")?,
            attack_short: text("equipment-attack-short")?,
            hit_short: text("equipment-hit-short")?,
            failure_grade: text("equipment-failure-grade")?,
            coins: text("hud-coins")?,
            upgrade_outcome: [
                text("equipment-refined")?,
                text("equipment-refine-failed")?,
                text("equipment-socketed")?,
                text("equipment-repaired")?,
            ],
            discard: text("inventory-discard")?,
            discard_prompt: text("inventory-discard-prompt")?,
            confirm: text("inventory-confirm")?,
            cancel: text("inventory-cancel")?,
            attack: text("inventory-attack")?,
            interval: text("inventory-interval")?,
            reach: text("inventory-reach")?,
            language,
            refusals: REFUSAL_KEYS
                .iter()
                .copied()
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

    pub fn decimal(&self, value: String) -> String {
        match self.language {
            Language::English => value,
            Language::BrazilianPortuguese => value.replace('.', ","),
        }
    }

    pub fn denial(&self, reason: CommandRefusal) -> &str {
        let key = match reason {
            CommandRefusal::BrokenWeapon => "denial-broken-weapon",
            CommandRefusal::StaleEquipment => "denial-stale-item",
            CommandRefusal::GradeCap => "denial-refining-cap",
            CommandRefusal::InsufficientMaterial => "denial-insufficient-material",
            CommandRefusal::InsufficientCoins => "denial-insufficient-coins",
            CommandRefusal::SocketUnavailable => "denial-socket-unavailable",
            CommandRefusal::IncompatibleGem => "denial-incompatible-gem",
            CommandRefusal::FullCondition => "denial-full-condition",
            CommandRefusal::Dead => "denial-dead",
            CommandRefusal::Casting | CommandRefusal::PickupPending => "denial-busy",
            CommandRefusal::CoolingDown | CommandRefusal::ItemCoolingDown => "denial-cooldown",
            CommandRefusal::GlobalCooldown => "denial-global-cooldown",
            CommandRefusal::InsufficientMana => "denial-mana",
            CommandRefusal::InvalidSkillTarget => "denial-skill-target",
            CommandRefusal::TargetDead => "denial-target-dead",
            CommandRefusal::TargetInvulnerable => "denial-target-invulnerable",
            CommandRefusal::RangedTerrainBlocked => "denial-ranged-terrain",
            CommandRefusal::NoAmmunition => "denial-no-ammunition",
            CommandRefusal::AmmunitionFull => "denial-ammunition-full",
            CommandRefusal::ResourceFull => "denial-resource-full",
            CommandRefusal::AlreadyRecovering => "denial-already-recovering",
            CommandRefusal::InvalidGround
            | CommandRefusal::GoalWithoutGround
            | CommandRefusal::GoalOutsideRegion => "denial-ground",
            CommandRefusal::CastOutOfReach
            | CommandRefusal::TargetTooFar
            | CommandRefusal::GoalTooFar => "denial-range",
            CommandRefusal::BagFull | CommandRefusal::MoneyLimit => "denial-full",
            CommandRefusal::ItemNotInBag
            | CommandRefusal::ItemNotInHand
            | CommandRefusal::StaleBagEntry => "denial-stale-item",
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
