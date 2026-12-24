//! The terrain pipeline: uploads the terrain's shared parts (layer arrays, the patch) and
//! its sources (a cell's or the horizon map's textures and uniform), removes cells, and
//! draws the frame's nodes. What a terrain is, as plain data, is in `render::terrain`.
//!
//! **Instancing** (milestone 8): every node is the same patch, so the frame's nodes are
//! written into one **instance buffer** (one [`TerrainNodeInstance`] each, the vertex
//! stage reading it once per instance instead of once per vertex) and each source is drawn
//! with at most two instanced draws: its whole nodes, then its quarter nodes (the first
//! quarter of the patch's indices). The patch has no vertex buffer: the shader computes
//! each vertex from its index (`@builtin(vertex_index)`) and the instance.
//!
//! Removing a cell drops its textures here at once: wgpu keeps a resource alive until the
//! last submitted commands using it have finished on the GPU, so freeing it on the CPU
//! side is safe (the GPU memory itself is released a little later).
//!
//! A **texture array** is created like a 2D texture with `depth_or_array_layers` set to
//! the number of layers, each layer written with its own `write_texture` (the copy's
//! origin `z` names the layer), and seen through a `D2Array` view: the shader's
//! `texture_2d_array` takes the layer index as an extra argument when sampling.

use std::collections::BTreeMap;

use glam::Vec3;
use wgpu::util::DeviceExt;

use super::gpu_texture::{GpuTexture, wgpu_format};
use super::renderer::{DEPTH_FORMAT, SAMPLE_COUNT, TerrainFrame, uniform_buffer, uniform_entry};
use super::stream_buffer::StreamBuffer;
use super::terrain::{
    LayerArray, PATCH_INDEX_COUNT, QUARTER_INDEX_COUNT, TerrainBatch, TerrainCellId,
    TerrainDrawUniform, TerrainHorizonId, TerrainLayersId, TerrainNodeInstance, TerrainSource,
    TerrainSourceData, TerrainUniform, patch_indices,
};

pub const TERRAIN_SHADER: &str = include_str!("../../shaders/terrain.wgsl");

/// A layer array on the GPU, shared by the sources using its layers.
struct GpuLayers {
    // kept alive by the views and the sources' bind groups too; held so its lifetime is clear
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
}

/// A source on the GPU: what it owns.
struct GpuSource {
    // kept alive by the bind group too; held here so their lifetime is explicit
    _heights: GpuTexture,
    _splat_map: GpuTexture,
    _normal_map: GpuTexture,
    _uniform_buffer: wgpu::Buffer,
    /// Group 1: the shared layers, its textures, the data sampler and its uniform.
    bind_group: wgpu::BindGroup,
}

