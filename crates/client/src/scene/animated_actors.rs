//! Persistent presentation state for visible actors. Per-frame indices are offsets into
//! extracted palettes, independent of actor ids on the wire.

use std::collections::{BTreeMap, VecDeque};
use std::f32::consts::{PI, TAU};

use glam::{Vec2, Vec3};
use rol_cooked::character::{Clip, IMPACT_MARKER, Role};
use rol_world::Ground;

use super::animation::{CharacterAssets, CharacterVisual, PlacedMesh, Pose, camera_hides_own};
use super::batch::MeshBatchBuilder;
use super::lod::Frustum;
use crate::render::skin::JointMatrix;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Player,
    Mossback,
    Guard,
}

#[derive(Clone, Copy)]
pub struct ActorVisualInput {
    pub id: u64,
    pub look: Look,
    pub feet: Vec3,
    pub facing: Vec2,
    pub alive: bool,
    pub predicted: bool,
    pub discontinuity: u64,
}

#[derive(Clone, Copy)]
pub enum MotionEvent {
    Reset(u64),
    Swing {
        attacker: u64,
        defender: u64,
        tick: u64,
    },
    Contact {
        attacker: u64,
        defender: u64,
        tick: u64,
    },
}

#[derive(Clone, Copy)]
pub struct VisualTime {
    pub own: u64,
    pub remote_tick: f64,
    pub own_vitality_tick: f64,
    pub elapsed: f64,
    pub delta: f32,
}

#[derive(Clone, Copy)]
struct Swing {
    tick: u64,
    defender: u64,
}

struct Actor {
    pose: Pose,
    seen: bool,
    placed: bool,
    look: Look,
    feet: Vec3,
    yaw: f32,
    desired_facing: Vec2,
    reported_facing: Vec2,
    travel: f64,
    discontinuity: u64,
    started_dying: Option<f64>,
    swings: VecDeque<Swing>,
    contact: Option<(u64, f64)>,
    marker_clip: Option<(Role, Option<u64>)>,
    markers: Markers,
}

impl Actor {
    fn new(input: ActorVisualInput) -> Self {
        Self {
            pose: Pose::default(),
            seen: false,
            placed: false,
            look: input.look,
            feet: input.feet,
            yaw: yaw(input.facing),
            desired_facing: input.facing,
            reported_facing: input.facing,
            travel: 0.0,
            discontinuity: input.discontinuity,
            started_dying: None,
            swings: VecDeque::new(),
            contact: None,
            marker_clip: None,
            markers: Markers::default(),
        }
    }

    fn event(&mut self, event: MotionEvent, elapsed: f64, attack: &Clip) {
        match event {
            MotionEvent::Reset(_) => {
                self.placed = false;
                self.travel = 0.0;
                self.started_dying = None;
                self.swings.clear();
                self.contact = None;
                self.marker_clip = None;
                self.markers = Markers::default();
            }
            MotionEvent::Swing { tick, defender, .. } => {
                self.swings.push_back(Swing { tick, defender })
            }
            MotionEvent::Contact { attacker, tick, .. } => {
                self.swings.retain(|swing| swing.tick > tick);
                self.contact = Some((tick, elapsed));
                self.advance_markers(
                    attacker,
                    Role::Attack,
                    Some(tick),
                    attack,
                    impact_time(attack),
                );
            }
        }
    }

