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

#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_refine_confirmation_and_downgrade_fit_in_the_bag() {
    use crate::ui::{EquipmentSlot, UpgradeButton, inventory_slot_center};
    use rol_protocol::{
        Action, BagEntry, ClientMessage, CommandOutcome, EquipmentAction, EquipmentOutcome,
        HandStats, SocketState, StackState,
    };

    let mut encounter = Encounter::new();
    encounter.session.toggle_bag();
    let hand = ItemState {
        instance: 32,
        definition: 1,
        condition: 19,
        repair_quote: 1,
        grade: 1,
        socket: SocketState::Filled(15),
    };
    let mut inventory = InventoryState {
        revision: 1,
        main_hand: Some(hand),
        hand: HandStats {
            attack: 22,
            interval_ticks: 24,
            edge_reach: 2.4,
        },
        ..Default::default()
    };
    inventory.bag[0] = Some(BagEntry::Stack(StackState {
        definition: 14,
        quantity: 2,
        ready: 0,
    }));
    encounter
        .script
        .push(ServerMessage::Inventory(Box::new(inventory)));
    encounter.session.update(Duration::ZERO);
    let click = |encounter: &mut Encounter, slot| {
        let point = inventory_slot_center(slot, SIZE);
        let target = encounter.session.click_target(point).unwrap();
        encounter.session.click(target);
    };
    click(&mut encounter, EquipmentSlot::InspectHand);
    click(
        &mut encounter,
        EquipmentSlot::Upgrade(UpgradeButton::Refine),
    );
    let quoted = encounter.render();
    let confirm = inventory_slot_center(EquipmentSlot::ConfirmUpgrade, SIZE);
    click(&mut encounter, EquipmentSlot::ConfirmUpgrade);
    encounter.session.update(Duration::from_millis(50));
    let request = encounter
        .script
        .sent()
        .into_iter()
        .find_map(|message| match message {
            ClientMessage::Action {
                request,
                action:
                    Action::ModifyEquipment {
                        item: 32,
                        action: EquipmentAction::Refine { grade: 1 },
                    },
                ..
            } => Some(request),
            _ => None,
        })
        .expect("the compact panel accepts the displayed quote");

    inventory.revision += 1;
    inventory.main_hand.as_mut().unwrap().grade = 0;
    inventory.hand.attack -= 2;
    inventory.bag[0] = None;
    encounter
        .script
        .push(ServerMessage::Inventory(Box::new(inventory)));
    encounter.script.push(ServerMessage::ActionResult {
        request,
        outcome: CommandOutcome::Equipment {
            tick: encounter.tick,
            outcome: EquipmentOutcome::RefinementFailed,
        },
    });
    encounter.session.update(Duration::ZERO);
    let failed = encounter.render();
    assert!(changed(&quoted, &failed, confirm, 24) > 15);
    let evidence = asset_root().join("../target/live-review/refinement-downgrade");
    std::fs::create_dir_all(&evidence).unwrap();
    std::fs::write(evidence.join("quote-en.bmp"), quoted.to_bmp()).unwrap();
    std::fs::write(evidence.join("failed-refine-en.bmp"), failed.to_bmp()).unwrap();
}

