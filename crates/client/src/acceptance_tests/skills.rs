use std::time::Duration;

use rol_protocol::{CastPhase, CastState, InventoryState, ItemState, Position, ServerMessage};

use super::*;
use crate::app::assets::asset_root;
use crate::app::capture::scripted_welcome;
use crate::app::cli::EffectPreview;
use crate::app::online::Online;
use crate::app::session::Session;
use crate::net::{Script, ScriptedLink};
use crate::render::{GpuContext, Image, OffscreenTarget};
use crate::scene::camera::OrbitCamera;
use crate::ui::{Catalogs, Language};

const WIDTH: u32 = 768;
const HEIGHT: u32 = 480;
const SIZE: Vec2 = Vec2::new(WIDTH as f32, HEIGHT as f32);

struct Encounter {
    session: Session,
    context: GpuContext,
    target: OffscreenTarget,
    script: Script,
    tick: u64,
    own: u64,
    remote: u64,
}

impl Encounter {
    fn new() -> Self {
        let _ = cooked_test_region();
        let context = GpuContext::headless().unwrap();
        let target = OffscreenTarget::new(&context, WIDTH, HEIGHT);
        let spawn = crate::scene::character::SPAWN;
        let mut session = Session::new_at(
            &context,
            OffscreenTarget::FORMAT,
            WIDTH,
            HEIGHT,
            1,
            spawn,
            &WorldOptions {
                effect_preview: Some(EffectPreview::Area),
                ..WorldOptions::default()
            },
        )
        .unwrap();
        session.make_reproducible();
        let remote = spawn + Vec2::new(2.4, -1.5);
        let welcome = scripted_welcome(
            &session,
            RemoteWalk {
                from: remote,
                to: remote,
                speed: 0.0,
            },
        );
        let target_point = session.scene.ground.height(spawn.x, spawn.y).unwrap();
        session.cameras.view = ViewMode::Main;
        session.cameras.main = OrbitCamera {
            target: Vec3::new(spawn.x + 0.8, target_point, spawn.y - 1.0),
            distance: 13.0,
            yaw: 0.1,
            pitch: 0.72,
            ..OrbitCamera::default()
        };
        session.set_preview_center(spawn + Vec2::new(-4.5, 1.0));
        let root = asset_root();
        let tables = rol_data::Tables::read_with(rol_sim::TICK, |file| {
            std::fs::read(root.join("tables").join(file))
        })
        .unwrap();
        let texts = Catalogs::parse(
            &std::fs::read_to_string(root.join("text/en.ftl")).unwrap(),
            &std::fs::read_to_string(root.join("text/pt-BR.ftl")).unwrap(),
        )
        .unwrap();
        let (link, script) = ScriptedLink::new();
        let mut online = Online::new(Box::new(link), "script".into(), &welcome);
        online
            .set_combat_presentation(&tables, &texts, Language::English)
            .unwrap();
        online.select(Some(welcome.actors[1].id));
        session.go_online(online);
        Self {
            session,
            context,
            target,
            script,
            tick: welcome.tick,
            own: welcome.player,
            remote: welcome.actors[1].id,
        }
    }

    fn render(&mut self) -> Image {
        self.context
            .queue
            .submit(Some(self.session.render(&self.context, self.target.view())));
        self.target.read(&self.context).unwrap()
    }

    fn project_ground(&self, at: Vec2) -> Vec2 {
        let y = self.session.scene.ground.height(at.x, at.y).unwrap();
        self.session
            .cameras
            .active()
            .viewpoint()
            .project(Vec3::new(at.x, y, at.y), SIZE)
            .unwrap()
    }
}

fn changed(before: &Image, after: &Image, at: Vec2, radius: i32) -> usize {
    let (x, y) = (at.x as i32, at.y as i32);
    (y - radius..=y + radius)
        .flat_map(|row| (x - radius..=x + radius).map(move |column| (column, row)))
        .filter(|&(column, row)| {
            (0..WIDTH as i32).contains(&column) && (0..HEIGHT as i32).contains(&row)
        })
        .filter(|&(column, row)| {
            let a = before.pixel(column as u32, row as u32);
            let b = after.pixel(column as u32, row as u32);
            a.into_iter()
                .zip(b)
                .take(3)
                .any(|(a, b)| a.abs_diff(b) > 22)
        })
        .count()
}