    fn place(
        &mut self,
        input: ActorVisualInput,
        time: VisualTime,
        visual: &CharacterVisual,
        palettes: &mut Vec<JointMatrix>,
    ) -> PlacedMesh {
        let travel = input.feet - std::mem::replace(&mut self.feet, input.feet);
        let travel = Vec2::new(travel.x, travel.z);
        let previous = std::mem::replace(&mut self.discontinuity, input.discontinuity);
        let jumped = !std::mem::replace(&mut self.placed, true) || previous != input.discontinuity;
        let walking = !jumped && (0.0001..=2.0).contains(&travel.length());
        self.travel = if walking {
            self.travel + f64::from(travel.length())
        } else {
            0.0
        };
        if jumped || self.reported_facing != input.facing || !input.predicted {
            self.desired_facing = input.facing;
        }
        self.reported_facing = input.facing;
        if input.predicted && walking {
            self.desired_facing = travel;
        }
        let goal = yaw(self.desired_facing);
        if jumped {
            self.yaw = goal;
        } else {
            let difference = (goal - self.yaw + PI).rem_euclid(TAU) - PI;
            self.yaw = (self.yaw + difference * (1.0 - (-time.delta * 18.0).exp())).rem_euclid(TAU);
        }
        let (role, attack, elapsed) = if !input.alive {
            self.swings.clear();
            self.contact = None;
            let start = self.started_dying.get_or_insert(time.elapsed);
            (Role::Death, None, time.elapsed - *start)
        } else {
            self.started_dying = None;
            if let Some((tick, phase)) = self.swing(time, visual.asset.clip(Role::Attack)) {
                (Role::Attack, Some(tick), phase)
            } else if walking {
                (
                    Role::Walk,
                    None,
                    self.travel / f64::from(visual.asset.walk_stride)
                        * f64::from(visual.asset.clip(Role::Walk).duration),
                )
            } else {
                let elapsed = if self.marker_clip == Some((Role::Idle, None)) {
                    self.markers.elapsed.unwrap_or(0.0) + f64::from(time.delta)
                } else {
                    0.0
                };
                (Role::Idle, None, elapsed)
            }
        };
        let clip = visual.asset.clip(role);
        let duration = f64::from(clip.duration);
        let looping = matches!(role, Role::Idle | Role::Walk);
        let sample = if looping {
            elapsed.rem_euclid(duration)
        } else {
            elapsed.min(duration)
        };
        self.advance_markers(input.id, role, attack, clip, elapsed);
        self.pose.sample(&visual.asset, role, sample as f32);
        visual.place(&self.pose, input.feet, self.yaw, palettes)
    }

    fn advance_markers(
        &mut self,
        id: u64,
        role: Role,
        attack: Option<u64>,
        clip: &Clip,
        elapsed: f64,
    ) {
        if self.marker_clip.replace((role, attack)) != Some((role, attack)) {
            self.markers = Markers::default();
        }
        self.markers.advance(
            clip,
            elapsed,
            matches!(role, Role::Idle | Role::Walk),
            |name| log::trace!("actor {id} animation marker {name}"),
        );
    }

    fn swing(&self, time: VisualTime, clip: &Clip) -> Option<(u64, f64)> {
        let impact = impact_time(clip);
        if let Some(swing) = self.swings.front() {
            let clock = if swing.defender == time.own {
                time.own_vitality_tick
            } else {
                time.remote_tick
            };
            let phase = impact + (clock - swing.tick as f64) / rol_sim::TICKS_PER_SECOND as f64;
            if phase >= 0.0 && impact > 0.0 {
                // Until Contact, a clock jump can advance the pose only up to the marker.
                let windup_end = f64::from((impact as f32).next_down());
                return Some((swing.tick, phase.min(windup_end)));
            }
        }
        if let Some((tick, contact)) = self.contact {
            let phase = impact + (time.elapsed - contact);
            if phase <= f64::from(clip.duration) {
                return Some((tick, phase));
            }
        }
        None
    }
}

fn impact_time(clip: &Clip) -> f64 {
    f64::from(
        clip.markers
            .iter()
            .find(|marker| marker.name == IMPACT_MARKER)
            .expect("checked attack impact")
            .time,
    )
}

fn yaw(facing: Vec2) -> f32 {
    facing.x.atan2(facing.y)
}

#[derive(Default)]
struct Markers {
    elapsed: Option<f64>,
}

impl Markers {
    fn advance(&mut self, clip: &Clip, time: f64, looping: bool, mut emit: impl FnMut(&str)) {
        let elapsed = self.elapsed.unwrap_or(-1.0);
        if elapsed >= time {
            return;
        }
        self.elapsed = Some(time);
        if clip.markers.is_empty() {
            return;
        }
        let cycle = f64::from(clip.duration);
        let first = if looping {
            (elapsed.max(0.0) / cycle).floor() as u64
        } else {
            0
        };
        let last = if looping {
            (time / cycle).floor() as u64
        } else {
            0
        };
        for iteration in first..=last {
            for marker in &clip.markers {
                let at = iteration as f64 * cycle + f64::from(marker.time);
                if elapsed < at && at <= time {
                    emit(&marker.name);
                }
            }
        }
    }
}

