use glam::Vec4;

use super::*;
use crate::render::shadow::{Cascade, ShadowSettings, ShadowView, fit_cascades};
use crate::render::skin::{JointMatrix, VertexSkin};
use crate::render::{
    DrawKind, FarFrame, GpuContext, Image, Material, MaterialId, MeshData, MeshId, MeshInstance,
    MeshPlacement, OffscreenTarget, RenderFrame, Renderer, ShadowCasters, ShadowFrame,
    TerrainFrame, TextureFiltering, Viewpoint,
};
use crate::scene::animated_actors::{
    ActorVisualInput, AnimatedActors, Look, MotionEvent, VisualTime,
};
use crate::scene::animation::{CharacterAssets, CharacterVisual, MeshParts};
use crate::scene::batch::MeshBatchBuilder;
use crate::scene::lod::Frustum;

const SIZE: Vec2 = Vec2::new(512.0, 320.0);
const BASES: [Vec3; 2] = [Vec3::new(-1.2, 1.0, 0.0), Vec3::new(1.15, 1.0, 0.0)];
const SOCKET: Vec3 = Vec3::new(0.55, 0.0, 0.0);

struct Fixture {
    context: GpuContext,
    target: OffscreenTarget,
    renderer: Renderer,
    posed: MeshId,
    cube: MeshId,
    red: MaterialId,
    green: MaterialId,
    floor: MaterialId,
    view: Viewpoint,
    lighting: Lighting,
    shadows: ShadowSettings,
}

impl Fixture {
    fn new() -> Self {
        let context = GpuContext::headless().expect("the skinning acceptance test needs a GPU");
        let target = OffscreenTarget::new(&context, SIZE.x as u32, SIZE.y as u32);
        let mut renderer = Renderer::new(
            &context.device,
            &context.queue,
            OffscreenTarget::FORMAT,
            SIZE.x as u32,
            SIZE.y as u32,
            TextureFiltering { anisotropy: 1 },
            context.downlevel,
        );
        let cube = renderer.add_mesh(&context.device, &MeshData::cube());
        let mut posed = MeshData::cube();
        for vertex in &mut posed.vertices {
            vertex.position = vertex.position.map(|coordinate| coordinate * 0.32);
        }
        let vertices = vec![
            VertexSkin {
                joints: [0; 4],
                weights: [1.0, 0.0, 0.0, 0.0]
            };
            posed.vertices.len()
        ];
        let posed = renderer
            .add_skinned_mesh(&context.device, &posed, &vertices, 1)
            .expect("the acceptance GPU supports vertex skinning");
        let mut material = |tint| {
            renderer.add_material(
                &context.device,
                Material {
                    base_color: None,
                    tint,
                    uv_scale: Vec2::ONE,
                    alpha: crate::render::AlphaMode::Opaque,
                    alpha_factor: 1.0,
                    double_sided: false,
                },
            )
        };
        let red = material(Vec3::new(0.95, 0.035, 0.03));
        let green = material(Vec3::new(0.025, 0.82, 0.05));
        let floor = material(Vec3::splat(0.66));
        let eye = Vec3::new(0.0, 3.4, 8.0);
        let view = Viewpoint {
            eye,
            forward: (Vec3::Y * 0.9 - eye).normalize(),
            vertical_fov: 0.78,
        };
        let lighting = Lighting {
            direction_to_sun: Vec3::new(0.9, 1.4, 0.8).normalize(),
            sun_color: Vec3::ONE,
            ambient_sky: Vec3::splat(0.24),
            ambient_ground: Vec3::splat(0.18),
        };
        let shadows = ShadowSettings {
            resolution: 1024,
            ..Scene::default().shadows
        };
        Self {
            context,
            target,
            renderer,
            posed,
            cube,
            red,
            green,
            floor,
            view,
            lighting,
            shadows,
        }
    }

