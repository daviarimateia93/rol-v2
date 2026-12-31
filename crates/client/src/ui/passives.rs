//! Skill book presentation from the owner revision and localized catalog descriptions.

use std::collections::BTreeMap;

use glam::Vec2;
use rol_protocol::{
    Action, CommandOutcome, CommandRefusal, PASSIVE_SLOTS, PassiveState, ProgressionState,
};

use super::localization::{Catalogs, Language};
use super::skills::inventory_reserved_width;
use super::target::{line, rectangle};
use crate::render::text::GlyphInstance;

const WIDTH: f32 = 384.0;
const HEADER: f32 = 35.0;
const ROW: f32 = 55.0;
const HEIGHT: f32 = HEADER + PASSIVE_SLOTS as f32 * ROW + 25.0;
const PANEL: [f32; 3] = [0.025, 0.034, 0.047];

struct RankDisplay {
    effect: String,
    purchase: String,
}

struct Entry {
    name: String,
    requirements: String,
    ranks: [RankDisplay; 2],
}

pub struct SkillBook {
    entries: BTreeMap<u16, Entry>,
    title: String,
    points: String,
    rank: String,
    active: String,
    inactive: String,
    unlearned: String,
    learned: String,
    casting: String,
    dead: String,
}

pub struct SkillBookView<'a> {
    pub book: &'a SkillBook,
    pub state: ProgressionState,
    pub feedback: Option<CommandOutcome>,
    pub denial: Option<&'a str>,
}

impl SkillBook {
    pub fn read(
        tables: &rol_data::Tables,
        catalogs: &Catalogs,
        language: Language,
    ) -> Result<Self, String> {
        let text = |key| catalogs.text(language, key, &[]);
        let mut entries = BTreeMap::new();
        for passive in tables.passives() {
            let class = passive.class_line.and_then(|line| {
                tables
                    .progression()
                    .classes
                    .iter()
                    .find(|class| class.id == line)
            });
            let class = class.map_or_else(|| text("passive-shared"), |class| text(&class.name))?;
            let requirements = match passive.weapon {
                None => class,
                Some(family) => {
                    let weapon = text(match family {
                        rol_data::WeaponFamily::Waystaff => "weapon-family-waystaff",
                        rol_data::WeaponFamily::LightBlade => "weapon-family-light-blade",
                        rol_data::WeaponFamily::Bow => "weapon-family-bow",
                        rol_data::WeaponFamily::Crossbow => "weapon-family-crossbow",
                        rol_data::WeaponFamily::Launcher => "weapon-family-launcher",
                    })?;
                    format!("{class} / {weapon}")
                }
            };
            let display_rank = |rank: rol_data::PassiveRank| {
                let effect = effect_text(catalogs, language, rank.effect)?;
                let purchase = catalogs.text(
                    language,
                    "passive-purchase",
                    &[
                        ("cost", &rank.cost.to_string()),
                        ("level", &rank.minimum_level.to_string()),
                    ],
                )?;
                Ok::<_, String>(RankDisplay { effect, purchase })
            };
            entries.insert(
                passive.id,
                Entry {
                    name: text(&passive.name)?,
                    requirements,
                    ranks: [
                        display_rank(passive.ranks[0])?,
                        display_rank(passive.ranks[1])?,
                    ],
                },
            );
        }
        Ok(Self {
            entries,
            title: text("passive-book-title")?,
            points: text("character-skill-points")?,
            rank: text("passive-rank")?,
            active: text("passive-active")?,
            inactive: text("passive-inactive")?,
            unlearned: text("passive-unlearned")?,
            learned: text("passive-learned")?,
            casting: text("passive-denial-casting")?,
            dead: text("passive-denial-dead")?,
        })
    }

    pub fn denial(&self, reason: CommandRefusal) -> Option<&str> {
        match reason {
            CommandRefusal::Casting => Some(&self.casting),
            CommandRefusal::Dead => Some(&self.dead),
            _ => None,
        }
    }
}