pub struct AnimatedActors {
    assets: CharacterAssets,
    actors: BTreeMap<u64, Actor>,
    frame: Vec<(u64, Look, PlacedMesh, Option<PlacedMesh>)>,
    palettes: Vec<JointMatrix>,
    own: u64,
    hidden: bool,
}

impl AnimatedActors {
    pub fn new(assets: CharacterAssets) -> Self {
        Self {
            assets,
            actors: BTreeMap::new(),
            frame: Vec::new(),
            palettes: Vec::new(),
            own: 0,
            hidden: false,
        }
    }

    pub fn aim_point(&self, feet: Vec3) -> Vec3 {
        feet + Vec3::Y * self.assets.player.camera_height
    }

    pub fn update(
        &mut self,
        inputs: &[ActorVisualInput],
        events: &[MotionEvent],
        time: VisualTime,
        distance: f32,
    ) {
        self.own = time.own;
        self.hidden = camera_hides_own(self.hidden, distance);
        self.frame.clear();
        self.palettes.clear();
        for input in inputs {
            let actor = self
                .actors
                .entry(input.id)
                .or_insert_with(|| Actor::new(*input));
            actor.seen = true;
            actor.look = input.look;
        }
        self.actors
            .retain(|_, actor| std::mem::take(&mut actor.seen));
        for &event in events {
            let id = match event {
                MotionEvent::Reset(id) => id,
                MotionEvent::Swing { attacker, .. } | MotionEvent::Contact { attacker, .. } => {
                    attacker
                }
            };
            if let Some(actor) = self.actors.get_mut(&id) {
                let clip = visual_for(&self.assets, actor.look)
                    .asset
                    .clip(Role::Attack);
                actor.event(event, time.elapsed, clip);
            }
        }
        for &input in inputs {
            let actor = self
                .actors
                .get_mut(&input.id)
                .expect("this actor is in the visible set");
            let visual = visual_for(&self.assets, input.look);
            let body = actor.place(input, time, visual, &mut self.palettes);
            let held = self
                .assets
                .held
                .as_ref()
                .filter(|_| input.look == Look::Player)
                .map(|(_, bounds)| body.attach(&actor.pose, visual.asset.hand, *bounds));
            self.frame.push((input.id, input.look, body, held));
        }
    }

    #[cfg(test)]
    pub fn playback(&self, id: u64) -> Option<(Role, f64)> {
        let actor = self.actors.get(&id)?;
        Some((actor.marker_clip?.0, actor.markers.elapsed?))
    }

    fn visible_body(&self, id: u64, frustum: &Frustum) -> Option<(Look, PlacedMesh)> {
        if id == self.own && self.hidden {
            return None;
        }
        let &(_, look, body, _) = self.frame.iter().find(|placed| placed.0 == id)?;
        frustum
            .intersects(body.bounds.0, body.bounds.1)
            .then_some((look, body))
    }

    pub fn effect_feet(&self, id: u64, frustum: &Frustum) -> Option<Vec3> {
        self.visible_body(id, frustum)?;
        self.actors.get(&id).map(|actor| actor.feet)
    }

    pub fn effect_hand(&self, id: u64, frustum: &Frustum) -> Option<Vec3> {
        let (look, body) = self.visible_body(id, frustum)?;
        let actor = self.actors.get(&id)?;
        Some(body.anchor_position(&actor.pose, visual_for(&self.assets, look).asset.hand))
    }

    pub fn palettes(&self) -> &[JointMatrix] {
        &self.palettes
    }

    pub fn highest_caster(&self) -> f32 {
        self.frame
            .iter()
            .flat_map(|(_, _, body, held)| std::iter::once(body).chain(held.as_ref()))
            .map(|mesh| mesh.bounds.1.y)
            .fold(f32::NEG_INFINITY, f32::max)
    }