#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_skill_cues_follow_authoritative_timing() {
    let mut encounter = Encounter::new();
    let at = crate::scene::character::SPAWN + Vec2::new(1.2, -2.8);
    let height = encounter.session.scene.ground.height(at.x, at.y).unwrap();
    let cast = CastState {
        execution: 30,
        caster: encounter.own,
        skill: 1,
        epicenter: Position {
            x: at.x,
            y: height,
            z: at.y,
        },
        start: encounter.tick,
        due: encounter.tick + 12,
    };
    let center = encounter.project_ground(at - Vec2::X * 1.1);
    encounter.session.aim_skill();
    encounter.session.cursor = Some(encounter.project_ground(at - Vec2::X * 5.0));
    encounter.session.update(Duration::ZERO);
    let aim = encounter.render();
    encounter.script.push(ServerMessage::CastCue {
        cast,
        phase: CastPhase::Started,
        tick: cast.start,
    });
    let remote = CastState {
        execution: 31,
        caster: encounter.remote,
        ..cast
    };
    encounter.script.push(ServerMessage::CastCue {
        cast: remote,
        phase: CastPhase::Started,
        tick: cast.start,
    });
    encounter.session.update(Duration::from_millis(200));
    let windup = encounter.render();
    assert!(changed(&aim, &windup, center, 4) > 15);
    assert!(
        encounter
            .session
            .online()
            .unwrap()
            .selected_ring()
            .is_some()
    );
    assert_eq!(encounter.session.effect_stats().visible_effects, 1);
    assert_eq!(
        encounter.session.online().unwrap().damage_numbers().count(),
        0
    );

    encounter.session.cursor = None;
    encounter.script.push(ServerMessage::CastCue {
        cast,
        phase: CastPhase::Completed,
        tick: cast.due,
    });
    encounter.script.push(ServerMessage::SkillHit {
        execution: cast.execution,
        caster: cast.caster,
        defender: encounter.remote,
        health: 88,
        damage: 12,
        tick: cast.due,
    });
    for _ in 0..20 {
        encounter.session.update(Duration::from_millis(50));
        if encounter
            .session
            .online()
            .unwrap()
            .damage_numbers()
            .next()
            .is_some()
        {
            break;
        }
    }
    let impact = encounter.render();
    let damage = encounter
        .session
        .online()
        .unwrap()
        .damage_numbers()
        .next()
        .unwrap();
    let pixel = encounter
        .session
        .cameras
        .active()
        .viewpoint()
        .project(damage.0, SIZE)
        .unwrap();
    assert_eq!(damage.1, 12);
    assert!(changed(&windup, &impact, pixel, 12) > 8);
    let view = encounter
        .session
        .online()
        .unwrap()
        .skill_view(false)
        .unwrap();
    assert_eq!(view.status, "Cooldown");
    assert!(changed(&windup, &impact, Vec2::new(47.0, SIZE.y - 110.0), 16) > 10);
}

#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_equipment_updates_inventory_and_socket() {
    let mut encounter = Encounter::new();
    encounter.session.toggle_bag();
    encounter.session.update(Duration::ZERO);
    let empty = encounter.render();
    let view = encounter.session.cameras.active().viewpoint();
    let hand = view
        .project(
            encounter.session.posed_hand(encounter.remote).unwrap(),
            SIZE,
        )
        .unwrap();
    let item = ItemState {
        instance: 123,
        definition: 1,
    };
    let mut inventory = InventoryState {
        revision: 1,
        ..InventoryState::default()
    };
    inventory.bag[0] = Some(item);
    encounter
        .script
        .push(ServerMessage::Inventory(Box::new(inventory)));
    encounter.script.push(ServerMessage::EquipmentChanged {
        actor: encounter.remote,
        visual: Some(1),
        tick: encounter.tick - 5,
    });
    encounter.session.update(Duration::ZERO);
    let equipped = encounter.render();
    let row = Vec2::new(SIZE.x - 190.0, 130.0);
    assert!(changed(&empty, &equipped, row, 25) > 10);
    assert!(changed(&empty, &equipped, hand, 26) > 5);

    encounter.script.push(ServerMessage::EquipmentChanged {
        actor: encounter.remote,
        visual: None,
        tick: encounter.tick - 4,
    });
    encounter.session.update(Duration::ZERO);
    let unequipped = encounter.render();
    assert!(changed(&equipped, &unequipped, hand, 26) > 5);
    assert_eq!(changed(&empty, &unequipped, hand, 26), 0);
}

