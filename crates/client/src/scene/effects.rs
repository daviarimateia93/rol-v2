//! Decodes authored visuals, tracks emitter lifetimes and extracts a bounded particle batch.

use std::collections::BTreeMap;

use glam::{Vec2, Vec3};
use serde::Deserialize;

use super::animated_actors::MotionEvent;
use super::lod::Frustum;
use crate::render::particles::{EmitterInstance, MAX_EMITTERS, MAX_PARTICLES, MAX_SPRITE_PIXELS};
use crate::render::{TerrainDecal, Viewpoint};

mod casting;
pub use casting::{CastTimeline, CastVisual};

const MAX_TIMELINE_EMITTERS: usize = 8;
const MAX_DEFINITIONS: usize = 128;
// Leave headroom in a half-float channel even if every selected spark overlaps.
const MAX_INTENSITY: f32 = 12.0;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    version: u32,
    melee: String,
    indicator: String,
    effects: Vec<NamedEffect>,
    #[serde(default)]
    skills: Vec<SkillVisualSource>,
    #[serde(default)]
    equipment: Vec<EquipmentVisual>,
    #[serde(default)]
    empty_hand: ClipBinding,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipBinding {
    pub clip: String,
    pub marker: String,
}

impl Default for ClipBinding {
    fn default() -> Self {
        Self {
            clip: "Attack".to_owned(),
            marker: "impact".to_owned(),
        }
    }
}