    pub fn extract(&self, batch: &mut MeshBatchBuilder, frustum: &Frustum, main: bool) -> usize {
        let mut drawn = 0;
        for (id, look, body, held) in &self.frame {
            if main && self.hidden && *id == self.own {
                continue;
            }
            let body_visible = frustum.intersects(body.bounds.0, body.bounds.1);
            let held_visible =
                held.is_some_and(|item| frustum.intersects(item.bounds.0, item.bounds.1));
            drawn += usize::from(body_visible || held_visible);
            if body_visible {
                visual_for(&self.assets, *look)
                    .mesh
                    .push(batch, body.model, body.palette);
            }
            if held_visible && let (Some(item), Some((mesh, _))) = (held, &self.assets.held) {
                mesh.push(batch, item.model, 0);
            }
        }
        drawn
    }
}

fn visual_for(assets: &CharacterAssets, look: Look) -> &CharacterVisual {
    match look {
        Look::Player => &assets.player,
        Look::Mossback => &assets.monsters[0],
        Look::Guard => &assets.monsters[1],
    }
}

/// The stress scene's actors, arranged in lanes and walking at staggered speeds.
#[derive(Clone, Copy)]
pub struct Crowd {
    pub center: Vec2,
    pub forward: Vec2,
}

impl Crowd {
    pub const COUNT: usize = 200;

    pub fn place(self, ground: &impl Ground, time: f32, out: &mut Vec<ActorVisualInput>) {
        let across = Vec2::new(self.forward.y, -self.forward.x);
        out.extend((0..Self::COUNT).filter_map(|index| {
            let row = (index / 10) as f32;
            let lane = (index % 10) as f32 - 4.5;
            let speed = 0.65 + (index % 13) as f32 * 0.055;
            let phase = (time * speed + (index % 17) as f32 / 17.0 * 4.0).rem_euclid(4.0);
            let travel = 1.0 - (phase - 2.0).abs();
            let at = self.center
                + self.forward * (14.0 + row * 1.7)
                + across * (lane * 2.1 + travel * 0.8);
            let height = ground.height(at.x, at.y)?;
            let look = match index % 4 {
                0 => Look::Mossback,
                1 => Look::Guard,
                _ => Look::Player,
            };
            Some(ActorVisualInput {
                id: index as u64,
                look,
                feet: Vec3::new(at.x, height, at.y),
                facing: if phase < 2.0 { across } else { -across },
                alive: true,
                predicted: false,
                discontinuity: 0,
            })
        }));
    }
}

#[cfg(test)]
mod tests {
    use glam::Mat4;
    use rol_cooked::character::Marker;

    use super::*;
    use crate::render::MeshId;
    use crate::scene::animation::{MeshParts, tests::test_character};

    fn visual(asset: rol_cooked::character::CookedCharacter) -> CharacterVisual {
        CharacterVisual::new(
            asset,
            MeshParts {
                mesh: MeshId::from_index(0),
                materials: Vec::new(),
            },
        )
    }

    #[test]
    fn an_off_camera_defender_uses_the_visible_attackers_posed_hand() {
        use crate::scene::effects::{EffectCatalog, Effects};

        let body = || visual(test_character());
        let mut actors = AnimatedActors::new(CharacterAssets {
            player: body(),
            monsters: [body(), body()],
            held: None,
        });
        let attacker = input();
        let defender = ActorVisualInput {
            id: 2,
            feet: Vec3::X * 25.0,
            ..attacker
        };
        let view = crate::render::Viewpoint {
            eye: Vec3::new(0.0, 1.0, 8.0),
            forward: Vec3::NEG_Z,
            vertical_fov: 0.8,
        };
        let size = Vec2::new(800.0, 480.0);
        let frustum = Frustum::of_view(&view, size.x / size.y);
        let hit = MotionEvent::Contact {
            attacker: 1,
            defender: 2,
            tick: 40,
        };
        actors.update(&[attacker, defender], &[hit], time(40.0), 8.0);
        assert!(actors.actors.contains_key(&2));
        assert_eq!(actors.effect_feet(2, &frustum), None);
        let hand = actors.effect_hand(1, &frustum).expect("visible posed hand");
        assert_ne!(hand, attacker.feet);
        let catalog = EffectCatalog::decode(
            "catalog.ron",
            include_bytes!("../../../../assets/effects/catalog.ron"),
        )
        .unwrap_or_else(|error| panic!("{error}"));
        let mut effects = Effects::default();
        effects.contacts(
            &catalog.melee,
            &[hit],
            0.0,
            |id| actors.effect_feet(id, &frustum),
            |id| actors.effect_hand(id, &frustum),
        );
        effects.extract(0.0, &view, size, &frustum, Default::default());
        assert_eq!(effects.emitters()[0].position, hand);
    }