fn effect_text(
    catalogs: &Catalogs,
    language: Language,
    effect: rol_data::PassiveEffect,
) -> Result<String, String> {
    use rol_data::{PassiveEffect, ScalingPrimary};
    match effect {
        PassiveEffect::FlatAttack(value) => catalogs.text(
            language,
            "passive-flat-attack",
            &[("value", &value.to_string())],
        ),
        PassiveEffect::SpeedTenths(value) => {
            let separator = if language == Language::BrazilianPortuguese {
                ','
            } else {
                '.'
            };
            let value = format!("{}{separator}{}", value / 10, value % 10);
            catalogs.text(language, "passive-speed", &[("value", &value)])
        }
        PassiveEffect::ScaledAttack(primary, value) => {
            let primary = catalogs.text(
                language,
                match primary {
                    ScalingPrimary::Strength => "attribute-strength",
                    ScalingPrimary::Dexterity => "attribute-dexterity",
                    ScalingPrimary::Intelligence => "attribute-intelligence",
                    ScalingPrimary::Concentration => "attribute-concentration",
                    ScalingPrimary::Charm => "attribute-charm",
                    ScalingPrimary::Sense => "attribute-sense",
                },
                &[],
            )?;
            catalogs.text(
                language,
                "passive-scaled-attack",
                &[("value", &value.to_string()), ("primary", &primary)],
            )
        }
    }
}

fn origin(size: Vec2) -> Vec2 {
    Vec2::new(
        ((size.x - WIDTH) * 0.5)
            .min(size.x - inventory_reserved_width(size) - WIDTH)
            .max(0.0),
        68.0_f32.min((size.y - HEIGHT).max(0.0)),
    )
}

pub fn skill_book_hit(cursor: Vec2, size: Vec2, state: ProgressionState) -> Option<Option<Action>> {
    let local = cursor - origin(size);
    if !local.cmpge(Vec2::ZERO).all() || local.x >= WIDTH || local.y >= HEIGHT {
        return None;
    }
    let row = (local.y - HEADER) / ROW;
    Some(if row < 0.0 {
        None
    } else {
        state
            .passives
            .get(row as usize)
            .copied()
            .flatten()
            .filter(|passive| passive.can_buy && passive.rank < 2)
            .map(|passive| Action::LearnPassive {
                skill: passive.skill,
                rank: passive.rank + 1,
            })
    })
}

pub fn draw_skill_book(view: SkillBookView<'_>, size: Vec2, out: &mut Vec<GlyphInstance>) {
    let at = origin(size);
    let book = view.book;
    rectangle(out, at, Vec2::new(WIDTH, HEIGHT), PANEL);
    line(
        at + Vec2::new(8.0, 7.0),
        format!("{} [U]", book.title).chars(),
        46,
        out,
    );
    line(
        at + Vec2::new(8.0, 21.0),
        format!("{} {}", book.points, view.state.skill_points).chars(),
        46,
        out,
    );
    for (index, state) in view.state.passives.into_iter().enumerate() {
        if let Some(state) = state
            && let Some(entry) = book.entries.get(&state.skill)
        {
            let row = at + Vec2::new(5.0, HEADER + index as f32 * ROW);
            draw_entry(book, entry, state, row, out);
        }
    }
    if let Some(feedback) = view.feedback {
        let message = match feedback {
            CommandOutcome::Applied { .. } | CommandOutcome::Equipment { .. } => {
                book.learned.as_str()
            }
            CommandOutcome::Refused(_) => view.denial.unwrap_or_default(),
        };
        line(at + Vec2::new(8.0, HEIGHT - 17.0), message.chars(), 46, out);
    }
}

fn draw_entry(
    book: &SkillBook,
    entry: &Entry,
    state: PassiveState,
    at: Vec2,
    out: &mut Vec<GlyphInstance>,
) {
    let color = if state.can_buy {
        [0.076, 0.145, 0.18]
    } else {
        [0.067, 0.084, 0.11]
    };
    rectangle(out, at, Vec2::new(WIDTH - 10.0, ROW - 2.0), color);
    let status = match (state.rank, state.active) {
        (0, _) => &book.unlearned,
        (_, true) => &book.active,
        (_, false) => &book.inactive,
    };
    line(
        at + Vec2::new(5.0, 4.0),
        format!("{}  {} {}  {status}", entry.name, book.rank, state.rank).chars(),
        46,
        out,
    );
    if let Some(rank) = entry.ranks.get(usize::from(state.rank.saturating_sub(1))) {
        line(at + Vec2::new(5.0, 15.0), rank.effect.chars(), 46, out);
    }
    line(
        at + Vec2::new(5.0, 25.0),
        entry.requirements.chars(),
        46,
        out,
    );
    if let Some(next) = entry.ranks.get(usize::from(state.rank)) {
        line(at + Vec2::new(5.0, 35.0), next.purchase.chars(), 46, out);
        if state.rank > 0 {
            line(at + Vec2::new(5.0, 45.0), next.effect.chars(), 46, out);
        }
    }
}