    fn draw(&mut self, pose: [Vec3; 2], item: bool, shadowed: bool) -> Image {
        let mut main = MeshBatchBuilder::default();
        let mut casters = MeshBatchBuilder::default();
        let floor = MeshInstance {
            mesh: self.cube,
            material: self.floor,
            model: Mat4::from_translation(Vec3::new(0.0, -0.05, 0.0))
                * Mat4::from_scale(Vec3::new(5.0, 0.05, 5.0)),
        };
        main.push_instance(&floor);
        casters.push_instance(&floor);
        for (palette, base) in BASES.into_iter().enumerate() {
            let placement = MeshPlacement {
                model: Mat4::from_translation(base),
                tint: Vec4::ZERO,
                fade: 1.0,
                palette: palette as u32,
            };
            main.push(DrawKind::Object, self.posed, 0, self.red, placement);
            casters.push(DrawKind::Object, self.posed, 0, self.red, placement);
        }
        if item {
            let attachment = MeshInstance {
                mesh: self.cube,
                material: self.green,
                model: Mat4::from_translation(BASES[0] + pose[0] + SOCKET)
                    * Mat4::from_scale(Vec3::new(0.13, 0.22, 0.12)),
            };
            main.push_instance(&attachment);
            casters.push_instance(&attachment);
        }
        let joint_palettes: [JointMatrix; 2] =
            pose.map(|delta| Mat4::from_translation(delta).to_cols_array_2d());
        let mut cascades = Vec::new();
        if shadowed {
            fit_cascades(
                &ShadowView {
                    viewpoint: self.view,
                    aspect_ratio: SIZE.x / SIZE.y,
                    direction_to_sun: self.lighting.direction_to_sun,
                    reach: 28.0,
                    highest_shadow_caster: 3.0,
                },
                &self.shadows,
                &mut cascades,
            );
        }
        self.draw_batches(main, casters, &joint_palettes, &cascades)
    }

    fn draw_batches(
        &mut self,
        mut main: MeshBatchBuilder,
        mut casters: MeshBatchBuilder,
        joint_palettes: &[JointMatrix],
        cascades: &[Cascade],
    ) -> Image {
        main.finish();
        casters.finish();
        let shadows = ShadowFrame {
            settings: &self.shadows,
            cascades,
            casters: [ShadowCasters {
                meshes: casters.batch(),
                ..ShadowCasters::default()
            }; crate::render::shadow::MAX_CASCADES],
            fade_start: 26.0,
            reach: 28.0,
            tint: false,
        };
        let device = &self.context.device;
        let queue = &self.context.queue;
        let frame = RenderFrame {
            viewpoint: self.view,
            lighting: &self.lighting,
            sky: &CRACK_TEST_SKY,
            fog: &NO_FOG,
            terrain: TerrainFrame {
                batches: &[],
                nodes: &[],
                lod_center: Vec3::ZERO,
                tint_lod: false,
                ring: None,
                decal: None,
            },
            meshes: main.batch(),
            joint_palettes,
            far: FarFrame::default(),
            shadows,
            lines: &[],
            glyphs: &[],
            post: Default::default(),
            emitters: &[],
            mipmaps: true,
        };
        self.renderer.prepare(device, queue, &frame);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        self.renderer.render(&mut encoder, self.target.view());
        queue.submit(Some(encoder.finish()));
        self.target.read(&self.context).unwrap()
    }

    fn color(&self, image: &Image, point: Vec3) -> Vec3 {
        let at = self
            .view
            .project(point, SIZE)
            .expect("the probe is in view");
        let [r, g, b, _] = image.pixel(at.x as u32, at.y as u32);
        Vec3::from([r, g, b].map(rol_cooked::texture::srgb_byte_to_linear))
    }
}

fn red(color: Vec3) -> bool {
    color.x > 0.2 && color.x > color.y * 3.0 && color.x > color.z * 3.0
}

fn green(color: Vec3) -> bool {
    color.y > 0.2 && color.y > color.x * 3.0 && color.y > color.z * 3.0
}

#[test]
#[ignore = "needs a GPU; run cargo xtask accept"]
fn acceptance_character_study_walks_with_the_exported_rigs() {
    let mut setup = plain(ViewMode::Character);
    setup.world.capsule_actors = false;
    setup.world.character_study = true;
    setup.walk_to = Some(Vec2::new(14.0, 15.0));
    let capture = |setup| render(21, 480, 300, setup).expect("the authored rigs render");
    let with_item = capture(setup);
    setup.world.no_held_item = true;
    let without_item = capture(setup);
    assert!(with_item.scene.character.drawn().x > 10.0);
    assert_eq!(
        with_item.scene.character.drawn(),
        without_item.scene.character.drawn()
    );
    assert_eq!(with_item.camera, without_item.camera);
    assert!(with_item.counts.objects.triangles > without_item.counts.objects.triangles);
    assert_ne!(with_item.image.rgba, without_item.image.rgba);
}

