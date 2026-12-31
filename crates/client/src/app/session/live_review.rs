//! Opt-in playthroughs with the game server, TCP and two offscreen client sessions.

use std::cell::RefCell;
use std::fmt::Write as _;
use std::io::Write as _;
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};

use glam::{Vec2, Vec3, Vec3Swizzles};
use rol_protocol::{
    Action, ActorKind, Attribute, CommandOutcome, CommandRefusal, Conditions, InventoryState,
    ProgressionState, ServerMessage,
};

use super::Session;
use crate::app::assets::{asset_root, cooked_root};
use crate::app::cli::WorldOptions;
use crate::app::click::ClickTarget;
use crate::app::cooked::{REGION, read_manifest};
use crate::app::online::Online;
use crate::net::{ClientMessage, ConditionedLink, Link, NetEvent, TcpLink, Traffic};
use crate::render::{GpuContext, OffscreenTarget};
use crate::scene::camera::{OrbitCamera, ViewMode};
use crate::ui::{Catalogs, EquipmentSlot, Language};

const WIDTH: u32 = 980;
const HEIGHT: u32 = 610;
const SIZE: Vec2 = Vec2::new(WIDTH as f32, HEIGHT as f32);
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(8);
const FIGHT_TIMEOUT: Duration = Duration::from_secs(30);

struct LocalServer(Child);

impl Drop for LocalServer {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[derive(Default)]
struct Transcript {
    received: Vec<ServerMessage>,
    sent: Vec<ClientMessage>,
}

type Messages = Rc<RefCell<Transcript>>;

/// Observes the wire on the client side of the conditioner without changing delivery.
struct RecordedLink {
    link: Box<dyn Link>,
    messages: Messages,
}

impl Link for RecordedLink {
    fn receive(&mut self, events: &mut Vec<NetEvent>) {
        let start = events.len();
        self.link.receive(events);
        self.messages
            .borrow_mut()
            .received
            .extend(events[start..].iter().map(|event| match event {
                NetEvent::Message(message) => message.clone(),
                NetEvent::Lost(reason) => panic!("live client lost the link: {reason}"),
            }));
    }

    fn send(&mut self, message: &ClientMessage) {
        self.messages.borrow_mut().sent.push(message.clone());
        self.link.send(message);
    }

    fn traffic(&self) -> Traffic {
        self.link.traffic()
    }
}

struct Peer {
    name: &'static str,
    id: u64,
    session: Session,
    screen: OffscreenTarget,
    messages: Messages,
}

impl Peer {
    fn online(&self) -> &Online {
        self.session.online().expect("the review peer is online")
    }

    fn inventory(&self) -> Option<InventoryState> {
        self.messages
            .borrow()
            .received
            .iter()
            .rev()
            .find_map(|message| {
                if let ServerMessage::Inventory(state) = message {
                    Some(**state)
                } else {
                    None
                }
            })
    }

    fn progression(&self) -> ProgressionState {
        self.inventory()
            .and_then(|inventory| inventory.progression)
            .expect("the server supplied an owner progression snapshot")
    }

    fn position(&self, id: u64) -> Vec3 {
        self.online()
            .mirrors
            .get(id)
            .expect("the target is visible")
            .drawn()
    }

    fn entity_pixel(&self, id: u64, position: Vec3) -> Option<Vec2> {
        let view = self.session.cameras.active().viewpoint();
        [
            Vec3::ZERO,
            Vec3::X * 0.2,
            Vec3::NEG_X * 0.2,
            Vec3::Z * 0.2,
            Vec3::NEG_Z * 0.2,
        ]
        .into_iter()
        .find_map(|offset| {
            (0..22).find_map(|index| {
                let at = position + offset + Vec3::Y * (0.06 + index as f32 * 0.06);
                let pixel = view.project(at, SIZE)?;
                (self.session.click_target(pixel) == Some(ClickTarget::Entity(id))).then_some(pixel)
            })
        })
    }

    fn click(&mut self, pixel: Vec2, expected: ClickTarget) {
        assert_eq!(
            self.session.click_target(pixel),
            Some(expected),
            "{} at {pixel}",
            self.name
        );
        self.session.click(expected);
    }

    fn click_entity_twice(&mut self, id: u64, position: Vec3) {
        let pixel = self
            .entity_pixel(id, position)
            .unwrap_or_else(|| panic!("{} cannot point at {id} at {position}", self.name));
        self.click(pixel, ClickTarget::Entity(id));
        self.click(pixel, ClickTarget::Entity(id));
    }

    fn promote(&mut self, column: usize, row: usize, class: u16) {
        let pixel = Vec2::new(50.0 + 126.0 * column as f32, 270.0 + 22.0 * row as f32);
        self.click(
            pixel,
            ClickTarget::Character(Some(Action::Promote { class })),
        );
    }

    fn buy(&mut self, attribute: Attribute) {
        let column = match attribute {
            Attribute::Strength => 0.0,
            Attribute::Dexterity => 1.0,
            _ => panic!("the review builds invest in Strength and Dexterity"),
        };
        self.click(
            Vec2::new(50.0 + column * 126.0, 190.0),
            ClickTarget::Character(Some(Action::Allocate { attribute })),
        );
    }

    fn equip(&mut self, item: u16) {
        let index = self
            .inventory()
            .unwrap()
            .bag
            .iter()
            .position(|slot| {
                slot.and_then(rol_protocol::BagEntry::equipment)
                    .is_some_and(|entry| entry.definition == item)
            })
            .expect("the dropped weapon was collected");
        self.click_bag(EquipmentSlot::Bag(index));
    }

    fn click_bag(&mut self, slot: EquipmentSlot) {
        let expected = self
            .online()
            .inventory_click(slot)
            .expect("the bag action is visible");
        self.click(
            crate::ui::inventory_slot_center(slot, SIZE),
            ClickTarget::Interface(Some(expected)),
        );
    }

    fn stack_slot(&self, definition: u16) -> Option<usize> {
        self.online().inventory_snapshot().bag.iter().position(|entry| matches!(
            entry, Some(rol_protocol::BagEntry::Stack(stack)) if stack.definition == definition
        ))
    }

    fn loaded(&self, category: rol_protocol::AmmoCategory) -> Option<rol_protocol::StackState> {
        self.online().inventory_snapshot().loaded[category.index()]
    }

    fn passive(&self, skill: u16) -> rol_protocol::PassiveState {
        self.progression()
            .passives
            .into_iter()
            .flatten()
            .find(|state| state.skill == skill)
            .unwrap()
    }

