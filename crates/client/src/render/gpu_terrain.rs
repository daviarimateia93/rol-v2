//! The terrain pipeline: uploads terrains (mesh, layer array, splat map) and draws them.
//! What a terrain is, as plain data, is in `render::terrain`.
//!
//! A **texture array** is created like a 2D texture with `depth_or_array_layers` set to
//! the number of layers, each layer written with its own `write_texture` (the copy's
//! origin `z` names the layer), and seen through a `D2Array` view: the shader's
//! `texture_2d_array` takes the layer index as an extra argument when sampling.

use wgpu::util::DeviceExt;

use super::gpu_texture::{GpuTexture, wgpu_format};
use super::renderer::{DEPTH_FORMAT, ObjectUniform, SAMPLE_COUNT, uniform_buffer, uniform_entry};
use super::terrain::{LayerArray, TerrainData, TerrainUniform, TerrainVertex};
use super::viewpoint::relative_to_eye;

pub const TERRAIN_SHADER: &str = include_str!("../../shaders/terrain.wgsl");

/// A terrain on the GPU.
struct GpuTerrain {
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    index_count: u32,
    // kept alive by the bind group too; held here so their lifetime is explicit
    _layers: wgpu::Texture,
    _splat_map: GpuTexture,
    _uniform_buffer: wgpu::Buffer,
    /// Group 1: layers, splat map, its sampler and the terrain uniform.
    bind_group: wgpu::BindGroup,
}

/// Where one terrain is drawn this frame: the cell's uniform (group 2), reused between
/// frames.
struct CellDraw {
    uniform_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

pub struct TerrainRenderer {
    pipeline: wgpu::RenderPipeline,
    terrain_layout: wgpu::BindGroupLayout,
    /// Clamp-to-edge, for the splat map.
    splat_sampler: wgpu::Sampler,
    terrains: Vec<GpuTerrain>,
    cells: Vec<CellDraw>,
    /// The terrain each cell of the current frame draws.
    cell_terrains: Vec<usize>,
}

impl TerrainRenderer {
    pub fn new(
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
        globals_layout: &wgpu::BindGroupLayout,
        object_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let terrain_layout = terrain_layout(device);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("terrain shader"),
            source: wgpu::ShaderSource::Wgsl(TERRAIN_SHADER.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("terrain pipeline layout"),
            bind_group_layouts: &[
                Some(globals_layout),
                Some(&terrain_layout),
                Some(object_layout),
            ],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("terrain pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(TerrainVertex::LAYOUT)],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(color_format.into())],
            }),
            primitive: wgpu::PrimitiveState {
                front_face: wgpu::FrontFace::Ccw,
                // the ground is seen from above; from below (a camera inside a hill) it
                // is not drawn, like the inside of any closed mesh
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                // reversed-Z: closer is bigger
                depth_compare: Some(wgpu::CompareFunction::Greater),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLE_COUNT,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });
        let splat_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("splat map sampler"),
            // the hardware clamps exactly at the texel edge, for free
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            // blend the 4 nearest weights: smooth transitions between layers
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        Self {
            pipeline,
            terrain_layout,
            splat_sampler,
            terrains: Vec::new(),
            cells: Vec::new(),
            cell_terrains: Vec::new(),
        }
    }

    /// Uploads a terrain; its index in the list is its id's.
    pub fn add(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, terrain: &TerrainData) {
        let label = format!("terrain {}", self.terrains.len());
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&format!("{label} vertices")),
            contents: bytemuck::cast_slice(&terrain.mesh.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&format!("{label} indices")),
            contents: bytemuck::cast_slice(&terrain.mesh.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let (layers, layers_view) = upload_layers(device, queue, &label, &terrain.layers);
        let splat_map = GpuTexture::upload(
            device,
            queue,
            &format!("{label} splat map"),
            &terrain.splat_map,
        );
        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&label),
            contents: bytemuck::bytes_of(&TerrainUniform::new(terrain)),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(&label),
            layout: &self.terrain_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&layers_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&splat_map.view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.splat_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: uniform_buffer.as_entire_binding(),
                },
            ],
        });
        self.terrains.push(GpuTerrain {
            vertex_buffer,
            index_buffer,
            index_count: terrain.mesh.indices.len() as u32,
            _layers: layers,
            _splat_map: splat_map,
            _uniform_buffer: uniform_buffer,
            bind_group,
        });
    }

    pub fn count(&self) -> usize {
        self.terrains.len()
    }

    /// Uploads where each terrain is drawn this frame, relative to the camera at `eye`.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        object_layout: &wgpu::BindGroupLayout,
        cells: impl ExactSizeIterator<Item = (usize, glam::Mat4)>,
        eye: glam::Vec3,
    ) {
        while self.cells.len() < cells.len() {
            let label = format!("terrain cell {}", self.cells.len());
            let uniform_buffer = uniform_buffer::<ObjectUniform>(device, &label);
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(&label),
                layout: object_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buffer.as_entire_binding(),
                }],
            });
            self.cells.push(CellDraw {
                uniform_buffer,
                bind_group,
            });
        }
        self.cell_terrains.clear();
        for ((terrain, model), cell) in cells.zip(&self.cells) {
            // ids only come from registration, so an unknown one is a bug
            assert!(
                terrain < self.terrains.len(),
                "terrain instance with an unregistered terrain {terrain}"
            );
            let uniform = ObjectUniform::new(relative_to_eye(model, eye));
            queue.write_buffer(&cell.uniform_buffer, 0, bytemuck::bytes_of(&uniform));
            self.cell_terrains.push(terrain);
        }
    }

    /// Records the frame's terrain draws, with `globals` at group 0. Returns the draw
    /// calls and triangles.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, globals: &wgpu::BindGroup) -> (u32, u32) {
        if self.cell_terrains.is_empty() {
            return (0, 0);
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, globals, &[]);
        let (mut draws, mut triangles) = (0, 0);
        for (cell, &terrain) in self.cells.iter().zip(&self.cell_terrains) {
            let gpu = &self.terrains[terrain];
            pass.set_bind_group(1, &gpu.bind_group, &[]);
            pass.set_bind_group(2, &cell.bind_group, &[]);
            pass.set_vertex_buffer(0, gpu.vertex_buffer.slice(..));
            pass.set_index_buffer(gpu.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..gpu.index_count, 0, 0..1);
            draws += 1;
            triangles += gpu.index_count / 3;
        }
        (draws, triangles)
    }
}