#[test]
#[ignore = "needs a GPU; run cargo xtask accept"]
fn acceptance_skinned_pose_and_socket_follow_animation() {
    let mut fixture = Fixture::new();
    let first = [Vec3::new(-0.62, 0.42, 0.0), Vec3::new(0.62, 0.0, 0.0)];
    let next = [Vec3::new(0.3, 0.0, 0.0), Vec3::new(-0.38, 0.56, 0.0)];
    let initial = fixture.draw(first, true, true);
    let posed = fixture.draw(next, true, true);
    for index in 0..2 {
        let before = BASES[index] + first[index];
        let after = BASES[index] + next[index];
        assert!(
            red(fixture.color(&initial, before)),
            "missing first pose {index}"
        );
        assert!(
            red(fixture.color(&posed, after)),
            "missing second pose {index}"
        );
        assert!(
            !red(fixture.color(&initial, after)),
            "second pose leaked into the first frame"
        );
    }
    let attachment = BASES[0] + next[0] + SOCKET;
    assert!(green(fixture.color(&posed, attachment)));
    let detached = fixture.draw(next, false, true);
    assert!(!green(fixture.color(&detached, attachment)));
    for index in 0..2 {
        assert!(red(fixture.color(&detached, BASES[index] + next[index])));
    }
    let without_shadows = fixture.draw(next, false, false);
    let sun = fixture.lighting.direction_to_sun;
    for index in 0..2 {
        let center = BASES[index] + next[index];
        let shadow = center - sun * (center.y / sun.y);
        let found = fixture.color(&detached, shadow);
        let lit = fixture.color(&without_shadows, shadow);
        assert!(
            found.x + 0.15 < lit.x,
            "pose {index} did not cast at {shadow}: {found} vs {lit}"
        );
    }
}