impl ClipBinding {
    pub fn resolve<'a>(
        &self,
        character: &'a rol_cooked::character::CookedCharacter,
    ) -> Option<(&'a rol_cooked::character::Clip, f64)> {
        let clip = character
            .clips
            .iter()
            .find(|clip| clip.source_name == self.clip)?;
        let marker = clip
            .markers
            .iter()
            .find(|marker| marker.name == self.marker)?;
        Some((clip, f64::from(marker.time)))
    }

    fn valid(&self) -> bool {
        [&self.clip, &self.marker]
            .into_iter()
            .all(|name| !name.is_empty() && name.len() <= 80 && !name.chars().any(char::is_control))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SkillVisualSource {
    id: u16,
    windup: String,
    completion: String,
    warning: String,
    cast: ClipBinding,
}

pub struct SkillVisual {
    pub windup: Burst,
    pub completion: Burst,
    pub warning: TerrainDecal,
    pub cast: ClipBinding,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EquipmentVisual {
    pub id: u16,
    pub icon_id: u16,
    pub icon: char,
    pub asset: String,
    pub attack: ClipBinding,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NamedEffect {
    key: String,
    visual: Visual,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
enum Visual {
    Burst {
        defender_height: f32,
        emitters: Vec<Emitter>,
    },
    Ground {
        radius: f32,
        half_width: f32,
        color: [f32; 3],
        fill: f32,
    },
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Emitter {
    delay: f32,
    lifetime: f32,
    count: u32,
    color: [f32; 3],
    intensity: f32,
    diameter: f32,
    speed: f32,
    gravity: f32,
}

pub struct Burst {
    pub defender_height: f32,
    emitters: Vec<Emitter>,
}

pub struct EffectCatalog {
    pub melee: Burst,
    pub indicator: TerrainDecal,
    pub skills: BTreeMap<u16, SkillVisual>,
    pub equipment: BTreeMap<u16, EquipmentVisual>,
    pub empty_hand: ClipBinding,
}

impl EffectCatalog {
    pub fn decode(name: &str, bytes: &[u8]) -> Result<Self, String> {
        let source: Source =
            ron::de::from_bytes(bytes).map_err(|error| format!("{name}: {error}"))?;
        let invalid = |field: &str| format!("{name}: invalid {field}");
        if source.version != 1 {
            return Err(format!("{name}: unsupported version {}", source.version));
        }
        if source.effects.len() > MAX_DEFINITIONS {
            return Err(invalid("effects count"));
        }
        let mut effects = BTreeMap::new();
        for NamedEffect { key, visual } in source.effects {
            if !valid_key(&key) || effects.contains_key(&key) {
                return Err(invalid(&format!("effect key {key:?}")));
            }
            let validate = |issue| invalid(&format!("{key}.{issue}"));
            match &visual {
                Visual::Burst {
                    defender_height,
                    emitters,
                } => {
                    if !(0.0..=4.0).contains(defender_height) {
                        return Err(validate("defender_height"));
                    }
                    if emitters.is_empty() || emitters.len() > MAX_TIMELINE_EMITTERS {
                        return Err(validate("emitters count"));
                    }
                    for (index, emitter) in emitters.iter().enumerate() {
                        if let Some(field) = emitter.invalid_field() {
                            return Err(invalid(&format!("{key}.emitters[{index}].{field}")));
                        }
                    }
                }
                Visual::Ground {
                    radius,
                    half_width,
                    color,
                    fill,
                } => {
                    if !positive_at_most(*radius, 32.0) {
                        return Err(validate("radius"));
                    }
                    if !positive_at_most(*half_width, *radius * 0.5) {
                        return Err(validate("half_width"));
                    }
                    if !regular_color(*color) {
                        return Err(validate("color"));
                    }
                    if !(0.0..=1.0).contains(fill) {
                        return Err(validate("fill"));
                    }
                }
            }
            effects.insert(key, visual);
        }
        let burst = |key: &str| match effects.get(key) {
            Some(Visual::Burst {
                defender_height,
                emitters,
            }) => Ok(Burst {
                defender_height: *defender_height,
                emitters: emitters.clone(),
            }),
            _ => Err(invalid(&format!("burst reference {key:?}"))),
        };
        let ground = |key: &str| match effects.get(key) {
            Some(Visual::Ground {
                radius,
                half_width,
                color,
                fill,
            }) => Ok(TerrainDecal {
                center: Vec2::ZERO,
                radius: *radius,
                half_width: *half_width,
                color: Vec3::from_array(*color),
                fill: *fill,
            }),
            _ => Err(invalid(&format!("ground effect reference {key:?}"))),
        };
        let melee = burst(&source.melee).map_err(|_| invalid("melee effect reference"))?;
        let indicator =
            ground(&source.indicator).map_err(|_| invalid("indicator effect reference"))?;
        let mut skills = BTreeMap::new();
        for skill in source.skills {
            if skill.id == 0 || !skill.cast.valid() || skills.contains_key(&skill.id) {
                return Err(invalid(&format!("skill visual {}", skill.id)));
            }
            skills.insert(
                skill.id,
                SkillVisual {
                    windup: burst(&skill.windup)?,
                    completion: burst(&skill.completion)?,
                    warning: ground(&skill.warning)?,
                    cast: skill.cast,
                },
            );
        }
        let mut equipment = BTreeMap::new();
        for visual in source.equipment {
            if visual.id == 0
                || visual.icon_id == 0
                || !visual.icon.is_ascii_graphic()
                || !valid_key(&visual.asset)
                || visual.asset.contains('/')
                || !visual.attack.valid()
                || equipment.contains_key(&visual.id)
            {
                return Err(invalid(&format!("equipment visual {}", visual.id)));
            }
            equipment.insert(visual.id, visual);
        }
        if !source.empty_hand.valid() {
            return Err(invalid("empty hand clip binding"));
        }
        Ok(Self {
            melee,
            indicator,
            skills,
            equipment,
            empty_hand: source.empty_hand,
        })
    }

    pub fn validate_tables(&self, tables: &rol_data::Tables, source: &str) -> Result<(), String> {
        for skill in tables.skills() {
            if !self.skills.contains_key(&skill.id) {
                return Err(format!(
                    "{source}: missing visual binding for skill {}",
                    skill.id
                ));
            }
        }
        for item in tables.items() {
            if !self
                .equipment
                .get(&item.visual_id)
                .is_some_and(|visual| visual.icon_id == item.icon_id)
            {
                return Err(format!(
                    "{source}: missing appearance or icon for item {}",
                    item.id
                ));
            }
        }
        Ok(())
    }
}

fn valid_key(key: &str) -> bool {
    key.len() <= 80
        && key.split('/').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        })
}

fn positive_at_most(value: f32, max: f32) -> bool {
    value > 0.0 && value <= max
}

fn regular_color(color: [f32; 3]) -> bool {
    color.into_iter().all(|value| (0.0..=1.0).contains(&value))
}

impl Emitter {
    fn invalid_field(self) -> Option<&'static str> {
        [
            ("delay", (0.0..=2.0).contains(&self.delay)),
            ("lifetime", positive_at_most(self.lifetime, 2.0)),
            ("count", (1..=MAX_PARTICLES).contains(&self.count)),
            ("color", regular_color(self.color)),
            ("intensity", positive_at_most(self.intensity, MAX_INTENSITY)),
            ("diameter", positive_at_most(self.diameter, 2.0)),
            ("speed", (0.0..=16.0).contains(&self.speed)),
            ("gravity", (0.0..=32.0).contains(&self.gravity)),
        ]
        .into_iter()
        .find_map(|(field, valid)| (!valid).then_some(field))
    }
}

#[derive(Clone, Copy)]
struct LiveEmitter {
    cast_windup: Option<u64>,
    effect: u64,
    position: Vec3,
    start: f64,
    seed: u32,
    participants: [Option<u64>; 2],
    source: Emitter,
}

#[derive(Clone, Copy, Default)]
pub struct EffectAudience {
    pub own: Option<u64>,
    pub target: Option<u64>,
}

impl EffectAudience {
    pub(super) fn priority(self, participants: [Option<u64>; 2]) -> u8 {
        if self.own.is_some() && participants.contains(&self.own) {
            0
        } else if self.target.is_some() && participants.contains(&self.target) {
            1
        } else {
            2
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct EffectStats {
    pub expired: usize,
    pub culled: usize,
    pub requested_emitters: usize,
    pub requested_particles: u32,
    pub visible_effects: usize,
    pub selected_emitters: usize,
    pub selected_particles: u32,
    pub drawn_effects: usize,
    pub reduced: usize,
    pub dropped: usize,
    pub projected_pixels: f64,
}

#[derive(Default)]
pub struct Effects {
    next_effect: u64,
    live: Vec<LiveEmitter>,
    order: Vec<(u8, usize)>,
    drawn: Vec<EmitterInstance>,
    stats: EffectStats,
}

impl Effects {
    pub fn contacts(
        &mut self,
        burst: &Burst,
        events: &[MotionEvent],
        now: f64,
        feet: impl Fn(u64) -> Option<Vec3>,
        hand: impl Fn(u64) -> Option<Vec3>,
    ) {
        for &event in events {
            let MotionEvent::Contact {
                attacker,
                defender,
                tick,
                ..
            } = event
            else {
                continue;
            };
            if let Some(position) = feet(defender)
                .map(|feet| feet + Vec3::Y * burst.defender_height)
                .or_else(|| hand(attacker))
            {
                let seed = (attacker.rotate_left(13) ^ defender.rotate_left(7) ^ tick) as u32;
                self.burst(burst, position, now, [Some(attacker), Some(defender)], seed);
            }
        }
    }

    pub fn burst(
        &mut self,
        burst: &Burst,
        position: Vec3,
        time: f64,
        actors: [Option<u64>; 2],
        seed: u32,
    ) {
        self.start_burst(burst, position, time, actors, seed, None);
    }

    fn start_burst(
        &mut self,
        burst: &Burst,
        position: Vec3,
        time: f64,
        actors: [Option<u64>; 2],
        seed: u32,
        cast_windup: Option<u64>,
    ) {
        let effect = self.next_effect;
        self.next_effect += 1;
        self.live.extend(
            burst
                .emitters
                .iter()
                .enumerate()
                .map(|(index, &source)| LiveEmitter {
                    effect,
                    cast_windup,
                    position,
                    start: time + f64::from(source.delay),
                    seed: seed.wrapping_add((index as u32).wrapping_mul(0x9e37_79b9)),
                    participants: actors,
                    source,
                }),
        );
    }

    pub fn casts(&mut self, catalog: &EffectCatalog, visuals: &[CastVisual], now: f64) {
        for &visual in visuals {
            let (cast, age, windup) = match visual {
                CastVisual::Stop(execution) => {
                    self.live
                        .retain(|emitter| emitter.cast_windup != Some(execution));
                    continue;
                }
                CastVisual::Windup { cast, age } => (cast, age, true),
                CastVisual::Resolve { cast, age } => (cast, age, false),
            };
            let Some(look) = catalog.skills.get(&cast.skill) else {
                continue;
            };
            let burst = if windup {
                &look.windup
            } else {
                &look.completion
            };
            if burst
                .emitters
                .iter()
                .any(|source| age < f64::from(source.delay + source.lifetime))
            {
                let at = Vec3::new(
                    cast.epicenter.x,
                    cast.epicenter.y + burst.defender_height,
                    cast.epicenter.z,
                );
                self.start_burst(
                    burst,
                    at,
                    now - age,
                    [Some(cast.caster), None],
                    cast.execution as u32,
                    windup.then_some(cast.execution),
                );
            }
        }
    }

    pub fn extract(
        &mut self,
        now: f64,
        view: &Viewpoint,
        size: Vec2,
        frustum: &Frustum,
        audience: EffectAudience,
    ) {
        self.stats = EffectStats::default();
        let prior = self.live.len();
        self.live
            .retain(|emitter| now < emitter.start + f64::from(emitter.source.lifetime));
        self.stats.expired = prior - self.live.len();
        self.order.clear();
        self.drawn.clear();
        let mut last_visible = None;
        for (index, emitter) in self.live.iter().enumerate() {
            if now < emitter.start {
                continue;
            }
            let bound = Vec3::splat(emitter.bound());
            if !frustum.intersects(emitter.position - bound, emitter.position + bound) {
                self.stats.culled += 1;
                continue;
            }
            self.stats.requested_emitters += 1;
            self.stats.requested_particles += emitter.source.count;
            if last_visible != Some(emitter.effect) {
                self.stats.visible_effects += 1;
                last_visible = Some(emitter.effect);
            }
            self.order
                .push((audience.priority(emitter.participants), index));
        }
        self.order.sort_unstable();
        let lens = view.projection(size.x / size.y).y_axis.y * size.y * 0.5;
        let mut last_drawn = None;
        for &(_, index) in &self.order {
            let emitter = self.live[index];
            let authored = emitter.source.count;
            let remaining = MAX_PARTICLES - self.stats.selected_particles;
            let low = authored.div_ceil(4);
            let count = if self.drawn.len() >= MAX_EMITTERS {
                0
            } else if authored <= remaining {
                authored
            } else if low <= remaining {
                low
            } else {
                0
            };
            if count == 0 {
                self.stats.dropped += 1;
                continue;
            }
            self.stats.reduced += usize::from(count != authored);
            self.stats.selected_particles += count;
            if last_drawn != Some(emitter.effect) {
                self.stats.drawn_effects += 1;
                last_drawn = Some(emitter.effect);
            }
            let depth = view.forward.dot(emitter.position - view.eye) - emitter.bound();
            let diameter = (emitter.source.diameter * lens / depth.max(0.1)).min(MAX_SPRITE_PIXELS);
            self.stats.projected_pixels += f64::from(count) * f64::from(diameter * diameter);
            self.drawn.push(emitter.instance(now, count));
        }
        self.stats.selected_emitters = self.drawn.len();
    }

    pub fn emitters(&self) -> &[EmitterInstance] {
        &self.drawn
    }

    pub fn stats(&self) -> EffectStats {
        self.stats
    }
}

impl LiveEmitter {
    fn bound(self) -> f32 {
        let visual = self.source;
        visual.diameter * 0.5
            + visual.speed * visual.lifetime
            + 0.5 * visual.gravity * visual.lifetime * visual.lifetime
    }

    fn instance(self, now: f64, count: u32) -> EmitterInstance {
        let visual = self.source;
        EmitterInstance {
            position: self.position,
            age: (now - self.start) as f32,
            color: Vec3::from_array(visual.color),
            intensity: visual.intensity,
            lifetime: visual.lifetime,
            diameter: visual.diameter,
            speed: visual.speed,
            gravity: visual.gravity,
            seed: self.seed,
            count,
        }
    }
}

/// Fifty fixed impact sites in five rows inside the animated crowd's lanes.
pub const CROWD_EFFECT_COUNT: usize = 50;
pub const CROWD_EFFECT_PERIOD: f64 = 0.48;
#[cfg(test)]
pub const CROWD_EFFECT_SAMPLE: f64 = 0.15;
pub const CROWD_EFFECT_STAGGER: f64 = 0.001;

pub fn crowd_anchors(
    crowd: super::animated_actors::Crowd,
    ground: &impl rol_world::Ground,
    height: f32,
) -> Option<[Vec3; CROWD_EFFECT_COUNT]> {
    let across = Vec2::new(crowd.forward.y, -crowd.forward.x);
    let mut positions = [Vec3::ZERO; CROWD_EFFECT_COUNT];
    for (index, position) in positions.iter_mut().enumerate() {
        let row = (index / 10) as f32;
        let lane = (index % 10) as f32 - 4.5;
        let at = crowd.center + crowd.forward * (17.0 + row * 2.0) + across * (lane * 1.55);
        *position = Vec3::new(at.x, ground.height(at.x, at.y)? + height, at.y);
    }
    Some(positions)
}

pub fn seed_crowd_effects(
    effects: &mut Effects,
    burst: &Burst,
    sites: &[Vec3; CROWD_EFFECT_COUNT],
    start: f64,
    cycle: u64,
) {
    for (index, &position) in sites.iter().enumerate() {
        let offset = (index % 11) as f64 * CROWD_EFFECT_STAGGER;
        let seed = (cycle as u32).wrapping_mul(101).wrapping_add(index as u32);
        effects.burst(
            burst,
            position,
            start + offset,
            [Some(index as u64), None],
            seed,
        );
    }
}

pub const CROWD_EFFECT_AUDIENCE: EffectAudience = EffectAudience {
    own: Some(0),
    target: Some(9),
};

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = include_str!("../../../../assets/effects/catalog.ron");
    const SIZE: Vec2 = Vec2::new(1280.0, 720.0);

    fn view() -> Viewpoint {
        Viewpoint {
            eye: Vec3::ZERO,
            forward: Vec3::NEG_Z,
            vertical_fov: 0.9,
        }
    }

    #[test]
    fn effect_definitions_validate_and_select_by_key() {
        let decode = |source: &str| EffectCatalog::decode("catalog.ron", source.as_bytes());
        let original = decode(SOURCE).unwrap_or_else(|error| panic!("{error}"));
        let changed = decode(&SOURCE.replace("count: 14", "count: 22"))
            .unwrap_or_else(|error| panic!("{error}"));
        let extract = |catalog: &EffectCatalog| {
            let mut effects = Effects::default();
            effects.burst(&catalog.melee, Vec3::new(0.0, 0.0, -3.0), 0.0, [None; 2], 9);
            effects.extract(
                0.0,
                &view(),
                SIZE,
                &Frustum::of_view(&view(), SIZE.x / SIZE.y),
                EffectAudience::default(),
            );
            effects.emitters()[0].count
        };
        assert_eq!((extract(&original), extract(&changed)), (14, 22));
        assert_eq!(original.indicator.radius, 2.8);
        for (old, new, field) in [
            ("version: 1", "version: 2", "version"),
            (
                "key: \"combat/melee-impact\"",
                "key: \"../invalid\"",
                "effect key",
            ),
            (
                "melee: \"combat/melee-impact\"",
                "melee: \"combat/missing\"",
                "melee effect reference",
            ),
            ("delay: 0.0,", "delay: NaN,", "delay"),
            ("lifetime: 0.26", "lifetime: -0.26", "lifetime"),
            ("count: 14", "count: 9000", "count"),
            ("intensity: 7.0", "intensity: 64.0", "intensity"),
        ] {
            let error = decode(&SOURCE.replace(old, new))
                .err()
                .expect("the catalog is invalid");
            assert!(
                error.contains("catalog.ron") && error.contains(field),
                "{error}"
            );
        }
    }

    #[test]
    fn effect_selection_enforces_priority_and_budget() {
        let catalog = EffectCatalog::decode("catalog.ron", SOURCE.as_bytes())
            .unwrap_or_else(|error| panic!("{error}"));
        let mut effects = Effects::default();
        let view = view();
        let frustum = Frustum::of_view(&view, SIZE.x / SIZE.y);
        let position = Vec3::new(0.0, 0.0, -5.0);
        effects.burst(&catalog.melee, position, 0.0, [None; 2], 55);
        effects.extract(0.1, &view, SIZE, &frustum, EffectAudience::default());
        assert_eq!(effects.stats().requested_emitters, 2);
        assert_eq!(effects.stats().drawn_effects, 1);
        assert_eq!(effects.stats().selected_particles, 22);
        for seed in 0..70 {
            effects.burst(&catalog.melee, position, 0.0, [Some(10), None], seed);
        }
        let mut large = catalog.melee;
        large.emitters.truncate(1);
        large.emitters[0].count = 3_000;
        effects.burst(&large, position, 0.02, [Some(2), None], 100);
        large.emitters[0].count = 1_600;
        effects.burst(&large, position, 0.0, [Some(1), None], 101);
        let audience = EffectAudience {
            own: Some(2),
            target: Some(1),
        };
        effects.extract(0.1, &view, SIZE, &frustum, audience);
        let drawn = effects.emitters().to_vec();
        assert_eq!((drawn[0].seed, drawn[0].count), (100, 3_000));
        assert_eq!((drawn[1].seed, drawn[1].count), (101, 400));
        assert!(effects.stats().reduced > 0 && effects.stats().dropped > 0);
        assert!(effects.stats().selected_particles <= MAX_PARTICLES);
        assert!(drawn.len() <= MAX_EMITTERS);
        effects.extract(0.1, &view, SIZE, &frustum, audience);
        assert_eq!(effects.emitters(), drawn);
        let swapped = EffectAudience {
            own: audience.target,
            target: audience.own,
        };
        effects.extract(0.1, &view, SIZE, &frustum, swapped);
        let now_high = effects.emitters()[0];
        assert_eq!(
            (now_high.seed, now_high.count, now_high.age),
            (101, 1_600, drawn[1].age)
        );
        effects.extract(1.0, &view, SIZE, &frustum, audience);
        assert!(effects.emitters().is_empty());
        assert!(effects.stats().expired > 0);
    }
}