    fn time(tick: f64) -> VisualTime {
        VisualTime {
            own: 1,
            remote_tick: tick,
            own_vitality_tick: tick + 4.0,
            elapsed: tick / f64::from(rol_sim::TICKS_PER_SECOND),
            delta: 0.05,
        }
    }

    fn input() -> ActorVisualInput {
        ActorVisualInput {
            id: 1,
            look: Look::Player,
            feet: Vec3::ZERO,
            facing: Vec2::Y,
            alive: true,
            predicted: true,
            discontinuity: 0,
        }
    }

    #[test]
    fn clip_markers_fire_once_when_crossed() {
        let mut asset = test_character();
        let clip = &mut asset.clips[0];
        let marker = |name: &str, time| Marker {
            name: name.into(),
            time,
        };
        clip.markers = vec![
            marker("start", 0.0),
            marker(IMPACT_MARKER, 0.5),
            marker("sound", 0.5),
            marker("end", 1.0),
        ];
        let mut cursor = Markers::default();
        let mut seen = Vec::new();
        for time in [0.0, 0.25, 0.5, 0.5, 0.4, 1.75, 2.0] {
            cursor.advance(clip, time, true, |name| seen.push(name.to_owned()));
        }
        assert_eq!(
            seen,
            [
                "start", "impact", "sound", "end", "start", "impact", "sound", "end", "start"
            ]
        );

        let visual = visual(asset);
        let input = input();
        let mut actor = Actor::new(input);
        actor.event(
            MotionEvent::Swing {
                attacker: 1,
                defender: 2,
                tick: 40,
            },
            0.0,
            visual.asset.clip(Role::Attack),
        );
        actor.place(input, time(38.0), &visual, &mut Vec::new());
        assert_eq!(actor.marker_clip, Some((Role::Attack, Some(40))));
        actor.event(MotionEvent::Reset(1), 2.0, visual.asset.clip(Role::Attack));
        assert_eq!(actor.marker_clip, None);
        assert_eq!(actor.markers.elapsed, None);
        actor.place(input, time(41.0), &visual, &mut Vec::new());
        assert_eq!(actor.marker_clip, Some((Role::Idle, None)));
        assert_eq!(actor.markers.elapsed, Some(0.0));
    }

    #[test]
    fn attack_role_uses_the_clip_selected_by_cooked_data() {
        let mut asset = test_character();
        let mut replacement = asset.clips[0].clone();
        replacement.source_name = "different-attack".into();
        replacement.markers[0].time = 0.25;
        asset.clips.push(replacement);
        asset.roles[Role::Attack as usize] = 1;
        let bytes = asset.encode().unwrap();
        let visual = visual(rol_cooked::character::CookedCharacter::decode(&bytes).unwrap());
        let clip = visual.asset.clip(Role::Attack);
        assert_eq!(clip.source_name, "different-attack");

        let input = input();
        let mut actor = Actor::new(input);
        actor.event(
            MotionEvent::Swing {
                attacker: 1,
                defender: 2,
                tick: 40,
            },
            0.0,
            visual.asset.clip(Role::Attack),
        );
        let mut palette = Vec::new();
        actor.place(input, time(34.0), &visual, &mut palette);
        assert_eq!(actor.marker_clip, Some((Role::Idle, None)));
        actor.place(input, time(37.5), &visual, &mut palette);
        assert_eq!(actor.marker_clip, Some((Role::Attack, Some(40))));
        assert_eq!(actor.markers.elapsed, Some(0.125));
        actor.event(
            MotionEvent::Contact {
                attacker: 1,
                defender: 3,
                tick: 40,
            },
            2.0,
            clip,
        );
        let first = actor
            .place(input, time(40.0), &visual, &mut palette)
            .palette as usize;
        assert_eq!(actor.markers.elapsed, Some(0.25));
        assert_eq!(Mat4::from_cols_array_2d(&palette[first]).w_axis.y, 0.25);
    }
}
