use glam::Vec4;

use super::*;
use crate::render::shadow::{ShadowSettings, ShadowView, fit_cascades};
use crate::render::skin::{JointMatrix, VertexSkin};
use crate::render::{
    DrawKind, FarFrame, GpuContext, Image, Material, MaterialId, MeshData, MeshId, MeshInstance,
    MeshPlacement, OffscreenTarget, RenderFrame, Renderer, ShadowCasters, ShadowFrame,
    TerrainFrame, TextureFiltering, Viewpoint,
};
use crate::scene::batch::MeshBatchBuilder;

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
        main.finish();
        casters.finish();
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
        let shadows = ShadowFrame {
            settings: &self.shadows,
            cascades: &cascades,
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
            },
            meshes: main.batch(),
            joint_palettes: &joint_palettes,
            far: FarFrame::default(),
            shadows,
            lines: &[],
            glyphs: &[],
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
