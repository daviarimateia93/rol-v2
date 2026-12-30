use super::*;
use crate::app::capture::render_with;
use crate::app::cli::EffectPreview;
use crate::debug::text::DebugText;
use crate::render::far_props::FarFrame;
use crate::render::particles::EmitterInstance;
use crate::render::{
    GpuContext, Image, Material, MeshInstance, OffscreenTarget, PostSettings, RenderFrame,
    Renderer, ShadowCasters, ShadowFrame, TerrainFrame, Viewpoint, tone_map,
};
use crate::scene::batch::MeshBatchBuilder;
use crate::scene::camera::OrbitCamera;

struct EffectImage {
    context: GpuContext,
    target: OffscreenTarget,
    renderer: Renderer,
    cube: MeshInstance,
    view: Viewpoint,
    size: Vec2,
}

const BACKGROUND: f32 = 0.25;
const FLAT_SKY: Sky = Sky {
    zenith: Vec3::splat(BACKGROUND),
    horizon: Vec3::splat(BACKGROUND),
    below: Vec3::splat(BACKGROUND),
    sun_glow: Vec3::ZERO,
    glow_exponent: 8.0,
};

impl EffectImage {
    fn new() -> Self {
        let context = GpuContext::headless().expect("GPU");
        let [width, height] = [320, 240];
        let target = OffscreenTarget::new(&context, width, height);
        let mut renderer = Renderer::new(
            &context.device,
            &context.queue,
            OffscreenTarget::FORMAT,
            width,
            height,
            crate::app::session::TEXTURE_FILTERING,
            context.downlevel,
        );
        let mesh = renderer.add_mesh(&context.device, &crate::render::MeshData::cube());
        let material = renderer.add_material(
            &context.device,
            Material {
                base_color: None,
                tint: Vec3::splat(0.1),
                uv_scale: Vec2::ONE,
                alpha: crate::render::AlphaMode::Opaque,
                alpha_factor: 1.0,
                double_sided: false,
            },
        );
        let cube = MeshInstance {
            mesh,
            material,
            model: Mat4::from_scale_rotation_translation(
                Vec3::splat(0.55),
                glam::Quat::IDENTITY,
                Vec3::new(0.65, 0.0, 0.75),
            ),
        };
        let view = Viewpoint {
            eye: Vec3::new(0.0, 0.0, 3.0),
            forward: Vec3::NEG_Z,
            vertical_fov: 0.78,
        };
        Self {
            context,
            target,
            renderer,
            cube,
            view,
            size: Vec2::new(width as f32, height as f32),
        }
    }

    fn resize(&mut self, width: u32, height: u32) {
        self.target = OffscreenTarget::new(&self.context, width, height);
        self.renderer.resize(&self.context.device, width, height);
        self.size = Vec2::new(width as f32, height as f32);
    }

    fn draw(&mut self, emitters: &[EmitterInstance], depth: bool, post: PostSettings) -> Image {
        let mut meshes = MeshBatchBuilder::default();
        if depth {
            meshes.push_instance(&self.cube);
        }
        meshes.finish();
        let scene = Scene::default();
        let mut text = DebugText::default();
        text.text(Vec2::splat(8.0), 2, Vec3::ONE, "HDR");
        let frame = RenderFrame {
            viewpoint: self.view,
            lighting: &scene.lighting,
            sky: &FLAT_SKY,
            fog: &NO_FOG,
            terrain: TerrainFrame {
                batches: &[],
                nodes: &[],
                lod_center: Vec3::ZERO,
                tint_lod: false,
                ring: None,
                decal: None,
            },
            meshes: meshes.batch(),
            joint_palettes: &[],
            far: FarFrame::default(),
            shadows: ShadowFrame {
                settings: &scene.shadows,
                cascades: &[],
                casters: [ShadowCasters::default(); crate::render::shadow::MAX_CASCADES],
                fade_start: 0.0,
                reach: 0.0,
                tint: false,
            },
            lines: &[],
            glyphs: text.instances(),
            post,
            emitters,
            mipmaps: true,
        };
        let (device, queue) = (&self.context.device, &self.context.queue);
        self.renderer.prepare(device, queue, &frame);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        self.renderer.render(&mut encoder, self.target.view());
        queue.submit(Some(encoder.finish()));
        self.renderer.submitted();
        self.target.read(&self.context).expect("read effect image")
    }

    fn pixel(&self, position: Vec3) -> Vec2 {
        self.view.project(position, self.size).expect("on screen")
    }
}