/// Where one batch is drawn this frame: its uniform (group 2), reused between frames.
struct BatchDraw {
    uniform_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

pub struct TerrainRenderer {
    pipeline: wgpu::RenderPipeline,
    source_layout: wgpu::BindGroupLayout,
    draw_layout: wgpu::BindGroupLayout,
    /// Clamp-to-edge, trilinear and anisotropic: for the splat and normal maps.
    data_sampler: wgpu::Sampler,
    /// The patch's triangles, by quarter.
    patch: wgpu::Buffer,
    layers: Vec<GpuLayers>,
    /// The registered cells by id (ids are never reused, so a map, not a list).
    cells: BTreeMap<TerrainCellId, GpuSource>,
    horizons: Vec<GpuSource>,
    /// The frame's nodes, every batch's, in one buffer.
    instances: StreamBuffer,
    draws: Vec<BatchDraw>,
    /// The batches of the current frame.
    batches: Vec<TerrainBatch>,
}

impl TerrainRenderer {
    pub fn new(
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
        globals_layout: &wgpu::BindGroupLayout,
        anisotropy: u16,
    ) -> Self {
        let source_layout = source_layout(device);
        let draw_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("terrain draw layout"),
            entries: &[uniform_entry::<TerrainDrawUniform>(0)],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("terrain shader"),
            source: wgpu::ShaderSource::Wgsl(TERRAIN_SHADER.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("terrain pipeline layout"),
            bind_group_layouts: &[
                Some(globals_layout),
                Some(&source_layout),
                Some(&draw_layout),
            ],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("terrain pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(TerrainNodeInstance::LAYOUT)],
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
        let data_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("terrain data sampler"),
            // the hardware clamps exactly at the texel edge, for free
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            // blend the 4 nearest weights (smooth transitions between layers) and the two
            // nearest mip levels (milestone 8, D3 (a)): far away a pixel covers many texels;
            // anisotropic filtering, which wgpu allows only with all three filters linear,
            // follows the long footprint of a pixel at grazing angles
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: anisotropy.clamp(1, 16),
            ..Default::default()
        });
        let patch = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("terrain patch"),
            contents: bytemuck::cast_slice(&patch_indices()),
            usage: wgpu::BufferUsages::INDEX,
        });
        Self {
            pipeline,
            source_layout,
            draw_layout,
            data_sampler,
            patch,
            layers: Vec::new(),
            cells: BTreeMap::new(),
            horizons: Vec::new(),
            // about a thousand nodes before it grows
            instances: StreamBuffer::new(
                device,
                "terrain nodes",
                wgpu::BufferUsages::VERTEX,
                1024 * size_of::<TerrainNodeInstance>() as u64,
            ),
            draws: Vec::new(),
            batches: Vec::new(),
        }
    }

    /// Uploads a layer array; its index in the list is its id's.
    pub fn add_layers(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        id: TerrainLayersId,
        layers: &LayerArray,
    ) {
        debug_assert_eq!(id.0 as usize, self.layers.len());
        let label = format!("terrain layers {}", id.0);
        let (texture, view) = upload_layers(device, queue, &label, layers);
        self.layers.push(GpuLayers {
            _texture: texture,
            view,
        });
    }

    fn upload_source(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        label: &str,
        source: &TerrainSourceData,
        layers: TerrainLayersId,
    ) -> GpuSource {
        let texture =
            |name: &str, data| GpuTexture::upload(device, queue, &format!("{label} {name}"), data);
        let heights = texture("heights", &source.heights);
        let splat_map = texture("splat map", &source.splat_map);
        let normal_map = texture("normal map", &source.normal_map);
        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents: bytemuck::bytes_of(&TerrainUniform::new(source)),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let view = |binding, view| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        };
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout: &self.source_layout,
            entries: &[
                view(0, &self.layers[layers.0 as usize].view),
                view(1, &heights.view),
                view(2, &splat_map.view),
                view(3, &normal_map.view),
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&self.data_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: uniform_buffer.as_entire_binding(),
                },
            ],
        });
        GpuSource {
            _heights: heights,
            _splat_map: splat_map,
            _normal_map: normal_map,
            _uniform_buffer: uniform_buffer,
            bind_group,
        }
    }

    /// Uploads a cell's own data, drawn with registered `layers`.
    pub fn add_cell(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        id: TerrainCellId,
        cell: &TerrainSourceData,
        layers: TerrainLayersId,
    ) {
        let source = self.upload_source(
            device,
            queue,
            &format!("terrain cell {}", id.0),
            cell,
            layers,
        );
        self.cells.insert(id, source);
    }

    /// Uploads a horizon map; its index in the list is its id's.
    pub fn add_horizon(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        id: TerrainHorizonId,
        horizon: &TerrainSourceData,
        layers: TerrainLayersId,
    ) {
        debug_assert_eq!(id.0 as usize, self.horizons.len());
        let source = self.upload_source(device, queue, "horizon map", horizon, layers);
        self.horizons.push(source);
    }

    /// Frees a cell's own data; `false` if it was not registered.
    pub fn remove_cell(&mut self, id: TerrainCellId) -> bool {
        self.cells.remove(&id).is_some()
    }

    fn source(&self, source: TerrainSource) -> Option<&GpuSource> {
        match source {
            TerrainSource::Cell(id) => self.cells.get(&id),
            TerrainSource::Horizon(id) => self.horizons.get(id.0 as usize),
        }
    }

    /// Uploads the frame's nodes and where each batch is, relative to the render `origin`
    /// (whole meters: a batch's corner stays exact, and so do its vertices).
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &TerrainFrame,
        origin: Vec3,
    ) {
        let batches = frame.batches;
        while self.draws.len() < batches.len() {
            let label = format!("terrain batch {}", self.draws.len());
            let uniform_buffer = uniform_buffer::<TerrainDrawUniform>(device, &label);
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(&label),
                layout: &self.draw_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buffer.as_entire_binding(),
                }],
            });
            self.draws.push(BatchDraw {
                uniform_buffer,
                bind_group,
            });
        }
        self.batches.clear();
        let center = (frame.lod_center - origin).extend(if frame.tint_lod { 1.0 } else { 0.0 });
        for (batch, draw) in batches.iter().zip(&self.draws) {
            // ids only come from registration and are never reused: an unknown one is a
            // removed cell still drawn, a bug
            assert!(
                self.source(batch.source).is_some(),
                "terrain batch of a removed or unregistered source {:?}",
                batch.source
            );
            let uniform = TerrainDrawUniform {
                corner: (batch.corner - origin).extend(0.0).to_array(),
                lod_center: center.to_array(),
            };
            queue.write_buffer(&draw.uniform_buffer, 0, bytemuck::bytes_of(&uniform));
            self.batches.push(*batch);
        }
        self.instances
            .write(device, queue, bytemuck::cast_slice(frame.nodes));
    }

    /// Records the frame's terrain draws, with `globals` at group 0. Returns the draw
    /// calls and triangles.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, globals: &wgpu::BindGroup) -> (u32, u32) {
        if self.batches.is_empty() {
            return (0, 0);
        }
        let instances = self.instances.buffer();
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, globals, &[]);
        pass.set_index_buffer(self.patch.slice(..), wgpu::IndexFormat::Uint16);
        pass.set_vertex_buffer(0, instances.slice(..));
        let (mut draws, mut triangles) = (0, 0);
        for (batch, draw) in self.batches.iter().zip(&self.draws) {
            let source = self.source(batch.source).expect("checked in prepare");
            pass.set_bind_group(1, &source.bind_group, &[]);
            pass.set_bind_group(2, &draw.bind_group, &[]);
            for ((first, count), indices) in [
                (batch.whole, PATCH_INDEX_COUNT),
                (batch.quarters, QUARTER_INDEX_COUNT),
            ] {
                if count > 0 {
                    pass.draw_indexed(0..indices, 0, first..first + count);
                    draws += 1;
                    triangles += indices / 3 * count;
                }
            }
        }
        (draws, triangles)
    }
}