#[test]
#[ignore = "needs a GPU; run cargo xtask accept"]
fn acceptance_animated_bounds_cover_pose_and_socket() {
    use crate::scene::animation::tests::test_character;
    use rol_cooked::character::{Role, Track, Transform};

    let mut fixture = Fixture::new();
    let depth = 8.0;
    let edge = depth * (fixture.view.vertical_fov * 0.5).tan() * SIZE.x / SIZE.y;
    let rest = fixture.view.eye + fixture.view.forward * depth + Vec3::X * (edge + 1.05);
    let shift = 1.6;
    let moved = rest - Vec3::X * shift;
    let socket = moved - Vec3::X * 0.52;
    let mut asset = test_character();
    asset.mesh_bind = Transform::IDENTITY;
    asset.joints[0].inverse_bind = Mat4::from_translation(-Vec3::Y).to_cols_array();
    let Track::Translation(keys) = &mut asset.clips[0].channels[0].track else {
        panic!("the fixture translates its hand");
    };
    keys[1].value = [-2.0 * shift, 1.0, 0.0];
    asset.hand.offset.translation = [-0.52, -1.0, 0.0];
    let mut idle = asset.clips[0].clone();
    idle.markers.clear();
    idle.channels.clear();
    asset.roles[Role::Idle as usize] = 1;
    asset.clips.push(idle);
    // The palette moves the whole red cube. Keep its CPU bounds in the same mesh space.
    asset.mesh.vertices = MeshData::cube()
        .vertices
        .into_iter()
        .map(|vertex| rol_cooked::MeshVertex {
            position: vertex.position.map(|coordinate| coordinate * 0.32),
            normal: vertex.normal,
            uv: vertex.uv,
        })
        .collect();
    asset.weights = vec![
        rol_cooked::character::SkinWeights {
            joints: [0; 4],
            weights: [1.0, 0.0, 0.0, 0.0],
        };
        asset.mesh.vertices.len()
    ];
    let body = || {
        CharacterVisual::new(
            asset.clone(),
            MeshParts {
                mesh: fixture.posed,
                materials: vec![fixture.red],
            },
        )
    };
    let mut rigid = MeshData::cube();
    for vertex in &mut rigid.vertices {
        vertex.position = vertex.position.map(|coordinate| coordinate * 0.16);
    }
    let item = fixture.renderer.add_mesh(&fixture.context.device, &rigid);
    let mut actors = AnimatedActors::new(CharacterAssets {
        player: body(),
        monsters: [body(), body()],
        held: std::collections::BTreeMap::from([(
            1,
            (
                MeshParts {
                    mesh: item,
                    materials: vec![fixture.green],
                },
                rigid.bounds(),
            ),
        )]),
    });

    let origin = fixture.view.render_origin();
    let mut cascades = Vec::new();
    fit_cascades(
        &ShadowView {
            viewpoint: fixture.view,
            aspect_ratio: SIZE.x / SIZE.y,
            direction_to_sun: fixture.lighting.direction_to_sun,
            reach: 28.0,
            highest_shadow_caster: 3.0,
        },
        &fixture.shadows,
        &mut cascades,
    );
    let mut edge_cascade = cascades[0];
    // Move the light box sideways until the animated body is inside and the rest body is outside.
    let light = edge_cascade.basis.of(moved.as_dvec3());
    edge_cascade.light_center.x = light.x + 0.27 - edge_cascade.half_size;
    edge_cascade.light_center.y = light.y;
    edge_cascade.light_depth = (light.z + 3.0, light.z - 4.0);
    edge_cascade.band = 0.008;
    let camera_frustum = Frustum::of_view(&fixture.view, SIZE.x / SIZE.y);
    let shadow_frustum = Frustum::of_cascade(&edge_cascade, origin);
    let body_half = Vec3::splat(0.32);
    assert!(!camera_frustum.intersects(rest - body_half, rest + body_half));
    assert!(!shadow_frustum.intersects(rest - body_half, rest + body_half));
    assert!(camera_frustum.intersects(moved - body_half, moved + body_half));
    assert!(shadow_frustum.intersects(moved - body_half, moved + body_half));

    let input = ActorVisualInput {
        id: 1,
        look: Look::Player,
        feet: rest,
        facing: Vec2::Y,
        alive: true,
        predicted: false,
        discontinuity: 0,
        equipment: Some(1),
        cast: None,
    };
    let time = VisualTime {
        own: 1,
        remote_tick: 40.0,
        own_vitality_tick: 40.0,
        own_cast_tick: 40.0,
        elapsed: 2.0,
        delta: 0.05,
    };
    let mut main = MeshBatchBuilder::default();
    let mut casters = MeshBatchBuilder::default();
    actors.update(&[input], &[], time, 8.0);
    assert_eq!(actors.extract(&mut main, &camera_frustum, true), 0);

    actors.update(
        &[input],
        &[MotionEvent::Contact {
            presentation: rol_protocol::MeleePresentation {
                visual: Some(1),
                interval_ticks: 15,
            },
            attacker: 1,
            defender: 2,
            tick: 40,
        }],
        time,
        8.0,
    );
    assert_eq!(actors.extract(&mut main, &camera_frustum, true), 1);
    assert_eq!(actors.extract(&mut casters, &shadow_frustum, false), 1);
    let floor = MeshInstance {
        mesh: fixture.cube,
        material: fixture.floor,
        model: Mat4::from_translation(Vec3::NEG_Y * 0.05)
            * Mat4::from_scale(Vec3::new(8.0, 0.05, 8.0)),
    };
    main.push_instance(&floor);
    let shadowed = fixture.draw_batches(main, casters, actors.palettes(), &[edge_cascade]);
    assert!(red(fixture.color(&shadowed, moved)));
    assert!(green(fixture.color(&shadowed, socket)));
    let sun = fixture.lighting.direction_to_sun;
    let shadow = moved - sun * (moved.y / sun.y);
    let mut main = MeshBatchBuilder::default();
    actors.extract(&mut main, &camera_frustum, true);
    main.push_instance(&floor);
    let lit = fixture.draw_batches(main, MeshBatchBuilder::default(), actors.palettes(), &[]);
    let a = fixture.color(&shadowed, shadow);
    let b = fixture.color(&lit, shadow);
    assert!(a.x + 0.15 < b.x, "the pose casts at {shadow}: {a} vs {b}");
}