#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_passive_skill_book_shows_authoritative_ranks() {
    use rol_protocol::{
        Action, ClientMessage, CommandOutcome, CommandRefusal, HandStats, PassiveState,
        ProgressionState,
    };

    let mut encounter = Encounter::new();
    encounter.session.toggle_skill_book();
    encounter.session.toggle_bag();
    let mut stage = ProgressionState {
        level: 2,
        class: 2,
        experience: 0,
        threshold: Some(45),
        attribute_points: 2,
        skill_points: 1,
        attributes: [12, 9, 10, 9, 10, 10],
        destinations: [Some(6), Some(7), None, None],
        maximum_health: 111,
        defence: 6,
        hit: 9,
        dodge: 9,
        critical_chance: 7,
        speed: 4.8,
        passives: std::array::from_fn(|index| {
            Some(PassiveState {
                skill: index as u16 + 2,
                rank: 0,
                active: false,
                can_buy: index < 2,
            })
        }),
    };
    let capture = |encounter: &mut Encounter, revision, stage, main_hand, attack| {
        encounter
            .script
            .push(ServerMessage::Inventory(Box::new(InventoryState {
                revision,
                main_hand,
                hand: HandStats {
                    attack,
                    interval_ticks: if main_hand.is_some() { 24 } else { 20 },
                    edge_reach: if main_hand.is_some() { 2.4 } else { 2.0 },
                },
                progression: Some(stage),
                ..InventoryState::default()
            })));
        encounter.session.update(Duration::ZERO);
        encounter.render()
    };
    let entry = capture(&mut encounter, 1, stage, None, 16);
    let cursor = Vec2::new(213.0, 165.0);
    let click = encounter.session.click_target(cursor).unwrap();
    assert_eq!(
        crate::ui::skill_book_hit(cursor, SIZE, stage),
        Some(Some(Action::LearnPassive { skill: 3, rank: 1 }))
    );
    encounter.session.click(click);
    encounter.session.update(Duration::from_millis(50));
    let request = |encounter: &Encounter| {
        encounter
            .script
            .sent()
            .into_iter()
            .rev()
            .find_map(|message| match message {
                ClientMessage::Action {
                    request,
                    action: Action::LearnPassive { skill: 3, rank: 1 },
                    ..
                } => Some(request),
                ClientMessage::WalkTo { .. }
                | ClientMessage::Action {
                    action: Action::Attack { .. },
                    ..
                } => panic!("the book consumed the world gesture"),
                _ => None,
            })
            .unwrap()
    };
    encounter.script.push(ServerMessage::ActionResult {
        request: request(&encounter),
        outcome: CommandOutcome::Refused(CommandRefusal::Casting),
    });
    encounter.session.update(Duration::ZERO);
    let view = encounter
        .session
        .online()
        .unwrap()
        .skill_book_view()
        .unwrap();
    assert_eq!(view.state, stage);
    assert_eq!(
        view.feedback,
        Some(CommandOutcome::Refused(CommandRefusal::Casting))
    );

    encounter.session.click(click);
    encounter.session.update(Duration::from_millis(50));
    encounter.script.push(ServerMessage::ActionResult {
        request: request(&encounter),
        outcome: CommandOutcome::Applied {
            tick: encounter.tick,
        },
    });
    stage.skill_points = 0;
    stage.passives[0].as_mut().unwrap().can_buy = false;
    stage.passives[1] = Some(PassiveState {
        skill: 3,
        rank: 1,
        active: false,
        can_buy: false,
    });
    let learned = capture(&mut encounter, 2, stage, None, 16);
    assert!(changed(&entry, &learned, Vec2::new(200.0, 91.0), 38) > 10);
    assert!(changed(&entry, &learned, Vec2::new(210.0, 166.0), 25) > 10);
    stage.passives[1].as_mut().unwrap().active = true;
    let armed = capture(
        &mut encounter,
        3,
        stage,
        Some(ItemState {
            instance: 32,
            definition: 1,
            condition: 24,
            ..Default::default()
        }),
        22,
    );
    assert!(changed(&learned, &armed, Vec2::new(291.0, 159.0), 37) > 5);
    assert!(
        changed(
            &learned,
            &armed,
            crate::ui::inventory_attack_point(SIZE),
            16
        ) > 5
    );
}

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
    encounter
        .script
        .push(ServerMessage::SkillState(rol_protocol::SkillState {
            mana: 24,
            maximum_mana: 24,
            global_ready: cast.due + 5,
            cooldowns: [
                Some(rol_protocol::SkillCooldown {
                    skill: 1,
                    ready: cast.due + 50,
                }),
                None,
                None,
                None,
            ],
        }));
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
    assert!(changed(&windup, &impact, Vec2::new(47.0, SIZE.y - 203.0), 16) > 10);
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
        condition: 24,
        ..Default::default()
    };
    let mut inventory = InventoryState {
        revision: 1,
        ..InventoryState::default()
    };
    inventory.bag[0] = Some(rol_protocol::BagEntry::Equipment(item));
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
    let row =
        crate::ui::inventory_slot_center(crate::ui::EquipmentSlot::Bag(0), SIZE) + Vec2::X * 48.0;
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
                    condition: 24,
                    ..Default::default()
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
            crate::ui::inventory_attack_point(SIZE),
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

    let over_stats = crate::ui::inventory_attack_point(SIZE) - Vec2::Y * 6.0;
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
fn acceptance_inventory_shows_stack_quantities_and_ammunition() {
    use crate::ui::EquipmentSlot;
    use rol_protocol::{Action, BagEntry, BagEntryIdentity, ClientMessage, StackState};
    let mut encounter = Encounter::new();
    let arrow = |definition, quantity| StackState {
        definition,
        quantity,
        ready: 0,
    };
    let inventory = |revision, definition, quantity| {
        let mut state = InventoryState {
            revision,
            main_hand: Some(ItemState {
                instance: 3,
                definition: 3,
                condition: 24,
                ..Default::default()
            }),
            loaded: [Some(arrow(definition, quantity)), None],
            ..InventoryState::default()
        };
        state.bag[0] = Some(BagEntry::Stack(arrow(definition, quantity)));
        ServerMessage::Inventory(Box::new(state))
    };
    encounter.session.toggle_bag();
    encounter.script.push(inventory(1, 12, 4));
    encounter.session.update(Duration::ZERO);
    let before = encounter.render();
    encounter.script.push(inventory(2, 12, 27));
    encounter.session.update(Duration::ZERO);
    let after = encounter.render();
    for slot in [
        EquipmentSlot::Bag(0),
        EquipmentSlot::Loaded(rol_protocol::AmmoCategory::Arrow),
    ] {
        let at = crate::ui::inventory_quantity_point(slot, SIZE);
        assert!(
            changed(&before, &after, at, 12) > 4,
            "{slot:?} shows quantity"
        );
    }
    let click = |encounter: &Encounter, slot| {
        let point = crate::ui::inventory_slot_center(slot, SIZE);
        encounter
            .session
            .click_target(point)
            .expect("the bag captures the press")
    };
    let ask = click(&encounter, EquipmentSlot::Discard(0));
    encounter.session.click(ask);
    let confirmation = encounter.render();
    for slot in [EquipmentSlot::Confirm, EquipmentSlot::Cancel] {
        let at = crate::ui::inventory_slot_center(slot, SIZE);
        assert!(
            changed(&after, &confirmation, at, 12) > 4,
            "{slot:?} is visible"
        );
    }
    let confirm = click(&encounter, EquipmentSlot::Confirm);
    encounter.script.push(inventory(3, 11, 27));
    encounter.session.update(Duration::ZERO);
    encounter.session.click(confirm);
    encounter.session.update(Duration::from_millis(50));
    let sent = encounter.script.sent();
    let gestures: Vec<_> = sent
        .iter()
        .filter(|message| {
            matches!(
                message,
                ClientMessage::Action { .. } | ClientMessage::WalkTo { .. }
            )
        })
        .collect();
    assert!(matches!(
        gestures.as_slice(),
        [ClientMessage::Action {
            action: Action::Discard {
                slot: 0,
                entry: BagEntryIdentity::Stack {
                    definition: 12,
                    quantity: 27
                },
            },
            ..
        }]
    ));
    encounter.session.toggle_bag();
    encounter.session.update(Duration::ZERO);
    let loaded = encounter.render();
    encounter.script.push(inventory(4, 11, 2));
    encounter.session.update(Duration::ZERO);
    let spent = encounter.render();
    assert!(changed(&loaded, &spent, SIZE - Vec2::new(145.0, 22.0), 40) > 4);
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

#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_progression_updates_owner_panel() {
    use rol_protocol::{Action, Attribute, ClientMessage, HandStats, ProgressionState};

    let mut encounter = Encounter::new();
    encounter.session.toggle_character();
    encounter.session.toggle_bag();
    let mut stage = ProgressionState {
        level: 1,
        class: 1,
        experience: 29,
        threshold: Some(30),
        attribute_points: 0,
        skill_points: 0,
        attributes: [13, 9, 10, 9, 10, 10],
        destinations: [Some(2), Some(3), Some(4), Some(5)],
        maximum_health: 100,
        defence: 6,
        hit: 9,
        dodge: 9,
        critical_chance: 7,
        speed: 4.8,
        passives: [None; rol_protocol::PASSIVE_SLOTS],
    };
    let capture = |encounter: &mut Encounter, revision, stage, attack| {
        encounter
            .script
            .push(ServerMessage::Inventory(Box::new(InventoryState {
                revision,
                hand: HandStats {
                    attack,
                    interval_ticks: 20,
                    edge_reach: 2.0,
                },
                progression: Some(stage),
                ..InventoryState::default()
            })));
        encounter.session.update(Duration::ZERO);
        encounter.render()
    };
    let before = capture(&mut encounter, 1, stage, 16);
    encounter.script.push(ServerMessage::ProgressionCue {
        level: Some(2),
        class: None,
        tick: encounter.tick,
    });
    stage.level = 2;
    stage.threshold = Some(45);
    stage.experience = 0;
    stage.attribute_points = 2;
    stage.skill_points = 1;
    stage.maximum_health = 103;
    let leveled = capture(&mut encounter, 2, stage, 16);
    assert!(changed(&before, &leveled, Vec2::new(62.0, 108.0), 25) > 20);
    assert!(changed(&before, &leveled, Vec2::new(374.0, 430.0), 14) > 15);

    let target = encounter
        .session
        .click_target(Vec2::new(42.0, 274.0))
        .unwrap();
    encounter.session.click(target);
    encounter.session.update(Duration::from_millis(50));
    let request = encounter
        .script
        .sent()
        .into_iter()
        .find_map(|message| match message {
            ClientMessage::Action {
                request,
                action: Action::Promote { class: 2 },
                ..
            } => Some(request),
            _ => None,
        })
        .unwrap();
    encounter.script.push(ServerMessage::ActionResult {
        request,
        outcome: rol_protocol::CommandOutcome::Applied {
            tick: encounter.tick,
        },
    });
    stage.class = 2;
    stage.destinations = [Some(6), Some(7), None, None];
    stage.maximum_health = 111;
    let promoted = capture(&mut encounter, 3, stage, 16);
    assert!(changed(&leveled, &promoted, Vec2::new(104.0, 87.0), 25) > 10);

    let target = encounter
        .session
        .click_target(Vec2::new(42.0, 191.0))
        .unwrap();
    encounter.session.click(target);
    encounter.session.update(Duration::from_millis(50));
    assert!(encounter.script.sent().iter().any(|message| matches!(
        message,
        ClientMessage::Action {
            action: Action::Allocate {
                attribute: Attribute::Strength
            },
            ..
        }
    )));
    assert!(!encounter.script.sent().iter().any(|message| matches!(
        message,
        ClientMessage::WalkTo { .. }
            | ClientMessage::Action {
                action: Action::Attack { .. },
                ..
            }
    )));
    stage.attributes[0] = 14;
    stage.attribute_points = 1;
    let allocated = capture(&mut encounter, 4, stage, 17);
    assert!(changed(&promoted, &allocated, Vec2::new(69.0, 192.0), 15) > 8);
    assert!(
        changed(
            &promoted,
            &allocated,
            crate::ui::inventory_attack_point(SIZE),
            16
        ) > 5
    );
    let view = encounter
        .session
        .online()
        .unwrap()
        .character_view()
        .unwrap();
    assert_eq!(view.class, "Soldier");
    assert_eq!(view.destinations[0], Some("Knight Lv4"));
    assert_eq!(view.hand, "ATK 17  INT 1.00s  RNG 2.0m");
    encounter.script.push(ServerMessage::Strike {
        attacker: encounter.remote,
        defender: encounter.own,
        tick: encounter.tick,
        presentation: rol_protocol::MeleePresentation {
            visual: None,
            interval_ticks: 20,
        },
        outcome: rol_protocol::MeleeOutcome::Hit {
            damage: 12,
            health: 99,
        },
    });
    encounter.session.update(Duration::ZERO);
    let (world, _, _) = encounter
        .session
        .online()
        .unwrap()
        .combat_feedback()
        .next()
        .unwrap();
    let camera = encounter.session.cameras.active().viewpoint();
    let over_stats = crate::ui::inventory_attack_point(SIZE) - Vec2::Y * 6.0;
    let ray = camera.ray_through_pixel(over_stats, SIZE);
    let depth = (world - camera.eye).dot(camera.forward);
    encounter.session.cameras.main.target +=
        world - (camera.eye + ray * (depth / ray.dot(camera.forward)));
    let covered = encounter.render();
    encounter.session.update(Duration::from_secs(2));
    let after = encounter.render();
    assert_eq!(changed(&covered, &after, over_stats + Vec2::Y * 6.0, 10), 0);
}

