//! The terrain pipeline: uploads the terrain's shared parts (layer arrays, grids of
//! triangles) and its cells (vertices, splat map, uniform), removes cells, and draws them.
//! What a terrain is, as plain data, is in `render::terrain`.
//!
//! Removing a cell drops its buffers and textures here at once: wgpu keeps a resource
//! alive until the last submitted commands using it have finished on the GPU, so freeing
//! it on the CPU side is safe (the GPU memory itself is released a little later).
//!
//! A **texture array** is created like a 2D texture with `depth_or_array_layers` set to
//! the number of layers, each layer written with its own `write_texture` (the copy's
//! origin `z` names the layer), and seen through a `D2Array` view: the shader's
//! `texture_2d_array` takes the layer index as an extra argument when sampling.

use std::collections::BTreeMap;

use wgpu::util::DeviceExt;

use super::gpu_texture::{GpuTexture, wgpu_format};
use super::renderer::{DEPTH_FORMAT, ObjectUniform, SAMPLE_COUNT, uniform_buffer, uniform_entry};
use super::terrain::{
    LayerArray, TerrainCellData, TerrainCellId, TerrainGridId, TerrainLayersId, TerrainUniform,
    TerrainVertex,
};
use super::viewpoint::relative_to_eye;

pub const TERRAIN_SHADER: &str = include_str!("../../shaders/terrain.wgsl");

/// A layer array on the GPU, shared by the cells using its layers.
struct GpuLayers {
    // kept alive by the views and the cells' bind groups too; held so its lifetime is clear
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
}

/// A grid of triangles on the GPU: the index buffer every cell of that size shares.
struct GpuGrid {
    index_buffer: wgpu::Buffer,
    index_count: u32,
}

/// A cell on the GPU: what it owns.
struct GpuCell {
    vertex_buffer: wgpu::Buffer,
    grid: TerrainGridId,
    // kept alive by the bind group too; held here so their lifetime is explicit
    _splat_map: GpuTexture,
    _uniform_buffer: wgpu::Buffer,
    /// Group 1: the shared layers, its splat map, the sampler and its uniform.
    bind_group: wgpu::BindGroup,
}

/// Where one cell is drawn this frame: the cell's uniform (group 2), reused between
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
    layers: Vec<GpuLayers>,
    grids: Vec<GpuGrid>,
    /// The registered cells by id (ids are never reused, so a map, not a list).
    cells: BTreeMap<TerrainCellId, GpuCell>,
    draws: Vec<CellDraw>,
    /// The cell each draw of the current frame shows.
    drawn_cells: Vec<TerrainCellId>,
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
            layers: Vec::new(),
            grids: Vec::new(),
            cells: BTreeMap::new(),
            draws: Vec::new(),
            drawn_cells: Vec::new(),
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

    /// Uploads a grid's indices; its index in the list is its id's.
    pub fn add_grid(&mut self, device: &wgpu::Device, id: TerrainGridId, indices: &[u32]) {
        debug_assert_eq!(id.0 as usize, self.grids.len());
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&format!("terrain grid {}", id.0)),
            contents: bytemuck::cast_slice(indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        self.grids.push(GpuGrid {
            index_buffer,
            index_count: indices.len() as u32,
        });
    }

    /// Uploads a cell's own data, drawn with registered `layers` and `grid`.
    pub fn add_cell(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        id: TerrainCellId,
        cell: &TerrainCellData,
        layers: TerrainLayersId,
        grid: TerrainGridId,
    ) {
        let label = format!("terrain cell {}", id.0);
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&format!("{label} vertices")),
            contents: bytemuck::cast_slice(&cell.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let splat_map = GpuTexture::upload(
            device,
            queue,
            &format!("{label} splat map"),
            &cell.splat_map,
        );
        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&label),
            contents: bytemuck::bytes_of(&TerrainUniform::new(cell)),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(&label),
            layout: &self.terrain_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        &self.layers[layers.0 as usize].view,
                    ),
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
        self.cells.insert(
            id,
            GpuCell {
                vertex_buffer,
                grid,
                _splat_map: splat_map,
                _uniform_buffer: uniform_buffer,
                bind_group,
            },
        );
    }

    /// Frees a cell's own data; `false` if it was not registered.
    pub fn remove_cell(&mut self, id: TerrainCellId) -> bool {
        self.cells.remove(&id).is_some()
    }

    /// Uploads where each cell is drawn this frame, relative to the camera at `eye`.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        object_layout: &wgpu::BindGroupLayout,
        cells: impl ExactSizeIterator<Item = (TerrainCellId, glam::Mat4)>,
        eye: glam::Vec3,
    ) {
        while self.draws.len() < cells.len() {
            let label = format!("terrain draw {}", self.draws.len());
            let uniform_buffer = uniform_buffer::<ObjectUniform>(device, &label);
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(&label),
                layout: object_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buffer.as_entire_binding(),
                }],
            });
            self.draws.push(CellDraw {
                uniform_buffer,
                bind_group,
            });
        }
        self.drawn_cells.clear();
        for ((cell, model), draw) in cells.zip(&self.draws) {
            // ids only come from registration and are never reused: an unknown one is a
            // removed cell still drawn, a bug
            assert!(
                self.cells.contains_key(&cell),
                "terrain instance of a removed or unregistered cell {cell:?}"
            );
            let uniform = ObjectUniform::new(relative_to_eye(model, eye));
            queue.write_buffer(&draw.uniform_buffer, 0, bytemuck::bytes_of(&uniform));
            self.drawn_cells.push(cell);
        }
    }

    /// Records the frame's terrain draws, with `globals` at group 0. Returns the draw
    /// calls and triangles.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, globals: &wgpu::BindGroup) -> (u32, u32) {
        if self.drawn_cells.is_empty() {
            return (0, 0);
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, globals, &[]);
        let (mut draws, mut triangles) = (0, 0);
        let mut bound_grid = None;
        for (draw, id) in self.draws.iter().zip(&self.drawn_cells) {
            let cell = &self.cells[id];
            let grid = &self.grids[cell.grid.0 as usize];
            // the index buffer is shared: set only when it changes
            if bound_grid != Some(cell.grid) {
                pass.set_index_buffer(grid.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                bound_grid = Some(cell.grid);
            }
            pass.set_bind_group(1, &cell.bind_group, &[]);
            pass.set_bind_group(2, &draw.bind_group, &[]);
            pass.set_vertex_buffer(0, cell.vertex_buffer.slice(..));
            pass.draw_indexed(0..grid.index_count, 0, 0..1);
            draws += 1;
            triangles += grid.index_count / 3;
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