#[test]
#[ignore = "needs a GPU; run cargo xtask accept"]
fn acceptance_skinned_combat_presents_authoritative_impact() {
    use crate::app::assets::{asset_root, cooked_root};
    use crate::app::capture::scripted_welcome;
    use crate::app::online::Online;
    use crate::app::props::AssetSource;
    use crate::app::session::Session;
    use crate::net::ScriptedLink;
    use crate::ui::{Catalogs, Language};
    use rol_cooked::character::{CookedCharacter, IMPACT_MARKER, Role};
    use std::time::Duration;

    let context = GpuContext::headless().unwrap();
    let target = OffscreenTarget::new(&context, SIZE.x as u32, SIZE.y as u32);
    let mut session = Session::new_at(
        &context,
        OffscreenTarget::FORMAT,
        SIZE.x as u32,
        SIZE.y as u32,
        1,
        crate::scene::character::SPAWN,
        &WorldOptions::default(),
    )
    .unwrap();
    session.make_reproducible();
    session.cameras.character.orbit.yaw = 0.0;
    session.cameras.character.wanted_distance = 6.0;
    let start = crate::scene::character::SPAWN;
    let enemy_at = start + Vec2::new(1.4, -2.4);
    let walk = RemoteWalk {
        from: enemy_at,
        to: enemy_at,
        speed: 2.0,
    };
    let mut welcome = scripted_welcome(&session, walk);
    let root = asset_root();
    let tables = rol_data::Tables::read_with(rol_sim::TICK, |file| {
        std::fs::read(root.join("tables").join(file))
    })
    .unwrap();
    let kind = &tables.monsters()[0];
    welcome.actors[0].facing = (enemy_at - start).normalize().to_array();
    welcome.actors[0].equipment = Some(1);
    welcome.actors[1].what = rol_protocol::ActorKind::Monster { kind: kind.id };
    welcome.actors[1].health = kind.combat.health;
    welcome.actors[1].maximum_health = kind.combat.health;
    let english = std::fs::read_to_string(root.join("text/en.ftl")).unwrap();
    let portuguese = std::fs::read_to_string(root.join("text/pt-BR.ftl")).unwrap();
    let texts = Catalogs::parse(&english, &portuguese).unwrap();
    let (link, script) = ScriptedLink::new();
    let mut online = Online::new(Box::new(link), "script".into(), &welcome);
    online
        .set_combat_presentation(&tables, &texts, Language::English)
        .unwrap();
    online.select(Some(SCRIPTED_REMOTE));
    session.go_online(online);
    let asset = crate::app::props::CookedFiles {
        root: cooked_root(),
    };
    let actor = CookedCharacter::decode(
        &asset
            .read(&rol_cooked::keys::character_key("trail-scout"))
            .unwrap(),
    )
    .unwrap();
    let impact = actor
        .clip(Role::Attack)
        .markers
        .iter()
        .find(|marker| marker.name == IMPACT_MARKER)
        .unwrap()
        .time;
    script.push(rol_protocol::ServerMessage::Strike {
        attacker: SCRIPTED_OWN,
        defender: SCRIPTED_REMOTE,
        presentation: rol_protocol::MeleePresentation {
            visual: None,
            interval_ticks: 15,
        },
        outcome: rol_protocol::MeleeOutcome::Hit {
            damage: 10,
            health: kind.combat.health - 10,
        },
        tick: welcome.tick + 3,
    });
    session.update(Duration::ZERO);
    let Some((Role::Attack, before)) = session.animation_playback(SCRIPTED_OWN) else {
        panic!("arming the wind-up")
    };
    assert!(before < f64::from(impact));
    assert_eq!(session.online().unwrap().damage_numbers().count(), 0);

    let step = Duration::from_millis(5);
    for _ in 0..80 {
        session.update(step);
        if session.online().unwrap().damage_numbers().next().is_some() {
            break;
        }
    }
    assert_eq!(
        session.animation_playback(SCRIPTED_OWN),
        Some((Role::Attack, f64::from(impact)))
    );
    assert_eq!(session.online().unwrap().damage_numbers().count(), 1);
    assert_eq!(
        session.online().unwrap().selected_target().unwrap().health,
        kind.combat.health - 10
    );
    context
        .queue
        .submit(Some(session.render(&context, target.view())));
    let image = target.read(&context).unwrap();
    assert_eq!(session.character_counts().visible, 2);
    assert_eq!(
        session.draw_counts().skinned_main.triangles,
        (actor.mesh.indices.len() / 3) as u32
            + (CookedCharacter::decode(
                &asset
                    .read(&rol_cooked::keys::character_key("mossback"))
                    .unwrap()
            )
            .unwrap()
            .mesh
            .indices
            .len()
                / 3) as u32
    );
    let (number_at, _, _) = session.online().unwrap().damage_numbers().next().unwrap();
    let pixel = session
        .cameras
        .active()
        .viewpoint()
        .project(number_at, SIZE)
        .unwrap();
    assert!(
        (-10..10)
            .flat_map(|y| (-14..14).map(move |x| (x, y)))
            .any(|(x, y)| {
                let [r, g, b, _] =
                    image.pixel((pixel.x as i32 + x) as u32, (pixel.y as i32 + y) as u32);
                let [r, g, b] = [r, g, b].map(rol_cooked::texture::srgb_byte_to_linear);
                r > 0.88 && g > 0.68 && b < 0.28
            }),
        "the damage number is projected above the animated defender"
    );
    session.update(step);
    assert_eq!(session.online().unwrap().damage_numbers().count(), 1);
}