#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_timed_skills_show_authoritative_effects() {
    use rol_protocol::{EffectKind, EffectState, SkillCooldown, SkillState};

    let mut encounter = Encounter::new();
    let target = encounter.remote;
    encounter.script.push(ServerMessage::HealthRestored {
        actor: target,
        health: 84,
        tick: encounter.tick,
    });
    encounter.script.push(ServerMessage::SkillState(SkillState {
        mana: 24,
        maximum_mana: 24,
        ..SkillState::default()
    }));
    for _ in 0..8 {
        encounter.session.update(Duration::from_millis(50));
    }
    let baseline = encounter.render();
    let completion = encounter.session.online().unwrap().server_tick();
    encounter.script.push(ServerMessage::SkillHeal {
        execution: 75,
        caster: encounter.own,
        target,
        applied: 16,
        health: 100,
        tick: completion,
    });
    encounter.script.push(ServerMessage::EffectChanged {
        actor: target,
        effect: EffectState {
            kind: EffectKind::Haste,
            source: target,
            start: completion,
            expiry: completion + 60,
        },
        active: true,
        tick: completion,
    });
    encounter.script.push(ServerMessage::SkillState(SkillState {
        mana: 18,
        maximum_mana: 24,
        global_ready: completion + 5,
        cooldowns: [
            Some(SkillCooldown {
                skill: 7,
                ready: completion + 50,
            }),
            None,
            None,
            None,
        ],
    }));
    for _ in 0..12 {
        encounter.session.update(Duration::from_millis(50));
        if encounter.session.online().unwrap().selected_effects()[0].is_some() {
            break;
        }
    }
    let active = encounter.render();
    let online = encounter.session.online().unwrap();
    assert_eq!(online.selected_target().unwrap().health, 100);
    assert_eq!(
        online.selected_effects()[0].unwrap().kind,
        EffectKind::Haste
    );
    assert_eq!(online.skill_view(false).unwrap().mana.unwrap().1, 18);
    let heal_at = online
        .combat_feedback()
        .find_map(|(at, feedback, _)| {
            (feedback == crate::ui::CombatFeedback::Heal(16)).then_some(at)
        })
        .unwrap();
    let heal_pixel = encounter
        .session
        .cameras
        .active()
        .viewpoint()
        .project(heal_at, SIZE)
        .unwrap();
    assert!(changed(&baseline, &active, heal_pixel, 18) > 8);
    let chip = Vec2::new(SIZE.x - 224.0, 70.0);
    assert!(changed(&baseline, &active, chip, 8) > 24);
    assert!(changed(&baseline, &active, Vec2::new(248.0, SIZE.y - 242.0), 6) > 6);

    for _ in 0..76 {
        encounter.session.update(Duration::from_millis(50));
    }
    assert!(encounter.session.online().unwrap().selected_effects()[0].is_none());
    let expired = encounter.render();
    assert!(changed(&active, &expired, chip, 8) > 24);
}