/// Group 1 of the terrain pipeline.
fn terrain_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let texture = |binding, view_dimension| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension,
            multisampled: false,
        },
        count: None,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("terrain layout"),
        entries: &[
            texture(0, wgpu::TextureViewDimension::D2Array),
            texture(1, wgpu::TextureViewDimension::D2),
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            uniform_entry::<TerrainUniform>(3),
        ],
    })
}

/// The layers as one texture array, every mip level of every layer, and its `D2Array`
/// view.
fn upload_layers(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    layers: &LayerArray,
) -> (wgpu::Texture, wgpu::TextureView) {
    let first = layers.first();
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(&format!("{label} layers")),
        size: wgpu::Extent3d {
            width: first.width,
            height: first.height,
            depth_or_array_layers: layers.layers().len() as u32,
        },
        mip_level_count: first.levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu_format(first.format),
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2Array),
    });
    for (layer, data) in layers.layers().iter().enumerate() {
        for (level, bytes) in data.levels.iter().enumerate() {
            let (width, height) = data.level_size(level);
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: level as u32,
                    // z picks the array layer
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer as u32,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                bytes,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(data.format.bytes_per_row(width)),
                    rows_per_image: Some(data.format.rows(height)),
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
        }
    }
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        label: Some(&format!("{label} layers")),
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    (texture, view)
}

#[cfg(test)]
mod tests {
    use std::mem::offset_of;

    use super::*;
    use crate::render::renderer::{
        GlobalsUniform, assert_layout_matches, assert_vertex_inputs_match,
    };

    #[test]
    fn terrain_vertex_matches_the_shader_inputs() {
        assert_vertex_inputs_match(
            "terrain.wgsl",
            TERRAIN_SHADER,
            "vs_main",
            TerrainVertex::LAYOUT.attributes,
        );
    }

    #[test]
    fn terrain_uniform_layout_matches_wgsl() {
        assert_layout_matches(
            "terrain.wgsl",
            TERRAIN_SHADER,
            "Terrain",
            size_of::<TerrainUniform>(),
            &[
                ("repeat_lengths", offset_of!(TerrainUniform, repeat_lengths)),
                ("splat_scale", offset_of!(TerrainUniform, splat_scale)),
                ("splat_offset", offset_of!(TerrainUniform, splat_offset)),
            ],
        );
    }

    /// The cell's uniform is the objects' (group 2), and the globals are shared.
    #[test]
    fn terrain_cell_and_globals_layouts_match_wgsl() {
        assert_layout_matches(
            "terrain.wgsl",
            TERRAIN_SHADER,
            "Object",
            size_of::<ObjectUniform>(),
            &[
                ("model", offset_of!(ObjectUniform, model)),
                ("normal_matrix", offset_of!(ObjectUniform, normal_matrix)),
            ],
        );
        assert_layout_matches(
            "terrain.wgsl",
            TERRAIN_SHADER,
            "Globals",
            size_of::<GlobalsUniform>(),
            &[
                ("view_proj", offset_of!(GlobalsUniform, view_proj)),
                (
                    "direction_to_sun",
                    offset_of!(GlobalsUniform, direction_to_sun),
                ),
                ("sun_color", offset_of!(GlobalsUniform, sun_color)),
                ("ambient_sky", offset_of!(GlobalsUniform, ambient_sky)),
                ("ambient_ground", offset_of!(GlobalsUniform, ambient_ground)),
            ],
        );
    }
}