#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_equipped_weapons_present_authoritative_melee() {
    use rol_protocol::{HandStats, MeleeOutcome, MeleePresentation};

    let mut encounter = Encounter::new();
    encounter.session.toggle_bag();
    let catalog = crate::scene::effects::EffectCatalog::decode(
        "effects/catalog.ron",
        include_bytes!("../../../../assets/effects/catalog.ron"),
    )
    .unwrap();
    let view = encounter.session.cameras.active().viewpoint();
    let hand_pixel = |encounter: &Encounter| {
        view.project(
            encounter.session.posed_hand(encounter.remote).unwrap(),
            SIZE,
        )
        .unwrap()
    };
    let equip = |encounter: &mut Encounter, revision, visual, hand, expected| {
        encounter.script.push(ServerMessage::EquipmentChanged {
            actor: encounter.remote,
            visual,
            tick: encounter.tick - 5 + revision,
        });
        encounter
            .script
            .push(ServerMessage::Inventory(Box::new(InventoryState {
                revision,
                main_hand: visual.map(|definition| ItemState {
                    instance: u64::from(definition) + 100,
                    definition,
                }),
                hand,
                ..InventoryState::default()
            })));
        encounter.session.update(Duration::ZERO);
        let inventory = encounter
            .session
            .online()
            .unwrap()
            .inventory_view(&catalog)
            .unwrap();
        assert_eq!(inventory.hand_stats, expected);
        encounter.render()
    };
    let unarmed = HandStats {
        attack: 16,
        interval_ticks: 20,
        edge_reach: 2.0,
    };
    let empty_image = equip(
        &mut encounter,
        0,
        None,
        unarmed,
        "ATK 16  INT 1.00s  RNG 2.0m",
    );
    let staff_image = equip(
        &mut encounter,
        1,
        Some(1),
        HandStats {
            attack: 20,
            interval_ticks: 24,
            edge_reach: 2.4,
        },
        "ATK 20  INT 1.20s  RNG 2.4m",
    );
    let blade_image = equip(
        &mut encounter,
        2,
        Some(2),
        HandStats {
            attack: 15,
            interval_ticks: 16,
            edge_reach: 1.6,
        },
        "ATK 15  INT 0.80s  RNG 1.6m",
    );
    let hand = hand_pixel(&encounter);
    assert!(changed(&empty_image, &staff_image, hand, 26) > 5);
    assert!(changed(&empty_image, &blade_image, hand, 26) > 5);
    assert!(changed(&staff_image, &blade_image, hand, 26) > 5);
    assert!(
        changed(
            &staff_image,
            &blade_image,
            Vec2::new(SIZE.x - 132.0, 305.0),
            14
        ) > 8
    );

    encounter.script.push(ServerMessage::Strike {
        attacker: encounter.remote,
        defender: encounter.own,
        tick: encounter.tick - 4,
        presentation: MeleePresentation {
            visual: Some(1),
            interval_ticks: 24,
        },
        outcome: MeleeOutcome::Hit {
            damage: 12,
            health: 88,
        },
    });
    encounter.session.update(Duration::ZERO);
    let late = encounter.render();
    let (world, feedback, _) = encounter
        .session
        .online()
        .unwrap()
        .combat_feedback()
        .next()
        .unwrap();
    assert_eq!(feedback, crate::ui::CombatFeedback::Hit(12));
    let feedback_pixel = view.project(world, SIZE).unwrap();
    assert!(changed(&blade_image, &late, feedback_pixel + Vec2::Y * 6.0, 10) > 8);
    let late_hand = hand_pixel(&encounter);
    let removed = equip(
        &mut encounter,
        3,
        None,
        unarmed,
        "ATK 16  INT 1.00s  RNG 2.0m",
    );
    assert!(changed(&late, &removed, late_hand, 26) > 5);
    assert_eq!(
        late_hand,
        hand_pixel(&encounter),
        "the delayed strike keeps its pose during unequip"
    );

    let over_stats = Vec2::new(SIZE.x - 140.0, 300.0);
    let ray = view.ray_through_pixel(over_stats, SIZE);
    let depth = (world - view.eye).dot(view.forward);
    encounter.session.cameras.main.target +=
        world - (view.eye + ray * (depth / ray.dot(view.forward)));
    let anchor = encounter
        .session
        .cameras
        .active()
        .viewpoint()
        .project(world, SIZE)
        .unwrap();
    assert!(anchor.distance(over_stats) < 0.1);
    let feedback_behind_panel = encounter.render();
    encounter.session.update(Duration::from_secs(2));
    assert!(
        encounter
            .session
            .online()
            .unwrap()
            .combat_feedback()
            .next()
            .is_none()
    );
    let after_feedback = encounter.render();
    assert_eq!(
        changed(
            &feedback_behind_panel,
            &after_feedback,
            anchor + Vec2::Y * 6.0,
            10
        ),
        0,
        "floating combat text must stay behind the hand stats"
    );
}