    fn capture(&mut self, gpu: &GpuContext, output: &Path, tag: &str) {
        gpu.queue
            .submit(Some(self.session.render(gpu, self.screen.view())));
        let image = self.screen.read(gpu).unwrap();
        std::fs::write(output.join(format!("{tag}.bmp")), image.to_bmp()).unwrap();
    }
}

struct Playthrough {
    server: LocalServer,
    peers: [Peer; 2],
    gpu: GpuContext,
    output: PathBuf,
    notes: String,
    last_frame: Instant,
}

impl Playthrough {
    fn start(review: &str) -> Self {
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap();
        let output = workspace
            .join("target")
            .join("live-review")
            .join(format!("{review}-{}", std::process::id()));
        std::fs::create_dir_all(&output).unwrap();

        let assets = asset_root();
        let tables = rol_data::Tables::read_with(rol_sim::TICK, |file| {
            std::fs::read(assets.join("tables").join(file))
        })
        .unwrap();
        let texts = Catalogs::parse(
            &std::fs::read_to_string(assets.join("text").join("en.ftl")).unwrap(),
            &std::fs::read_to_string(assets.join("text").join("pt-BR.ftl")).unwrap(),
        )
        .unwrap();
        let manifest = read_manifest(&cooked_root(), REGION).unwrap();

        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = socket.local_addr().unwrap();
        drop(socket);
        let binary = workspace.join("target").join("debug").join(format!(
            "rol-infrastructure{}",
            std::env::consts::EXE_SUFFIX
        ));
        let log = std::fs::File::create(output.join("server.log")).unwrap();
        let mut server = LocalServer(
            Command::new(binary)
                .current_dir(workspace)
                .args([
                    "--listen",
                    &address.to_string(),
                    "--test-profile",
                    "Mobility=Mobility",
                ])
                .env("RUST_LOG", "rol_infrastructure=info")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(log)
                .spawn()
                .expect("build rol-infrastructure before running the live review"),
        );
        let start = Instant::now();
        while TcpStream::connect_timeout(&address, Duration::from_millis(100)).is_err() {
            assert!(
                server.0.try_wait().unwrap().is_none() && start.elapsed() < RESPONSE_TIMEOUT,
                "server did not start, see {}",
                output.join("server.log").display()
            );
            std::thread::sleep(Duration::from_millis(25));
        }

        let gpu = GpuContext::headless().unwrap();
        let connect = |name, language, conditioned| {
            let (link, welcome) = TcpLink::connect(
                address,
                name,
                manifest.source,
                tables.hash(),
                RESPONSE_TIMEOUT,
            )
            .unwrap();
            let link: Box<dyn Link> = if conditioned {
                let conditions = Conditions::new(
                    Duration::from_millis(150),
                    Duration::from_millis(20),
                    0.02,
                    2026,
                );
                let start = Instant::now();
                Box::new(ConditionedLink::new(
                    Box::new(link),
                    conditions,
                    Box::new(move || start.elapsed()),
                ))
            } else {
                Box::new(link)
            };
            let messages = Messages::default();
            let mut online = Online::new(
                Box::new(RecordedLink {
                    link,
                    messages: messages.clone(),
                }),
                address.to_string(),
                &welcome,
            );
            online
                .set_combat_presentation(&tables, &texts, language)
                .unwrap();
            let spawn = crate::scene::character::SPAWN;
            let mut session = Session::new_at(
                &gpu,
                OffscreenTarget::FORMAT,
                WIDTH,
                HEIGHT,
                1,
                spawn,
                &WorldOptions::default(),
            )
            .unwrap();
            session.make_reproducible();
            session.go_online(online);
            session.toggle_bag();
            session.toggle_character();
            let ground = session.scene.ground.height(11.0, 12.0).unwrap();
            session.cameras.view = ViewMode::Main;
            session.cameras.main = OrbitCamera {
                target: Vec3::new(11.0, ground + 0.6, 12.0),
                distance: 9.0,
                yaw: 0.34,
                pitch: 0.53,
                ..OrbitCamera::default()
            };
            Peer {
                name,
                id: welcome.player,
                session,
                messages,
                screen: OffscreenTarget::new(&gpu, WIDTH, HEIGHT),
            }
        };
        let peers = [
            connect("Strength", Language::BrazilianPortuguese, false),
            connect("Mobility", Language::English, true),
        ];
        let notes = format!(
            "Two TCP clients rendered at {WIDTH} x {HEIGHT} on {} ({:?})\n\
             Strength has a direct link. Mobility has 150 ms RTT, 20 ms jitter and 2% loss.\n\
             The server stages and heals between fights. Combat time excludes staging and loot.\n\n",
            gpu.adapter.name, gpu.adapter.backend,
        );
        let mut play = Self {
            server,
            peers,
            gpu,
            output,
            notes,
            last_frame: Instant::now(),
        };
        play.wait("the initial snapshots", RESPONSE_TIMEOUT, |play| {
            play.peers.iter().all(|peer| {
                peer.inventory()
                    .is_some_and(|entry| entry.progression.is_some())
            })
        });
        play
    }