#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_projectile_travel_and_impact_are_separate() {
    use rol_protocol::{MeleeOutcome, ProjectileEnd, ProjectileLaunch, ProjectileResult};

    let mut encounter = Encounter::new();
    encounter.session.update(Duration::ZERO);
    let before = encounter.render();
    let online = encounter.session.online().unwrap();
    let feet = online.mirrors.get(encounter.remote).unwrap().drawn();
    let aim = feet + Vec3::Y;
    let origin = aim + Vec3::new(-4.0, 0.4, 1.5);
    let wire = |at: Vec3| Position {
        x: at.x,
        y: at.y,
        z: at.z,
    };
    let shot = ProjectileLaunch {
        id: 19,
        attacker: 99,
        defender: encounter.remote,
        origin: wire(origin),
        aim: wire(aim),
        release: encounter.tick + 2,
        due: encounter.tick + 12,
        visual: 5,
        interval_ticks: 32,
    };
    encounter
        .script
        .push(ServerMessage::ProjectileLaunched(shot));
    encounter.session.update(Duration::from_millis(400));
    let travel = encounter.render();
    assert_eq!(encounter.session.projectile_counts().drawn, 1);
    let point = encounter.session.projectile_draws()[0]
        .model
        .transform_point3(Vec3::ZERO);
    assert!((point - origin).dot(aim - origin) > 0.0);
    assert!((aim - point).dot(aim - origin) > 0.0);
    let pixel = encounter
        .session
        .cameras
        .active()
        .viewpoint()
        .project(point, SIZE)
        .unwrap();
    assert!(
        changed(&before, &travel, pixel, 4) > 8,
        "flight at {pixel:?}"
    );
    let online = encounter.session.online().unwrap();
    assert_eq!(online.selected_target().unwrap().health, 100);
    assert_eq!(online.damage_numbers().count(), 0);

    let end = ProjectileEnd {
        id: shot.id,
        attacker: shot.attacker,
        defender: shot.defender,
        position: shot.aim,
        tick: shot.due,
        result: ProjectileResult::Attack(MeleeOutcome::Hit {
            damage: 16,
            health: 84,
        }),
    };
    encounter.script.push(ServerMessage::ProjectileEnded(end));
    encounter.session.update(Duration::from_millis(350));
    let impact = encounter.render();
    assert_eq!(encounter.session.projectile_counts().drawn, 0);
    let online = encounter.session.online().unwrap();
    assert_eq!(online.selected_target().unwrap().health, 84);
    let (anchor, damage, _) = online.damage_numbers().next().unwrap();
    assert_eq!(damage, 16);
    let label = encounter
        .session
        .cameras
        .active()
        .viewpoint()
        .project(anchor, SIZE)
        .unwrap();
    assert!(
        changed(&before, &impact, label + Vec2::Y * 6.0, 11) > 8,
        "impact at {label:?}"
    );

    encounter
        .script
        .push(ServerMessage::ProjectileEnded(ProjectileEnd {
            id: 20,
            tick: shot.due + 3,
            result: ProjectileResult::Attack(MeleeOutcome::Hit {
                damage: 9,
                health: 75,
            }),
            ..end
        }));
    encounter.session.update(Duration::from_millis(170));
    let online = encounter.session.online().unwrap();
    assert_eq!(online.selected_target().unwrap().health, 75);
    assert!(online.damage_numbers().any(|(_, damage, _)| damage == 9));
}