fn sample(image: &Image, pixel: Vec2) -> Vec3 {
    let [r, g, b, _] = image.pixel(pixel.x as u32, pixel.y as u32);
    srgb_color_to_linear([r, g, b])
}

fn spark(position: Vec3) -> EmitterInstance {
    EmitterInstance {
        position,
        age: 0.0,
        color: Vec3::new(1.0, 0.30, 0.04),
        intensity: 5.0,
        lifetime: 0.6,
        diameter: 0.34,
        speed: 0.0,
        gravity: 0.0,
        seed: 17,
        count: 1,
    }
}

#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_gpu_particles_follow_time_and_depth() {
    let mut fixture = EffectImage::new();
    let post = PostSettings {
        bloom_strength: 0.0,
        ..PostSettings::default()
    };
    let first = EmitterInstance {
        gravity: 20.0,
        ..spark(Vec3::ZERO)
    };
    let behind = spark(Vec3::new(0.86, 0.0, 0.0));
    let center = fixture.pixel(first.position);
    let blocked = fixture.pixel(behind.position);
    let empty = fixture.draw(&[], true, post);
    let start = fixture.draw(&[first, behind], true, post);
    assert!(sample(&start, center).x > 0.85);
    assert_eq!(sample(&start, blocked), sample(&empty, blocked));
    let through = fixture.draw(&[behind], false, post);
    assert!(sample(&through, blocked).x > 0.85);

    // With zero launch speed, 20 m/s² over 0.20 seconds moves it down exactly 0.4 m.
    let later = EmitterInstance { age: 0.20, ..first };
    let moved_world = Vec3::new(0.0, -0.4, 0.0);
    let moved = fixture.pixel(moved_world);
    let next = fixture.draw(&[later], true, post);
    assert!(sample(&next, moved).x > 0.8);
    assert_eq!(sample(&next, center), sample(&empty, center));

    fixture.view.forward = Vec3::new(0.12, 0.0, -1.0).normalize();
    let reframed = fixture.pixel(moved_world);
    assert!(reframed.distance(moved) > 20.0);
    let second_view = fixture.draw(&[later], true, post);
    assert!(sample(&second_view, reframed).x > 0.8);
    let reset = fixture.draw(&[], true, post);
    assert!(sample(&reset, reframed).distance(Vec3::splat(BACKGROUND)) < 0.015);
}

#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_hdr_bloom_preserves_display_overlays() {
    let mut fixture = EffectImage::new();
    let off = PostSettings {
        bloom_strength: 0.0,
        ..PostSettings::default()
    };
    let on = PostSettings {
        bloom_strength: 0.5,
        ..off
    };
    let bright = EmitterInstance {
        color: Vec3::ONE,
        intensity: 8.0,
        diameter: 0.38,
        ..spark(Vec3::ZERO)
    };
    let center = fixture.pixel(Vec3::ZERO);
    let dark = fixture.draw(&[], false, off);
    let crisp = fixture.draw(&[bright], false, off);
    let glowing = fixture.draw(&[bright], false, on);
    assert!(sample(&dark, center).distance(tone_map(Vec3::splat(BACKGROUND), 1.0)) < 0.015);
    let peak = tone_map(Vec3::splat(BACKGROUND + bright.intensity), off.exposure);
    assert!(sample(&crisp, center).distance(peak) < 0.035);
    let spill = (8..32)
        .map(|dx| center + Vec2::X * dx as f32)
        .filter(|&pixel| sample(&crisp, pixel) == sample(&dark, pixel))
        .map(|pixel| sample(&glowing, pixel).x - sample(&crisp, pixel).x)
        .fold(0.0, f32::max);
    assert!(
        spill > 0.008,
        "peak bloom beyond the spark footprint was {spill}"
    );
    let far = center + Vec2::new(65.0, 0.0);
    assert_eq!(sample(&glowing, far), sample(&crisp, far));
    assert_eq!(fixture.draw(&[bright], false, off), crisp);

    let hud = |image: &Image| {
        (8..24)
            .flat_map(|y| (8..60).map(move |x| image.pixel(x, y)))
            .collect::<Vec<_>>()
    };
    assert!(hud(&crisp).contains(&[255, 255, 255, 255]));
    assert_eq!(hud(&glowing), hud(&crisp));
    fixture.resize(363, 223);
    let resized = fixture.draw(&[bright], false, on);
    assert_eq!(hud(&resized), hud(&crisp));
    assert_eq!((resized.width, resized.height), (363, 223));
}