#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_melee_outcomes_match_authoritative_combat() {
    use crate::ui::CombatFeedback;
    use rol_protocol::MeleeOutcome;

    fn render_outcome(
        outcome: MeleeOutcome,
        expected: CombatFeedback,
        health: u32,
    ) -> (Image, Vec2, usize) {
        let mut encounter = Encounter::new();
        let before = encounter.render();
        encounter.script.push(ServerMessage::Strike {
            attacker: encounter.own,
            defender: encounter.remote,
            presentation: rol_protocol::MeleePresentation {
                visual: None,
                interval_ticks: 15,
            },
            outcome,
            tick: encounter.tick + 2,
        });
        for _ in 0..30 {
            encounter.session.update(Duration::from_millis(20));
            if encounter
                .session
                .online()
                .unwrap()
                .combat_feedback()
                .next()
                .is_some()
            {
                break;
            }
        }
        encounter.session.update(Duration::from_millis(40));
        let online = encounter.session.online().unwrap();
        let (world, feedback, _) = online
            .combat_feedback()
            .next()
            .expect("the outcome is presented");
        assert_eq!(feedback, expected);
        assert_eq!(online.selected_target().unwrap().health, health);
        assert_eq!(
            online.damage_numbers().count(),
            usize::from(outcome != MeleeOutcome::Miss)
        );
        let screen = encounter.session.cameras.active().viewpoint();
        let label = screen.project(world, SIZE).unwrap();
        let center = screen.project(world - Vec3::Y * 1.0, SIZE).unwrap();
        let image = encounter.render();
        let label = if matches!(outcome, MeleeOutcome::Critical { .. }) {
            label + Vec2::X * 32.0
        } else {
            label
        };
        assert!(
            changed(&before, &image, label + Vec2::Y * 6.0, 10) > 8,
            "outcome glyphs at {label:?}"
        );
        let bar = Vec2::new(SIZE.x - 45.0, 45.0);
        let health_pixels = changed(&before, &image, bar, 8);
        if health == 100 {
            assert_eq!(health_pixels, 0);
        } else {
            assert!(health_pixels > 8);
        }
        (
            image,
            center,
            encounter.session.effect_stats().visible_effects,
        )
    }

    let (missed, contact, miss_emitters) =
        render_outcome(MeleeOutcome::Miss, CombatFeedback::Miss, 100);
    let (hit, _, hit_emitters) = render_outcome(
        MeleeOutcome::Hit {
            damage: 20,
            health: 80,
        },
        CombatFeedback::Hit(20),
        80,
    );
    let (critical, _, critical_emitters) = render_outcome(
        MeleeOutcome::Critical {
            damage: 30,
            health: 70,
        },
        CombatFeedback::Critical(30),
        70,
    );
    assert!(hit_emitters > miss_emitters);
    assert_eq!(critical_emitters, hit_emitters);
    assert!(
        changed(&missed, &hit, contact, 16) > 8,
        "contact particles appear only with landed hits"
    );
    assert_eq!(
        changed(&hit, &critical, contact, 12),
        0,
        "both landed outcomes use the same contact"
    );
}