    fn wait(&mut self, reason: &str, timeout: Duration, predicate: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        loop {
            let now = Instant::now();
            let elapsed = now.saturating_duration_since(self.last_frame);
            self.last_frame = now;
            for peer in &mut self.peers {
                peer.session.update(elapsed);
            }
            if predicate(self) {
                return;
            }
            assert!(
                start.elapsed() < timeout,
                "timed out waiting for {reason}, see {}",
                self.output.display()
            );
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    fn console(&mut self, command: &str) {
        let input = self.server.0.stdin.as_mut().unwrap();
        writeln!(input, "{command}").unwrap();
        input.flush().unwrap();
    }

    fn stage(&mut self, active: usize) -> f32 {
        // Separate the two routes so the second character can point at its own loot.
        let z = if active == 0 { 13.0 } else { 20.0 };
        let observer_z = z - 4.0;
        self.console(&format!("teleport {} 9 {z}", self.peers[active].name));
        self.console(&format!(
            "teleport {} 9 {observer_z}",
            self.peers[1 - active].name
        ));
        self.console(&format!("heal {}", self.peers[active].name));
        self.wait("both field positions", RESPONSE_TIMEOUT, |play| {
            let own = |index: usize| play.peers[index].online().own_now();
            own(active).distance(Vec2::new(9.0, z)) < 0.2
                && own(1 - active).distance(Vec2::new(9.0, observer_z)) < 0.2
        });
        for peer in &mut self.peers {
            let ground = peer.session.scene.ground.height(11.0, z - 1.0).unwrap();
            peer.session.cameras.main.target = Vec3::new(11.0, ground + 0.6, z - 1.0);
        }
        z
    }

    fn capture(&mut self, active: usize, tag: &str) {
        self.peers[active].capture(&self.gpu, &self.output, tag);
    }

    fn collect_stack(&mut self, active: usize, since: usize, definition: u16) -> u16 {
        let stack = |play: &Self| {
            play.peers[active].messages.borrow().received[since..]
                .iter()
                .find_map(|message| match message {
                    ServerMessage::StackAppeared {
                        id,
                        position,
                        quantity,
                        definition: actual,
                        ..
                    } if *actual == definition => Some((
                        *id,
                        Vec3::new(position.x, position.y, position.z),
                        *quantity,
                    )),
                    _ => None,
                })
        };
        self.wait("the stack drop", RESPONSE_TIMEOUT, |play| {
            stack(play).is_some()
        });
        let (drop, position, quantity) = stack(self).unwrap();
        self.collect_drop(active, drop, position);
        quantity
    }

    fn collect_drop(&mut self, active: usize, drop: u64, position: Vec3) {
        self.wait("the drop is pickable on screen", RESPONSE_TIMEOUT, |play| {
            play.peers[active].entity_pixel(drop, position).is_some()
        });
        let sent = self.peers[active].messages.borrow().sent.len();
        self.peers[active].click_entity_twice(drop, position);
        assert!(matches!(
            self.action_result(active, sent, Action::PickUp { drop }),
            CommandOutcome::Applied { .. }
        ));
    }

    fn collect_coins(&mut self, active: usize, since: usize) {
        let coin = |play: &Self| {
            play.peers[active].messages.borrow().received[since..]
                .iter()
                .find_map(|message| match message {
                    ServerMessage::DropAppeared {
                        id,
                        position,
                        equipment: None,
                        ..
                    } => Some((*id, Vec3::new(position.x, position.y, position.z))),
                    _ => None,
                })
        };
        self.wait("the coin drop", RESPONSE_TIMEOUT, |play| {
            coin(play).is_some()
        });
        let (drop, position) = coin(self).unwrap();
        self.collect_drop(active, drop, position);
    }

    fn collect_ranged_loot(&mut self, active: usize, since: usize, weapon: u16) {
        assert_eq!(self.collect_stack(active, since, weapon + 8), 24);
        match weapon {
            3 => {
                assert_eq!(self.collect_stack(active, since, 14), 3);
            }
            5 => {
                assert_eq!(self.collect_stack(active, since, 10), 1);
            }
            _ => {}
        }
        self.collect_coins(active, since);
    }

    fn load(&mut self, active: usize, definition: u16, category: rol_protocol::AmmoCategory) {
        self.wait(
            "the ammunition stack is in the bag",
            RESPONSE_TIMEOUT,
            |play| play.peers[active].stack_slot(definition).is_some(),
        );
        let slot = self.peers[active].stack_slot(definition).unwrap();
        self.peers[active].click_bag(EquipmentSlot::Bag(slot));
        self.wait(
            "the chosen ammunition is loaded",
            RESPONSE_TIMEOUT,
            |play| {
                play.peers[active]
                    .loaded(category)
                    .is_some_and(|stack| stack.definition == definition)
            },
        );
    }

    fn state(&self, active: usize) -> ProgressionState {
        self.peers[active].progression()
    }

    fn action_result(&mut self, active: usize, sent_from: usize, action: Action) -> CommandOutcome {
        let result = |play: &Self| {
            let messages = play.peers[active].messages.borrow();
            let request = messages.sent[sent_from..]
                .iter()
                .find_map(|message| match message {
                    ClientMessage::Action {
                        request,
                        action: actual,
                        ..
                    } if *actual == action => Some(*request),
                    _ => None,
                })?;
            messages.received.iter().find_map(|message| match message {
                ServerMessage::ActionResult {
                    request: actual,
                    outcome,
                } if *actual == request => Some(*outcome),
                _ => None,
            })
        };
        self.wait("the correlated action result", RESPONSE_TIMEOUT, |play| {
            result(play).is_some()
        });
        result(self).unwrap()
    }

    fn fight(&mut self, active: usize, kind: u16, cast: bool, collect: bool) -> u64 {
        let z = self.stage(active);
        let seen = self.peers[active].messages.borrow().received.len();
        self.console(&format!("spawn {kind} 12 {z}"));
        let spawned = |play: &Self| {
            play.peers[active].messages.borrow().received[seen..]
                .iter()
                .find_map(|message| match message {
                    ServerMessage::ActorAppeared(actor)
                        if actor.what == (ActorKind::Monster { kind }) =>
                    {
                        Some(actor.id)
                    }
                    _ => None,
                })
        };
        self.wait("the test monster", RESPONSE_TIMEOUT, |play| {
            spawned(play).is_some()
        });
        let target = spawned(self).unwrap();
        let own = self.peers[active].id;
        let initial_xp = self.state(active);
        let time = Instant::now();
        if cast {
            let peer = &mut self.peers[active];
            let feet = peer.position(target);
            let pixel = peer
                .session
                .cameras
                .active()
                .viewpoint()
                .project(feet, SIZE)
                .unwrap();
            peer.session.aim_skill();
            let aim = peer.session.click_target(pixel).unwrap();
            assert!(matches!(aim, ClickTarget::Ground(_)));
            peer.session.click(aim);
            self.wait(
                "Ground Burst contributes applied damage",
                RESPONSE_TIMEOUT,
                |play| {
                    play.peers[1 - active].messages.borrow().received.iter().any(|message| matches!(
                    message, ServerMessage::SkillHit { caster, defender, damage: 12, .. }
                        if *caster == own && *defender == target
                ))
                },
            );
        }
        let feet = self.peers[active].position(target);
        self.peers[active].click_entity_twice(target, feet);
        let death = |play: &Self| {
            play.peers[active].messages.borrow().received[seen..]
                .iter()
                .find_map(|message| match message {
                    ServerMessage::Death { actor, tick, .. } if *actor == target => Some(*tick),
                    _ => None,
                })
        };
        self.wait("kill and private XP award", FIGHT_TIMEOUT, |play| {
            death(play).is_some() && play.state(active) != initial_xp
        });
        let fight_end = death(self).unwrap();
        let after = self.state(active);
        writeln!(self.notes, "{} kind {kind}, kill tick {fight_end}, {:.2} s from input to award, level {}, {}/{} XP",
            self.peers[active].name, time.elapsed().as_secs_f64(), after.level, after.experience,
            after.threshold.unwrap_or_default()).unwrap();
        if collect {
            let drop = |play: &Self| {
                play.peers[active].messages.borrow().received[seen..]
                    .iter()
                    .find_map(|message| match message {
                        ServerMessage::DropAppeared {
                            id,
                            position,
                            equipment: Some(visual),
                            ..
                        } if *visual == kind => {
                            Some((*id, Vec3::new(position.x, position.y, position.z)))
                        }
                        _ => None,
                    })
            };
            self.wait("the weapon drop", RESPONSE_TIMEOUT, |play| {
                drop(play).is_some()
            });
            let (id, position) = drop(self).unwrap();
            self.wait(
                "the weapon is pickable on screen",
                RESPONSE_TIMEOUT,
                |play| play.peers[active].entity_pixel(id, position).is_some(),
            );
            self.peers[active].click_entity_twice(id, position);
            self.wait("the weapon in the bag", RESPONSE_TIMEOUT, |play| {
                play.peers[active]
                    .inventory()
                    .unwrap()
                    .bag
                    .iter()
                    .filter_map(|entry| entry.and_then(rol_protocol::BagEntry::equipment))
                    .any(|item| item.definition == kind)
            });
        }
        fight_end
    }

    fn inspect_remote(&mut self, active: usize, expected_maximum: u32, tag: &str) {
        let observer = 1 - active;
        let id = self.peers[active].id;
        let feet = self.peers[observer].position(id);
        let pixel = self.peers[observer]
            .entity_pixel(id, feet)
            .expect("the observer can select the player");
        self.peers[observer].click(pixel, ClickTarget::Entity(id));
        self.wait("remote maximum health drawn", RESPONSE_TIMEOUT, |play| {
            play.peers[observer]
                .online()
                .selected_target()
                .is_some_and(|target| target.maximum == expected_maximum)
        });
        self.capture(observer, tag);
    }

    fn check_hand(&mut self, active: usize, expected: &str) {
        let peer = &self.peers[active];
        let hand = peer.online().character_view().unwrap().hand;
        assert_eq!(hand, expected);
        writeln!(self.notes, "{} hand comparison: {hand}", peer.name).unwrap();
    }

    fn buy_passive(&mut self, active: usize, skill: u16, rank: u8, enabled: bool) {
        let sent = self.peers[active].messages.borrow().sent.len();
        let action = Action::LearnPassive { skill, rank };
        let pixel = Vec2::new(
            (WIDTH as f32 - 384.0) * 0.5 + 18.0,
            112.0 + 55.0 * f32::from(skill - 2),
        );
        self.peers[active].click(pixel, ClickTarget::SkillBook(Some(action)));
        assert!(matches!(
            self.action_result(active, sent, action),
            CommandOutcome::Applied { .. }
        ));
        self.wait(
            "the purchased rank and its activation",
            RESPONSE_TIMEOUT,
            |play| {
                let passive = play.peers[active].passive(skill);
                passive.rank == rank
                    && passive.active == enabled
                    && play.peers[active]
                        .online()
                        .skill_book_view()
                        .is_some_and(|view| {
                            view.state
                                .passives
                                .into_iter()
                                .flatten()
                                .any(|entry| entry == passive)
                        })
            },
        );
    }
}

#[test]
#[ignore = "manual two-client progression review, needs local TCP, the built server and a GPU"]
fn live_review_progression() {
    run_live_progression(false);
}

#[test]
#[ignore = "manual two-client passive review, needs local TCP, the built server and a GPU"]
fn live_review_passives() {
    run_live_progression(true);
}

fn run_live_progression(review_passives: bool) {
    let _ = env_logger::Builder::from_env(
        env_logger::Env::default()
            .default_filter_or("warn,rol_client::app::session::live_review=info"),
    )
    .is_test(true)
    .try_init();
    let mut play = Playthrough::start("progression");
    log::info!("live review artifacts: {}", play.output.display());

    for (active, (first_class, second_class, final_health, weapon, attribute, prefix)) in [
        (2, 6, 125, 1, Attribute::Strength, "strength"),
        (4, 11, 117, 2, Attribute::Dexterity, "mobility"),
    ]
    .into_iter()
    .enumerate()
    {
        let observer_initial = play.peers[1 - active].inventory().unwrap();
        assert_eq!(play.state(active).level, 1);
        play.capture(active, &format!("{prefix}-entry"));
        let sent = play.peers[active].messages.borrow().sent.len();
        play.peers[active].buy(attribute);
        assert_eq!(
            play.action_result(active, sent, Action::Allocate { attribute }),
            CommandOutcome::Refused(CommandRefusal::NoAttributePoints),
        );
        assert_eq!(play.state(active).attribute_points, 0);
        play.capture(active, &format!("{prefix}-denial"));
        let sent = play.peers[active].messages.borrow().sent.len();
        play.peers[active].promote(0, active, first_class);
        assert_eq!(
            play.action_result(active, sent, Action::Promote { class: first_class }),
            CommandOutcome::Refused(CommandRefusal::LevelRequired),
        );

        if active == 0 {
            play.fight(active, 1, true, true);
            assert_eq!(
                (play.state(active).level, play.state(active).experience),
                (1, 15)
            );
        }
        play.fight(active, 2, false, active == 1);
        let level_two = play.state(active);
        assert_eq!(
            (
                level_two.level,
                level_two.attribute_points,
                level_two.skill_points
            ),
            (2, 2, 1)
        );
        play.capture(active, &format!("{prefix}-first-level"));

        play.peers[active].promote(0, active, first_class);
        play.wait("first class promotion", RESPONSE_TIMEOUT, |play| {
            play.state(active).class == first_class
        });
        assert_eq!(
            play.state(active).maximum_health,
            if active == 0 { 111 } else { 107 }
        );
        play.peers[active].equip(weapon);
        play.wait("equipment in the current hand", RESPONSE_TIMEOUT, |play| {
            play.peers[active]
                .inventory()
                .unwrap()
                .main_hand
                .is_some_and(|item| item.definition == weapon)
        });
        play.check_hand(
            active,
            if active == 0 {
                "ATQ 20  INT 1,20s  ALC 2,4m"
            } else {
                "ATK 16  INT 0.80s  RNG 1.6m"
            },
        );
        let attack_before = play.peers[active].inventory().unwrap().hand.attack;
        let speed_before = play.state(active).speed;
        for points_left in [1, 0] {
            let sent = play.peers[active].messages.borrow().sent.len();
            play.peers[active].buy(attribute);
            assert!(matches!(
                play.action_result(active, sent, Action::Allocate { attribute }),
                CommandOutcome::Applied { .. }
            ));
            assert_eq!(play.state(active).attribute_points, points_left);
        }
        assert_eq!(
            play.peers[active].inventory().unwrap().hand.attack,
            attack_before + 1
        );
        play.check_hand(
            active,
            if active == 0 {
                "ATQ 21  INT 1,20s  ALC 2,4m"
            } else {
                "ATK 17  INT 0.80s  RNG 1.6m"
            },
        );
        play.capture(active, &format!("{prefix}-first-class-invested"));
        if active == 1 {
            let speed = play.state(active).speed;
            let player = play.peers[active].id;
            assert!(speed > speed_before);
            play.wait("observer receives the speed from the allocation", RESPONSE_TIMEOUT, |play| {
                play.peers[1-active].messages.borrow().received.iter().any(|message| matches!(
                    message, ServerMessage::ActorWalked { id, walk } if *id == player && walk.speed == speed
                ))
            });
            writeln!(
                play.notes,
                "Mobility walk speed {:.1} -> {:.1} m/s on both clients",
                speed_before, speed
            )
            .unwrap();
        }

        let passive = if active == 0 { 3 } else { 5 };
        if review_passives {
            let item = play.peers[active].inventory().unwrap().main_hand.unwrap();
            let sent = play.peers[active].messages.borrow().sent.len();
            play.peers[active].click(
                Vec2::new(WIDTH as f32 - 220.0, 106.0),
                ClickTarget::Interface(Some(super::super::click::InventoryClick::Action(
                    Action::Unequip {
                        item: item.instance,
                    },
                ))),
            );
            assert!(matches!(
                play.action_result(
                    active,
                    sent,
                    Action::Unequip {
                        item: item.instance
                    }
                ),
                CommandOutcome::Applied { .. }
            ));
            play.peers[active].session.toggle_skill_book();
            play.capture(active, &format!("{prefix}-passive-entry"));
            play.buy_passive(active, passive, 1, false);
            assert_eq!(play.state(active).skill_points, 0);
            play.capture(active, &format!("{prefix}-passive-inactive"));
            play.peers[active].equip(weapon);
            play.wait("the weapon activates rank one", RESPONSE_TIMEOUT, |play| {
                play.peers[active].passive(passive).active
            });
            play.capture(active, &format!("{prefix}-passive-equipped"));
            play.peers[active].session.toggle_skill_book();
        }

        for _ in 0..if active == 0 { 3 } else { 4 } {
            play.fight(active, 2, false, false);
        }
        let level_four = play.state(active);
        assert_eq!(
            (
                level_four.level,
                level_four.attribute_points,
                level_four.skill_points
            ),
            (4, 4, if review_passives { 2 } else { 3 })
        );
        assert_eq!(level_four.experience, if active == 0 { 0 } else { 15 });
        play.peers[active].promote(usize::from(active == 1), 0, second_class);
        play.wait("second class promotion", RESPONSE_TIMEOUT, |play| {
            play.state(active).class == second_class
        });
        assert_eq!(play.state(active).maximum_health, final_health);
        play.wait(
            "accepted class drawn in the character panel",
            RESPONSE_TIMEOUT,
            |play| {
                play.peers[active]
                    .online()
                    .character_view()
                    .is_some_and(|view| {
                        view.class == (if active == 0 { "Cavaleiro" } else { "Scout" })
                    })
            },
        );
        play.capture(active, &format!("{prefix}-second-class"));
        play.inspect_remote(active, final_health, &format!("{prefix}-observer"));
        if review_passives {
            let before = play.peers[active].inventory().unwrap().hand.attack;
            play.peers[active].session.toggle_skill_book();
            play.buy_passive(active, passive, 2, true);
            let after = play.peers[active].inventory().unwrap().hand.attack;
            assert_eq!(after - before, if active == 0 { 2 } else { 1 });
            assert_eq!(play.state(active).skill_points, 0);
            play.capture(active, &format!("{prefix}-passive-rank-two"));
            play.peers[active].session.toggle_skill_book();
            writeln!(play.notes, "{prefix}: rank one was learned with an empty hand, equipping activated it, and rank two raised attack from {before} to {after}").unwrap();
        }
        assert_eq!(
            play.peers[1 - active].inventory().unwrap(),
            observer_initial
        );
        writeln!(play.notes, "{} second tier with {final_health} maximum health shown by both clients; observer inventory unchanged",
            play.peers[active].name).unwrap();
    }
    std::fs::write(play.output.join("review.txt"), &play.notes).unwrap();
    log::info!("{}", play.notes);
}

#[test]
#[ignore = "needs a built server, cooked assets, loopback and a GPU"]
fn live_review_active_skills() {
    use rol_protocol::{CastOutcome, EffectKind, MeleeOutcome};

    let mut play = Playthrough::start("active-skills");
    for peer in &mut play.peers {
        peer.session.toggle_bag();
        peer.session.toggle_character();
    }
    let caster = play.peers[0].id;
    let ally = play.peers[1].id;
    play.console("teleport Strength 9 13");
    play.console("teleport Mobility 11 12");
    play.wait(
        "the staged positions and visible ally",
        RESPONSE_TIMEOUT,
        |play| {
            play.peers[0].online().mirrors.get(ally).is_some()
                && play.peers[1]
                    .online()
                    .own_now()
                    .distance(Vec2::new(11.0, 12.0))
                    < 0.2
        },
    );
    let seen = play.peers[0].messages.borrow().received.len();
    play.console("spawn 2 12 12");
    let find_monster = |play: &Playthrough| {
        play.peers[0].messages.borrow().received[seen..]
            .iter()
            .find_map(|message| match message {
                ServerMessage::ActorAppeared(actor)
                    if actor.what == (ActorKind::Monster { kind: 2 }) =>
                {
                    Some(actor.id)
                }
                _ => None,
            })
    };
    play.wait("the staged monster lands a hit", RESPONSE_TIMEOUT, |play| {
        find_monster(play).is_some_and(|monster| {
            play.peers[1].messages.borrow().received.iter().any(|message| matches!(message,
                ServerMessage::Strike { attacker, defender, outcome: MeleeOutcome::Hit { .. } | MeleeOutcome::Critical { .. }, .. }
                if *attacker == monster && *defender == ally))
        })
    });
    let monster = find_monster(&play).unwrap();

    let select = |play: &mut Playthrough, index: usize, actor: u64| {
        let pixel = play.peers[index]
            .entity_pixel(actor, play.peers[index].position(actor))
            .unwrap();
        play.peers[index].click(pixel, ClickTarget::Entity(actor));
    };
    select(&mut play, 0, ally);
    play.peers[0].session.use_skill(1);
    play.wait("both peers see applied healing and the owner sees mana", RESPONSE_TIMEOUT, |play| {
        play.peers.iter().all(|peer| {
            peer.online().combat_feedback().any(|(_, outcome, _)| matches!(outcome, crate::ui::CombatFeedback::Heal(amount) if amount > 0))
        }) && play.peers[0].online().skill_view(false).is_some_and(|view| view.mana.is_some_and(|(_, mana, _)| mana < 24))
    });
    play.capture(0, "strength-heal");
    play.capture(1, "mobility-heal");
    play.wait("the shared cooldown ends", RESPONSE_TIMEOUT, |play| {
        play.peers[0]
            .online()
            .skill_view(false)
            .is_some_and(|view| {
                view.others[1]
                    .as_ref()
                    .is_some_and(|slot| slot.status == "Pronta")
            })
    });
    play.peers[0].session.use_skill(2);
    play.peers[0].session.cancel_skill();
    play.wait(
        "the cancelled cast is visible and privately correlated",
        RESPONSE_TIMEOUT,
        |play| {
            play.peers[0]
                .messages
                .borrow()
                .received
                .iter()
                .any(|message| {
                    matches!(
                        message,
                        ServerMessage::CastFinished {
                            outcome: CastOutcome::Cancelled,
                            ..
                        }
                    )
                })
                && play.peers[1]
                    .messages
                    .borrow()
                    .received
                    .iter()
                    .any(|message| {
                        matches!(message,
                ServerMessage::CastCue { cast, phase: rol_protocol::CastPhase::Cancelled, .. }
                if cast.caster == caster && cast.skill == 8)
                    })
        },
    );
    play.capture(0, "strength-cancel");
    play.peers[0].session.use_skill(2);
    play.wait("Wind Step is active and both peers have the authoritative walk", RESPONSE_TIMEOUT, |play| {
        play.peers[0].online().skill_view(false).is_some_and(|view| {
            view.effects.iter().flatten().any(|effect| effect.kind == EffectKind::Haste)
        }) && play.peers.iter().all(|peer| peer.messages.borrow().received.iter().any(|message| {
            matches!(message, ServerMessage::ActorWalked { id, walk } if *id == caster && (walk.speed - 5.28).abs() < 0.001)
        }))
    });
    play.capture(0, "strength-wind-step");

    play.wait("Binding Thorn is ready", RESPONSE_TIMEOUT, |play| {
        play.peers[0]
            .online()
            .skill_view(false)
            .is_some_and(|view| {
                view.others[2]
                    .as_ref()
                    .is_some_and(|slot| slot.status == "Pronta")
            })
    });
    select(&mut play, 0, monster);
    select(&mut play, 1, monster);
    play.peers[0].session.use_skill(3);
    play.wait(
        "both peers show slow and poison",
        RESPONSE_TIMEOUT,
        |play| {
            play.peers.iter().all(|peer| {
                let effects = peer.online().selected_effects();
                effects
                    .iter()
                    .flatten()
                    .any(|effect| effect.kind == EffectKind::Slow)
                    && effects
                        .iter()
                        .flatten()
                        .any(|effect| effect.kind == EffectKind::Poison)
            })
        },
    );
    play.capture(0, "strength-timed-effects");
    play.capture(1, "mobility-timed-effects");
    play.wait("a poison pulse and effect expiry on both peers", RESPONSE_TIMEOUT, |play| {
        play.peers.iter().all(|peer| {
            peer.online().selected_effects().iter().all(Option::is_none)
                && peer.messages.borrow().received.iter().any(|message| matches!(message,
                    ServerMessage::PoisonPulse { source, target, damage: 2, .. } if *source == caster && *target == monster))
        })
    });
    play.capture(0, "strength-expired");
    play.capture(1, "mobility-expired");
    writeln!(play.notes, "The direct client used Field Mend on the conditioned player, who had taken monster damage. Both displayed the heal. The conditioned client saw Wind Step cancellation and both clients saw the resulting 5.28 m/s walk after a successful cast. Both displayed Binding Thorn slow and poison and observed pulse damage before expiry. Staging used teleports and an aggressive monster.").unwrap();
    std::fs::write(play.output.join("review.txt"), &play.notes).unwrap();
}

fn ranged_review_spawn(play: &mut Playthrough, kind: u16, at: Vec2) -> u64 {
    let start = play.peers[0].messages.borrow().received.len();
    play.console(&format!("spawn {kind} {} {}", at.x, at.y));
    let find = |play: &Playthrough| {
        play.peers[0].messages.borrow().received[start..]
            .iter()
            .find_map(|message| match message {
                ServerMessage::ActorAppeared(actor)
                    if actor.what == (ActorKind::Monster { kind }) =>
                {
                    Some(actor.id)
                }
                _ => None,
            })
    };
    play.wait(
        "both clients see the ranged encounter monster",
        RESPONSE_TIMEOUT,
        |play| {
            find(play).is_some_and(|id| {
                play.peers
                    .iter()
                    .all(|peer| peer.online().mirrors.get(id).is_some())
            })
        },
    );
    find(play).unwrap()
}

fn look_at_range(play: &mut Playthrough, center: Vec3, distance: f32, pitch: f32) {
    for peer in &mut play.peers {
        peer.session.cameras.main.target = center;
        peer.session.cameras.main.distance = distance;
        peer.session.cameras.main.pitch = pitch;
    }
    play.wait("the encounter cameras", RESPONSE_TIMEOUT, |_| true);
}

fn ranged_review_shot(
    play: &mut Playthrough,
    active: usize,
    target: u64,
    visual: u16,
    label: &str,
) {
    use rol_protocol::{MeleeOutcome, ProjectileResult};
    let feet = play.peers[active].position(target);
    play.peers[active].click_entity_twice(target, feet);
    let observer = &mut play.peers[1 - active];
    let observer_bag_open = observer.session.bag_open;
    if observer_bag_open {
        observer.session.toggle_bag();
    }
    let pixel = observer
        .entity_pixel(target, observer.position(target))
        .expect("the observer can select the ranged target with the bag closed");
    observer.click(pixel, ClickTarget::Entity(target));
    let attacker = play.peers[active].id;
    for viewer in [active, 1 - active] {
        play.wait("a projectile in flight", RESPONSE_TIMEOUT, |play| {
            play.peers[viewer]
                .online()
                .flight_progress(attacker, target)
                .is_some_and(|progress| progress >= 0.25)
        });
        play.capture(
            viewer,
            &format!("{label}-flight-{}", play.peers[viewer].name),
        );
        assert!(play.peers[viewer].session.projectile_counts().drawn > 0);
    }
    let hit = |play: &Playthrough, index: usize| {
        play.peers[index]
            .messages
            .borrow()
            .received
            .iter()
            .find_map(|message| match message {
                ServerMessage::ProjectileEnded(shot)
                    if shot.attacker == attacker
                        && shot.defender == target
                        && matches!(
                            shot.result,
                            ProjectileResult::Attack(
                                MeleeOutcome::Hit { .. } | MeleeOutcome::Critical { .. }
                            )
                        ) =>
                {
                    Some(*shot)
                }
                _ => None,
            })
    };
    play.wait(
        "the same authorized ranged impact on both links",
        FIGHT_TIMEOUT,
        |play| hit(play, 0).is_some_and(|shot| hit(play, 1) == Some(shot)),
    );
    let impact = hit(play, active).unwrap();
    let release = play.peers[active]
        .messages
        .borrow()
        .received
        .iter()
        .find_map(|message| match message {
            ServerMessage::ProjectileLaunched(shot) if shot.id == impact.id => Some(*shot),
            _ => None,
        })
        .unwrap();
    assert_eq!(release.visual, visual);
    assert_eq!(impact.tick, release.due);
    let ProjectileResult::Attack(
        MeleeOutcome::Hit { damage, .. } | MeleeOutcome::Critical { damage, .. },
    ) = impact.result
    else {
        unreachable!("the agreed result is a landed attack");
    };
    play.wait(
        "the impact feedback is drawn on both clients",
        RESPONSE_TIMEOUT,
        |play| {
            play.peers.iter().all(|peer| {
                let feet = peer.position(target);
                peer.online().damage_numbers().any(|(anchor, shown, _)| {
                    shown == damage && anchor.xz().distance(feet.xz()) < 0.2
                })
            })
        },
    );
    for viewer in 0..play.peers.len() {
        play.capture(
            viewer,
            &format!("{label}-impact-{}", play.peers[viewer].name),
        );
    }
    if observer_bag_open {
        play.peers[1 - active].session.toggle_bag();
    }
    writeln!(
        play.notes,
        "{label}: visual {visual}, projectile {}, release {}, arrival {}, {:?}",
        release.id, release.release, impact.tick, impact.result
    )
    .unwrap();
}

fn ranged_review_swap_in_flight(play: &mut Playthrough, target: u64) {
    let attacker = play.peers[0].id;
    let feet = play.peers[0].position(target);
    play.peers[0].click_entity_twice(target, feet);
    let launch = |play: &Playthrough| {
        play.peers[0]
            .messages
            .borrow()
            .received
            .iter()
            .find_map(|message| match message {
                ServerMessage::ProjectileLaunched(shot)
                    if shot.attacker == attacker && shot.defender == target =>
                {
                    Some(*shot)
                }
                _ => None,
            })
    };
    play.wait(
        "a launcher release before the swap",
        RESPONSE_TIMEOUT,
        |play| launch(play).is_some(),
    );
    let shot = launch(play).unwrap();
    assert_eq!(shot.visual, 5);
    play.peers[0].session.toggle_bag();
    play.peers[0].equip(3);
    play.wait(
        "the bow appears while the stone is in flight",
        RESPONSE_TIMEOUT,
        |play| {
            play.peers[0].online().actor_equipment(attacker) == Some(3)
                && play.peers[0]
                    .online()
                    .flight_progress(attacker, target)
                    .is_some()
        },
    );
    play.capture(0, "launcher-flight-after-bow-swap");
    play.peers[0].session.toggle_bag();

    let end = |peer: &Peer| {
        peer.messages
            .borrow()
            .received
            .iter()
            .find_map(|message| match message {
                ServerMessage::ProjectileEnded(arrival) if arrival.id == shot.id => Some(*arrival),
                _ => None,
            })
    };
    play.wait(
        "the original shot arrives on both links",
        RESPONSE_TIMEOUT,
        |play| end(&play.peers[0]).is_some_and(|arrival| end(&play.peers[1]) == Some(arrival)),
    );
    let arrival = end(&play.peers[0]).unwrap();
    assert_eq!(arrival.tick, shot.due);
    assert!(matches!(
        arrival.result,
        rol_protocol::ProjectileResult::Attack(_)
    ));
    writeln!(play.notes, "Launcher shot {} continued after equipping the bow and arrived at tick {} on both links: {:?}.", shot.id, arrival.tick, arrival.result).unwrap();
}

fn terrain_cover_fixture(ground: &impl rol_world::Ground) -> Option<(Vec2, Vec2, Vec2)> {
    let point = |at: Vec2| {
        let gradient = ground.gradient(at.x, at.y)?;
        rol_sim::is_walkable(gradient).then_some(())?;
        Some(Vec3::new(at.x, ground.height(at.x, at.y)? + 1.0, at.y))
    };
    let blocked = |a: Vec3, b: Vec3| ground.raycast(a, b - a, 0.0, a.distance(b)).is_some();
    for x in (-405..405).step_by(2) {
        for z in (-405..405).step_by(2) {
            let origin = Vec2::new(x as f32, z as f32);
            let Some(a) = point(origin) else { continue };
            for offset in [
                Vec2::new(12.0, 0.0),
                Vec2::new(0.0, 12.0),
                Vec2::new(9.0, 8.0),
                Vec2::new(9.0, -8.0),
                Vec2::new(6.0, 11.0),
                Vec2::new(6.0, -11.0),
                Vec2::new(11.0, 6.0),
                Vec2::new(11.0, -6.0),
            ] {
                let target = origin + offset;
                let Some(b) = point(target) else { continue };
                let middle = (a + b) * 0.5;
                if ground
                    .height(middle.x, middle.z)
                    .is_none_or(|height| height < middle.y)
                    || !blocked(a, b)
                {
                    continue;
                }
                let direction = offset.normalize();
                for length in [6.0, 4.0, 3.0] {
                    let corrected = (target + direction * length).round();
                    if point(corrected).is_some_and(|c| !blocked(c, b)) {
                        return Some((origin, target, corrected));
                    }
                }
            }
        }
    }
    None
}

#[test]
#[ignore = "needs a built server, cooked assets, loopback and a GPU"]
fn live_review_ranged_projectiles() {
    let mut play = Playthrough::start("ranged-projectiles");
    for peer in &mut play.peers {
        peer.session.toggle_character();
    }
    for (weapon, active, label) in [(3, 0, "bow"), (4, 1, "crossbow"), (5, 0, "launcher")] {
        let since = play.peers[active].messages.borrow().received.len();
        play.fight(active, weapon, true, true);
        let definition = weapon + 8;
        let category = if weapon == 5 {
            rol_protocol::AmmoCategory::Shell
        } else {
            rol_protocol::AmmoCategory::Arrow
        };
        play.collect_ranged_loot(active, since, weapon);
        play.load(active, definition, category);
        play.peers[active].equip(weapon);
        play.wait(
            "the earned main hand and its public visual",
            RESPONSE_TIMEOUT,
            |play| {
                play.peers[active]
                    .inventory()
                    .unwrap()
                    .main_hand
                    .is_some_and(|item| item.definition == weapon)
                    && play.peers[1 - active]
                        .online()
                        .actor_equipment(play.peers[active].id)
                        == Some(weapon)
            },
        );
        play.capture(active, &format!("{label}-hand"));
        play.peers[active].session.toggle_bag();
        let z = play.stage(active);
        let target = ranged_review_spawn(&mut play, 1, Vec2::new(16.0, z));
        let ground = play.peers[active]
            .session
            .scene
            .ground
            .height(12.0, z)
            .unwrap();
        look_at_range(
            &mut play,
            Vec3::new(12.0, ground + 0.7, z - 1.0),
            11.0,
            0.60,
        );
        ranged_review_shot(&mut play, active, target, weapon, label);
        play.peers[active].session.toggle_bag();
    }

    let z = play.stage(0);
    let swap_target = ranged_review_spawn(&mut play, 1, Vec2::new(17.0, z));
    let ground = play.peers[0].session.scene.ground.height(13.0, z).unwrap();
    look_at_range(
        &mut play,
        Vec3::new(13.0, ground + 0.7, z - 1.0),
        12.0,
        0.60,
    );
    play.peers[0].session.toggle_bag();
    ranged_review_swap_in_flight(&mut play, swap_target);

    let (origin, target, corrected) = terrain_cover_fixture(&play.peers[1].session.scene.ground)
        .expect("the authored region has a ridge between nearby walkable points");
    for (index, at) in [(1, origin), (0, corrected)] {
        play.console(&format!(
            "teleport {} {} {}",
            play.peers[index].name, at.x, at.y
        ));
    }
    play.wait("both cover review positions", RESPONSE_TIMEOUT, |play| {
        play.peers[1].online().own_now().distance(origin) < 0.2
            && play.peers[0].online().own_now().distance(corrected) < 0.2
    });
    let cover = ranged_review_spawn(&mut play, 1, target);
    let target_y = play.peers[1]
        .session
        .scene
        .ground
        .height(target.x, target.y)
        .unwrap();
    look_at_range(
        &mut play,
        Vec3::new(target.x, target_y + 0.8, target.y),
        14.0,
        1.02,
    );
    let feet = play.peers[1].position(cover);
    play.peers[1].session.toggle_bag();
    play.peers[1].click_entity_twice(cover, feet);
    play.wait("private terrain cover feedback", RESPONSE_TIMEOUT, |play| {
        play.peers[1]
            .online()
            .skill_view(false)
            .is_some_and(|skills| skills.refusal == Some("Terrain blocks the shot"))
    });
    assert!(
        !play.peers[0]
            .messages
            .borrow()
            .received
            .iter()
            .any(|message| matches!(message,
                ServerMessage::RangedAttackBlocked { defender, .. } if *defender == cover
            ))
    );
    play.capture(1, "crossbow-cover");
    play.console(&format!(
        "teleport Mobility {} {}",
        corrected.x, corrected.y
    ));
    play.wait(
        "the shooter reaches a clear position",
        RESPONSE_TIMEOUT,
        |play| play.peers[1].online().own_now().distance(corrected) < 0.2,
    );
    ranged_review_shot(&mut play, 1, cover, 4, "crossbow-corrected");
    assert_eq!(
        play.peers[1].online().skill_view(false).unwrap().refusal,
        None
    );
    writeln!(play.notes, "Terrain cover from {origin:?} to {target:?}; a clear release from {corrected:?}. Cover feedback was private.").unwrap();
    std::fs::write(play.output.join("review.txt"), &play.notes).unwrap();
}

#[test]
#[ignore = "needs a built server, cooked assets, loopback and a GPU"]
fn live_review_consumables_inventory() {
    use rol_protocol::{AmmoCategory, CommandRefusal};
    let mut play = Playthrough::start("consumables-inventory");
    for peer in &mut play.peers {
        peer.session.toggle_character();
    }
    let active = 0;
    let received = |play: &Playthrough| play.peers[active].messages.borrow().received.len();
    let since = received(&play);
    play.fight(active, 1, true, true);
    assert_eq!(play.collect_stack(active, since, 6), 2);
    assert_eq!(play.collect_stack(active, since, 8), 1);
    play.collect_coins(active, since);
    play.capture(active, "four-drops-collected");

    play.console("heal Strength");
    let medicine = play.peers[active].stack_slot(6).unwrap();
    let sent = play.peers[active].messages.borrow().sent.len();
    play.peers[active].click_bag(EquipmentSlot::Bag(medicine));
    assert_eq!(
        play.action_result(
            active,
            sent,
            Action::UseConsumable {
                slot: medicine as u8,
                definition: 6,
            }
        ),
        CommandOutcome::Refused(CommandRefusal::ResourceFull)
    );
    play.capture(active, "medicine-denied-at-full-health");

    let since = received(&play);
    play.fight(active, 2, true, true);
    assert_eq!(play.collect_stack(active, since, 7), 2);
    assert_eq!(play.collect_stack(active, since, 9), 1);
    play.collect_coins(active, since);
    let food = play.peers[active].stack_slot(8).unwrap();
    let sent = play.peers[active].messages.borrow().sent.len();
    let seen = received(&play);
    let own = play.peers[active].id;
    play.peers[active].click_bag(EquipmentSlot::Bag(food));
    assert!(matches!(
        play.action_result(
            active,
            sent,
            Action::UseConsumable {
                slot: food as u8,
                definition: 8,
            }
        ),
        CommandOutcome::Applied { .. }
    ));
    play.wait("a food recovery pulse", RESPONSE_TIMEOUT, |play| {
        play.peers[active].messages.borrow().received[seen..].iter().any(|message|
            matches!(message, ServerMessage::HealthRestored { actor, .. } if *actor == own))
    });
    play.capture(active, "food-recovery");
    let sent = play.peers[active].messages.borrow().sent.len();
    play.peers[active].click_bag(EquipmentSlot::Bag(medicine));
    assert!(matches!(
        play.action_result(
            active,
            sent,
            Action::UseConsumable {
                slot: medicine as u8,
                definition: 6,
            }
        ),
        CommandOutcome::Applied { .. }
    ));
    play.capture(active, "medicine-and-shared-cooldown");

    for (weapon, ammo, category) in [
        (3, 11, AmmoCategory::Arrow),
        (5, 13, AmmoCategory::Shell),
        (4, 12, AmmoCategory::Arrow),
    ] {
        let since = received(&play);
        play.fight(active, weapon, true, true);
        play.collect_ranged_loot(active, since, weapon);
        play.load(active, ammo, category);
        play.peers[active].equip(weapon);
        play.wait("the new main hand", RESPONSE_TIMEOUT, |play| {
            play.peers[active]
                .inventory()
                .unwrap()
                .main_hand
                .is_some_and(|item| item.definition == weapon)
        });
    }
    assert_eq!(
        play.peers[active]
            .loaded(AmmoCategory::Arrow)
            .unwrap()
            .definition,
        12
    );
    assert_eq!(
        play.peers[active]
            .loaded(AmmoCategory::Shell)
            .unwrap()
            .definition,
        13
    );
    play.capture(active, "both-slots-loaded");
    play.capture(1, "observer-private-bag");

    let sent = play.peers[active].messages.borrow().sent.len();
    play.peers[active].click_bag(EquipmentSlot::Loaded(AmmoCategory::Arrow));
    assert!(matches!(
        play.action_result(
            active,
            sent,
            Action::UnloadAmmunition {
                category: AmmoCategory::Arrow,
                definition: 12,
            }
        ),
        CommandOutcome::Applied { .. }
    ));
    let z = play.stage(active);
    let target = ranged_review_spawn(&mut play, 2, Vec2::new(16.0, z));
    let y = play.peers[active]
        .session
        .scene
        .ground
        .height(12.0, z)
        .unwrap();
    look_at_range(&mut play, Vec3::new(12.0, y + 0.7, z - 1.0), 11.0, 0.60);
    let position = play.peers[active].position(target);
    play.peers[active].session.toggle_bag();
    play.peers[active].click_entity_twice(target, position);
    play.wait(
        "the server denies an empty ammo slot",
        RESPONSE_TIMEOUT,
        |play| {
            play.peers[active]
                .messages
                .borrow()
                .received
                .iter()
                .any(|message| matches!(message, ServerMessage::RangedAttackEmpty { .. }))
        },
    );
    assert!(
        !play.peers[1]
            .messages
            .borrow()
            .received
            .iter()
            .any(|message| matches!(
                message,
                ServerMessage::RangedAttackEmpty { .. } | ServerMessage::AmmunitionSpent { .. }
            ))
    );
    play.peers[active].session.toggle_bag();
    play.capture(active, "empty-arrows-shells-still-loaded");
    play.load(active, 12, AmmoCategory::Arrow);
    play.peers[active].session.toggle_bag();
    ranged_review_shot(&mut play, active, target, 4, "resumed-fire");
    writeln!(play.notes, "Collected all four distinct drops from one kill using mouse hit tests. Confirmed full-health denial, food pulses, instant recovery, two independent loaded slots, private empty-slot denial and a shot after reloading.").unwrap();
    std::fs::write(play.output.join("review.txt"), &play.notes).unwrap();
}

#[test]
#[ignore = "requires the built server, cooked assets, TCP and a GPU"]
fn live_review_equipment_degree() {
    use crate::ui::UpgradeButton;
    use rol_protocol::{EquipmentAction, EquipmentOutcome, SocketState};

    fn inspect(
        play: &mut Playthrough,
        active: usize,
        button: UpgradeButton,
        action: EquipmentAction,
    ) -> CommandOutcome {
        let item = play.peers[active]
            .online()
            .inventory_snapshot()
            .main_hand
            .unwrap()
            .instance;
        let sent = play.peers[active].messages.borrow().sent.len();
        play.peers[active].click_bag(EquipmentSlot::Upgrade(button));
        play.capture(
            active,
            match button {
                UpgradeButton::Refine => "refine-quote",
                UpgradeButton::Socket => "gem-confirmation",
                UpgradeButton::Repair => "repair-quote",
            },
        );
        play.peers[active].click_bag(EquipmentSlot::ConfirmUpgrade);
        play.action_result(active, sent, Action::ModifyEquipment { item, action })
    }

    fn supply(play: &mut Playthrough, active: usize, since: usize, definition: u16) -> u16 {
        let shipment = |play: &Playthrough| {
            play.peers[active].messages.borrow().received[since..]
                .iter()
                .find_map(|message| match message {
                    ServerMessage::StackAppeared {
                        id,
                        position,
                        quantity,
                        definition: actual,
                        ..
                    } if *actual == definition => Some((
                        *id,
                        Vec3::new(position.x, position.y, position.z),
                        *quantity,
                    )),
                    _ => None,
                })
        };
        play.wait("the upgrade supply drop", RESPONSE_TIMEOUT, |play| {
            shipment(play).is_some()
        });
        let (drop, position, quantity) = shipment(play).unwrap();
        let previous = play.peers[active].session.cameras.main;
        let camera = &mut play.peers[active].session.cameras.main;
        camera.target = position + Vec3::Y * 0.3;
        camera.distance = 6.0;
        camera.pitch = 1.2;
        play.wait("the framed supply is visible", RESPONSE_TIMEOUT, |play| {
            play.peers[active].entity_pixel(drop, position).is_some()
        });
        play.collect_drop(active, drop, position);
        play.peers[active].session.cameras.main = previous;
        quantity
    }

    let mut play = Playthrough::start("equipment-degree");
    for peer in &mut play.peers {
        peer.session.toggle_character();
    }
    let active = 0;
    play.peers[active].session.toggle_bag();
    for kind in [1, 3, 4] {
        let since = play.peers[active].messages.borrow().received.len();
        play.fight(active, kind, true, true);
        play.collect_coins(active, since);
        // Clear each group's supplies before reusing the same spawn position.
        for (definition, quantity) in match kind {
            1 => [(6, 2), (8, 1)],
            3 => [(11, 24), (14, 3)],
            4 => [(12, 24), (15, 1)],
            _ => unreachable!(),
        } {
            assert_eq!(supply(&mut play, active, since, definition), quantity);
        }
    }
    play.peers[active].session.toggle_bag();
    play.peers[active].equip(1);
    play.wait("the Waystaff is equipped", RESPONSE_TIMEOUT, |play| {
        play.peers[active]
            .online()
            .inventory_snapshot()
            .main_hand
            .is_some()
    });
    play.peers[active].click_bag(EquipmentSlot::InspectHand);
    let item = play.peers[active]
        .online()
        .inventory_snapshot()
        .main_hand
        .unwrap();
    assert_eq!(item.socket, SocketState::Empty);
    let gem_slot = play.peers[active].stack_slot(15).unwrap() as u8;
    assert!(matches!(
        inspect(
            &mut play,
            active,
            UpgradeButton::Socket,
            EquipmentAction::Socket {
                slot: gem_slot,
                definition: 15
            }
        ),
        CommandOutcome::Equipment {
            outcome: EquipmentOutcome::Socketed,
            ..
        }
    ));
    assert!(matches!(
        inspect(
            &mut play,
            active,
            UpgradeButton::Refine,
            EquipmentAction::Refine { grade: 0 }
        ),
        CommandOutcome::Equipment {
            outcome: EquipmentOutcome::Refined,
            ..
        }
    ));
    play.capture(active, "refined-and-socketed");

    let result = inspect(
        &mut play,
        active,
        UpgradeButton::Refine,
        EquipmentAction::Refine { grade: 1 },
    );
    assert!(matches!(
        result,
        CommandOutcome::Equipment {
            outcome: EquipmentOutcome::Refined | EquipmentOutcome::RefinementFailed,
            ..
        }
    ));
    writeln!(play.notes, "Attempt at +2 over production TCP: {result:?}.").unwrap();
    play.capture(active, "refine-result");
    let equipped = |play: &Playthrough| {
        play.peers[active]
            .online()
            .inventory_snapshot()
            .main_hand
            .unwrap()
    };

    play.peers[active].session.toggle_bag();
    for _ in 0..20 {
        if equipped(&play).condition == 0 {
            break;
        }
        let z = play.stage(active);
        let monster = ranged_review_spawn(&mut play, 1, Vec2::new(12.0, z));
        let position = play.peers[active].position(monster);
        play.peers[active].click_entity_twice(monster, position);
        play.wait("a defeated monster or a broken hand", FIGHT_TIMEOUT, |play| {
            equipped(play).condition == 0 || play.peers[active].messages.borrow().received.iter()
                .any(|message| matches!(message, ServerMessage::Death { actor, .. } if *actor == monster))
        });
    }
    play.peers[active].session.toggle_bag();
    assert_eq!(equipped(&play).condition, 0);
    play.capture(active, "broken-main-hand");
    play.capture(1, "observer-broken-weapon-still-visible");

    let z = play.stage(active);
    let target = ranged_review_spawn(&mut play, 1, Vec2::new(12.0, z));
    let position = play.peers[active].position(target);
    let sent = play.peers[active].messages.borrow().sent.len();
    play.peers[active].click_entity_twice(target, position);
    assert_eq!(
        play.action_result(active, sent, Action::Attack { target }),
        CommandOutcome::Refused(CommandRefusal::BrokenWeapon)
    );
    play.capture(active, "broken-attack-refused");
    let quote = equipped(&play).repair_quote;
    assert!(matches!(
        inspect(
            &mut play,
            active,
            UpgradeButton::Repair,
            EquipmentAction::Repair { quote }
        ),
        CommandOutcome::Equipment {
            outcome: EquipmentOutcome::Repaired,
            ..
        }
    ));
    let repaired = equipped(&play);
    assert_eq!(
        (repaired.instance, repaired.condition, repaired.socket),
        (item.instance, 24, SocketState::Filled(15))
    );
    play.capture(active, "repaired-same-item");

    play.peers[1].session.toggle_bag();
    play.fight(1, 1, true, true);
    play.peers[1].session.toggle_bag();
    play.peers[1].equip(1);
    play.wait(
        "the conditioned client's Waystaff",
        RESPONSE_TIMEOUT,
        |play| {
            play.peers[1]
                .online()
                .inventory_snapshot()
                .main_hand
                .is_some()
        },
    );
    play.peers[1].click_bag(EquipmentSlot::InspectHand);
    play.capture(1, "equipment-detail-en");
    writeln!(play.notes, "Verified authored condition through basic combat, the broken-attack refusal, a repair costing {quote} coins, and visibility on the English conditioned client.").unwrap();
    std::fs::write(play.output.join("review.txt"), &play.notes).unwrap();
}