#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_aoe_decal_follows_rendered_terrain() {
    for (center, crosses_cell) in [
        (Vec2::new(7.0, 9.0), false),
        (Vec2::new(256.0, 112.0), true),
    ] {
        let selected = center + Vec2::new(0.3, 0.65);
        let base = Setup {
            start: Some(center + Vec2::new(0.0, 10.0)),
            props: false,
            shadows: false,
            ..plain(ViewMode::Main)
        };
        let draw = |preview| {
            render_with(
                1,
                CAPTURE_WIDTH,
                CAPTURE_HEIGHT,
                Setup {
                    world: WorldOptions {
                        effect_preview: preview,
                        ..base.world
                    },
                    ..base
                },
                |session| {
                    let height = session
                        .scene
                        .ground
                        .height(center.x, center.y)
                        .expect("preview terrain");
                    session.cameras.main = OrbitCamera {
                        target: Vec3::new(center.x, height, center.y),
                        distance: 13.0,
                        yaw: 0.1,
                        pitch: 0.9,
                        ..OrbitCamera::default()
                    };
                    session.set_preview_center(center);
                    let walk = RemoteWalk {
                        from: selected,
                        to: selected,
                        speed: 0.0,
                    };
                    let welcomed = crate::app::capture::scripted_welcome(session, walk);
                    let (link, _) = crate::net::ScriptedLink::new();
                    let mut online =
                        crate::app::online::Online::new(Box::new(link), "script".into(), &welcomed);
                    online.select(Some(SCRIPTED_REMOTE));
                    session.go_online(online);
                    Ok(())
                },
            )
            .expect("ground effect capture")
        };
        let bare = draw(None);
        let fill = draw(Some(EffectPreview::Area));
        let outline = draw(Some(EffectPreview::Outline));
        let project = |at: Vec2| {
            let height = bare
                .scene
                .ground
                .height(at.x, at.y)
                .expect("loaded terrain");
            bare.project(Vec3::new(at.x, height, at.y))
                .expect("visible ground")
        };
        let channel_delta = |pixel| fill.color_at(pixel).z - bare.color_at(pixel).z;
        let west = project(center - Vec2::X * 2.8);
        let east = project(center + Vec2::X * 2.8);
        let inside = project(center + Vec2::new(-1.2, -0.9));
        let outside = project(center + Vec2::X * 4.0);
        for boundary in [west, east] {
            assert!(
                channel_delta(boundary) > 0.10,
                "missing outline at {center:?}, {boundary:?}"
            );
            assert!(outline.color_at(boundary).z - bare.color_at(boundary).z > 0.10);
        }
        assert!(channel_delta(inside) > 0.035, "missing fill at {center:?}");
        assert!(outline.color_at(inside).distance(bare.color_at(inside)) < 0.02);
        assert!(channel_delta(outside).abs() < 0.02);
        let ground = &bare.scene.ground;
        let actor = Vec3::new(
            selected.x,
            ground.height(selected.x, selected.y).unwrap() + 0.9,
            selected.y,
        );
        let actor_pixel = bare.project(actor).expect("visible actor");
        assert_eq!(
            fill.color_at(actor_pixel),
            bare.color_at(actor_pixel),
            "the decal changed an actor"
        );
        let ring_color = |color: Vec3| color.x > 0.8 && color.y > 0.48 && color.z < 0.5;
        let ring = (0..16)
            .filter(|&step| {
                let angle = step as f32 * std::f32::consts::TAU / 16.0;
                let (x, z) = angle.sin_cos();
                let at = selected + Vec2::new(x, z) * crate::scene::character::CHARACTER_RADIUS;
                let pixel = project(at);
                bare.any_near(pixel, 2, ring_color) && fill.any_near(pixel, 2, ring_color)
            })
            .count();
        assert!(
            ring >= 4,
            "only {ring} probes on the selection ring with the decal"
        );
        if crosses_cell {
            let ground = &bare.scene.ground;
            let a = center - Vec2::X * 2.8;
            let b = center + Vec2::X * 2.8;
            assert_ne!(
                ground.grid().cell_of(a.x, a.y),
                ground.grid().cell_of(b.x, b.y)
            );
            let north = ground.height(center.x, center.y - 2.8).unwrap();
            let south = ground.height(center.x, center.y + 2.8).unwrap();
            assert!((north - south).abs() > 1.0);
        }
    }
}