/// Group 1 of the terrain pipeline: one source.
fn source_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let texture = |binding, view_dimension, filterable, visibility| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension,
            multisampled: false,
        },
        count: None,
    };
    let (d2, fragment) = (wgpu::TextureViewDimension::D2, wgpu::ShaderStages::FRAGMENT);
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("terrain source layout"),
        entries: &[
            texture(0, wgpu::TextureViewDimension::D2Array, true, fragment),
            // R32Float: read texel by texel in the vertex stage, never filtered
            texture(1, d2, false, wgpu::ShaderStages::VERTEX),
            texture(2, d2, true, fragment),
            texture(3, d2, true, fragment),
            wgpu::BindGroupLayoutEntry {
                binding: 4,
                visibility: fragment,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            uniform_entry::<TerrainUniform>(5),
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
    fn terrain_node_matches_the_shader_inputs() {
        assert_vertex_inputs_match(
            "terrain.wgsl",
            TERRAIN_SHADER,
            "vs_main",
            TerrainNodeInstance::LAYOUT.attributes,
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
                ("sample_spacing", offset_of!(TerrainUniform, sample_spacing)),
                ("height_offset", offset_of!(TerrainUniform, height_offset)),
                ("unused", offset_of!(TerrainUniform, unused)),
            ],
        );
    }

    /// The batch's uniform (group 2), and the globals shared with the other pipelines.
    #[test]
    fn terrain_draw_and_globals_layouts_match_wgsl() {
        assert_layout_matches(
            "terrain.wgsl",
            TERRAIN_SHADER,
            "Draw",
            size_of::<TerrainDrawUniform>(),
            &[
                ("corner", offset_of!(TerrainDrawUniform, corner)),
                ("lod_center", offset_of!(TerrainDrawUniform, lod_center)),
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
