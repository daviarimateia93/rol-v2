//! The region's far props on the GPU (milestone 10, D10 (a), D15 (b), D16 (b)): every prop of
//! the kinds drawn far away, as **compact records uploaded once** ([`FarPropInstance`], 32
//! bytes since milestone 11: the cell's corner, the prop's position in it, its rotation and
//! scale, and its fade), placed by the
//! vertex shader (`vs_far` in mesh.wgsl) instead of a 64-byte matrix built on the CPU every
//! frame. Each frame the layers above say which slices of the records to draw ([`FarFrame`]):
//! the visible cells' slices are **copied on the GPU** (`copy_buffer_to_buffer`) into ranges
//! of a buffer of the frame's instances, one range per (kind, level), so a level of a kind is
//! one instanced draw however many cells it spans; the few records the CPU picks itself (the
//! props of loaded cells beyond their kind's near distance) are written into their ranges.
//! Each draw has a small uniform at a dynamic offset: the kind's bounding sphere, the render
//! origin, where the fade begins and ends, and the debug tint.
//!
//! Since milestone 11 the same records draw **impostors** (`super::impostor`, D7 (1)): a kind
//! with an impostor is drawn from its records as one quad per copy, near and far alike. The
//! record's **fade** is then either the cross-fade's amount the CPU wrote (a tree between the
//! mesh and the impostor: the impostor takes the complement of the mesh's samples), or
//! [`FADE_ON_GPU`] (every record uploaded once: the shader computes the far fade from its own
//! distance, as milestone 10's far props do; such a record is never in a cross-fade's band,
//! which lies inside the loaded cells).
//!
//! Nothing here knows about cells or props: plain records, ranges and draws.

use std::ops::Range;

use bytemuck::{Pod, Zeroable};
use glam::{Vec2, Vec3, Vec4};
use wgpu::util::DeviceExt;

use super::impostor::ImpostorDraw;
use super::{MaterialId, MeshId};

/// A record's fade meaning "computed on the GPU from its own distance" (milestone 11): what
/// every record uploaded once carries.
pub const FADE_ON_GPU: f32 = -1.0;

/// One far prop as the GPU reads it (Rust twin of `FarInstanceInput` in mesh.wgsl): its cell's
/// corner (x, z, whole meters, so the vertex shader subtracts the render origin exactly), its
/// position relative to the corner, its rotation about +y (radians), its scale, and its fade
/// (milestone 11: a cross-fade's amount written by the CPU, or [`FADE_ON_GPU`]).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct FarPropInstance {
    pub corner: [f32; 2],
    pub position: [f32; 3],
    pub yaw: f32,
    pub scale: f32,
    pub fade: f32,
}

impl FarPropInstance {
    const ATTRIBUTES: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![
        3 => Float32x2, 4 => Float32x3, 5 => Float32, 6 => Float32, 7 => Float32
    ];

    /// The record buffer's layout: a new instance every 32 bytes (a multiple of 4, as a
    /// vertex buffer's stride must be). Locations 3 to 7, after the vertex's 0 to 2.
    pub const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: size_of::<FarPropInstance>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &Self::ATTRIBUTES,
    };

    /// A prop at `position` relative to the cell whose corner is `corner`, its fade computed
    /// on the GPU.
    pub fn new(corner: Vec2, position: [f32; 3], yaw: f32, scale: f32) -> Self {
        Self {
            corner: corner.to_array(),
            position,
            yaw,
            scale,
            fade: FADE_ON_GPU,
        }
    }

    /// The same prop with the fade the CPU computed (a cross-fade's amount, 0 to 1).
    pub fn with_fade(self, fade: f32) -> Self {
        Self { fade, ..self }
    }

    /// Whether the CPU wrote its fade (a copy in or past a cross-fade, drawn as an impostor).
    pub fn has_fade(&self) -> bool {
        self.fade >= 0.0
    }
}

/// The bytes of one record.
const RECORD_BYTES: u64 = size_of::<FarPropInstance>() as u64;

/// Records uploaded once (a kind's far props): an opaque id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FarRecordsId(pub(super) u32);

impl FarRecordsId {
    pub fn index(self) -> usize {
        self.0 as usize
    }

    #[cfg(test)]
    pub fn from_index(index: u32) -> Self {
        Self(index)
    }
}

/// What one draw of far props shares (Rust twin of `FarDraw` in mesh.wgsl).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct FarDrawUniform {
    /// The kind's bounding sphere in object space: center (xyz), radius (w).
    pub sphere: [f32; 4],
    /// The render origin (xyz); w unused.
    pub origin: [f32; 4],
    /// Where the fade begins and ends (x, y), meters from the eye; zw unused.
    pub fade: [f32; 4],
    /// The debug tint (`L`), mixed in by w.
    pub tint: [f32; 4],
}

/// A slice of registered records drawn this frame: `source` of `records`, copied to the
/// frame's instances from `destination` on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FarCopy {
    pub records: FarRecordsId,
    pub source: Range<u32>,
    pub destination: u32,
}

/// Records the frame writes itself: `instances` of the frame's written records, to the frame's
/// instances from `destination` on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FarWrite {
    pub destination: u32,
    pub instances: Range<u32>,
}

/// One instanced draw of far props: part `part` of `mesh` with `material`, for the frame's
/// instances `instances`; the kind's bounding sphere (center, radius), the fade's start and
/// end, the debug tint, and whether any copy may fade (drawn after the opaque surfaces,
/// writing only the samples its fade covers).
#[derive(Debug, Clone, PartialEq)]
pub struct FarDraw {
    pub mesh: MeshId,
    pub part: u32,
    pub material: MaterialId,
    pub instances: Range<u32>,
    pub sphere: Vec4,
    pub fade: Vec2,
    pub tint: Vec4,
    pub faded: bool,
}

/// The far props a frame draws: plain data, extracted by the layers above.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FarFrame<'a> {
    pub copies: &'a [FarCopy],
    pub writes: &'a [FarWrite],
    pub written: &'a [FarPropInstance],
    /// How many instances the frame's ranges hold in all.
    pub instance_count: u32,
    pub draws: &'a [FarDraw],
    /// The impostors drawn from the same instances (milestone 11).
    pub impostors: &'a [ImpostorDraw],
}

/// The share of each pixel a copy covers at `distance` meters from the eye (CPU twin of
/// `fade_amount` in mesh.wgsl): 1 before the fade begins at `start`, 0 from its `end`, falling
/// linearly between.
pub fn fade_amount(distance: f32, start: f32, end: f32) -> f32 {
    if end <= start {
        return if distance < end { 1.0 } else { 0.0 };
    }
    ((end - distance) / (end - start)).clamp(0.0, 1.0)
}

/// The far props' GPU side: the records registered, the frame's instances and draws.
pub(super) struct FarPropsGpu {
    pub opaque: wgpu::RenderPipeline,
    pub faded: wgpu::RenderPipeline,
    /// For masked materials (milestone 11).
    pub masked: wgpu::RenderPipeline,
    /// Group 2 of the far props' and the impostors' pipelines: a draw's uniform.
    pub draw_layout: wgpu::BindGroupLayout,
    /// By id.
    records: Vec<wgpu::Buffer>,
    /// The frame's instances: the copied slices and the written records, by range.
    instances: wgpu::Buffer,
    /// One uniform per draw, `stride` bytes apart (the device's dynamic offset alignment).
    uniforms: wgpu::Buffer,
    pub uniform_bind_group: wgpu::BindGroup,
    pub stride: u32,
    copies: Vec<FarCopy>,
    pub draws: Vec<FarDraw>,
    /// The impostors' draws (milestone 11): their uniforms follow the draws'.
    pub impostors: Vec<ImpostorDraw>,
    /// The draws' uniforms as bytes, rebuilt every frame in the same memory.
    uniform_bytes: Vec<u8>,
}

fn instance_buffer(device: &wgpu::Device, records: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("far prop instances"),
        size: (records.max(1) * RECORD_BYTES).next_power_of_two(),
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn uniform_buffer(device: &wgpu::Device, draws: u64, stride: u32) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("far prop draws"),
        size: draws.max(1).next_power_of_two() * u64::from(stride),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn uniform_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    buffer: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("far prop draws"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer,
                offset: 0,
                size: wgpu::BufferSize::new(size_of::<FarDrawUniform>() as u64),
            }),
        }],
    })
}

impl FarPropsGpu {
    /// `pipeline` makes a mesh pipeline of the shader's `vs_far` with a fragment entry, the
    /// layout given (globals, material, far draw).
    pub fn new(
        device: &wgpu::Device,
        pipeline: impl Fn(&wgpu::PipelineLayout, &str) -> wgpu::RenderPipeline,
        globals_layout: &wgpu::BindGroupLayout,
        material_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let draw_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("far draw layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    // one buffer, a draw's uniform chosen by its offset
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(size_of::<FarDrawUniform>() as u64),
                },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("far prop pipeline layout"),
            bind_group_layouts: &[
                Some(globals_layout),
                Some(material_layout),
                Some(&draw_layout),
            ],
            immediate_size: 0,
        });
        let stride = device
            .limits()
            .min_uniform_buffer_offset_alignment
            .max(size_of::<FarDrawUniform>() as u32);
        let uniforms = uniform_buffer(device, 64, stride);
        Self {
            opaque: pipeline(&layout, "fs_main"),
            faded: pipeline(&layout, "fs_faded"),
            masked: pipeline(&layout, "fs_masked"),
            uniform_bind_group: uniform_bind_group(device, &draw_layout, &uniforms),
            draw_layout,
            records: Vec::new(),
            instances: instance_buffer(device, 1024),
            uniforms,
            stride,
            copies: Vec::new(),
            draws: Vec::new(),
            impostors: Vec::new(),
            uniform_bytes: Vec::new(),
        }
    }

    /// Uploads records once and gives their id.
    pub fn add_records(&mut self, device: &wgpu::Device, records: &[FarPropInstance]) {
        let label = format!("far props {}", self.records.len());
        self.records.push(
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(&label),
                // an empty buffer is not allowed: one zeroed record for no props
                contents: if records.is_empty() {
                    &[0; RECORD_BYTES as usize]
                } else {
                    bytemuck::cast_slice(records)
                },
                usage: wgpu::BufferUsages::COPY_SRC,
            }),
        );
    }

    /// Takes the frame's far props: writes the records the frame picked itself and every
    /// draw's uniform, and keeps the copies and draws for recording.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &FarFrame,
        origin: Vec3,
    ) {
        let needed = u64::from(frame.instance_count) * RECORD_BYTES;
        if needed > self.instances.size() {
            self.instances = instance_buffer(device, u64::from(frame.instance_count));
        }
        for write in frame.writes {
            let records =
                &frame.written[write.instances.start as usize..write.instances.end as usize];
            if !records.is_empty() {
                queue.write_buffer(
                    &self.instances,
                    u64::from(write.destination) * RECORD_BYTES,
                    bytemuck::cast_slice(records),
                );
            }
        }
        let draws = (frame.draws.len() + frame.impostors.len()) as u64;
        if draws * u64::from(self.stride) > self.uniforms.size() {
            self.uniforms = uniform_buffer(device, draws, self.stride);
            self.uniform_bind_group = uniform_bind_group(device, &self.draw_layout, &self.uniforms);
        }
        if draws > 0 {
            let bytes = &mut self.uniform_bytes;
            bytes.clear();
            bytes.resize(draws as usize * self.stride as usize, 0);
            // the far props' draws, then the impostors'
            let shared = frame
                .draws
                .iter()
                .map(|draw| (draw.sphere, draw.fade, draw.tint))
                .chain(
                    frame
                        .impostors
                        .iter()
                        .map(|draw| (draw.sphere, draw.fade, draw.tint)),
                );
            for (index, (sphere, fade, tint)) in shared.enumerate() {
                let uniform = FarDrawUniform {
                    sphere: sphere.to_array(),
                    origin: origin.extend(0.0).to_array(),
                    fade: [fade.x, fade.y, 0.0, 0.0],
                    tint: tint.to_array(),
                };
                let at = index * self.stride as usize;
                bytes[at..at + size_of::<FarDrawUniform>()]
                    .copy_from_slice(bytemuck::bytes_of(&uniform));
            }
            queue.write_buffer(&self.uniforms, 0, bytes);
        }
        self.copies.clear();
        self.copies.extend_from_slice(frame.copies);
        self.draws.clear();
        self.draws.extend_from_slice(frame.draws);
        self.impostors.clear();
        self.impostors.extend_from_slice(frame.impostors);
    }

    /// Records the frame's copies of the visible slices (before the main pass).
    pub fn copy(&self, encoder: &mut wgpu::CommandEncoder) {
        for copy in &self.copies {
            let count = u64::from(copy.source.end - copy.source.start);
            if count == 0 {
                continue;
            }
            encoder.copy_buffer_to_buffer(
                &self.records[copy.records.index()],
                u64::from(copy.source.start) * RECORD_BYTES,
                &self.instances,
                u64::from(copy.destination) * RECORD_BYTES,
                count * RECORD_BYTES,
            );
        }
    }

    /// The frame's instances.
    pub fn instances(&self) -> &wgpu::Buffer {
        &self.instances
    }
}

#[cfg(test)]
mod tests {
    use std::mem::offset_of;

    use super::*;
    use crate::render::Vertex;
    use crate::render::coverage::fade_mask;
    use crate::render::mesh::MeshInstanceGpu;
    use crate::render::renderer::{MESH_SHADER, assert_layout_matches, assert_vertex_inputs_match};

    /// `[check: shader and layout tests]`: the far record and the vertex together are every
    /// input of `vs_far`, and the draw's uniform matches its WGSL twin; the mesh instance's
    /// new fade too (milestone 10).
    #[test]
    fn the_far_record_and_draw_uniform_match_the_shader() {
        let far: Vec<wgpu::VertexAttribute> = Vertex::LAYOUT
            .attributes
            .iter()
            .chain(FarPropInstance::LAYOUT.attributes)
            .copied()
            .collect();
        assert_vertex_inputs_match("mesh.wgsl", MESH_SHADER, "vs_far", &far);
        // changed by design (milestone 11): the record carries its fade, 28 to 32 bytes
        assert_eq!(size_of::<FarPropInstance>(), 32);
        // the impostors read the same records, without a mesh's vertex
        assert_vertex_inputs_match(
            "mesh.wgsl",
            MESH_SHADER,
            "vs_impostor",
            FarPropInstance::LAYOUT.attributes,
        );
        assert_layout_matches(
            "mesh.wgsl",
            MESH_SHADER,
            "FarDraw",
            size_of::<FarDrawUniform>(),
            &[
                ("sphere", offset_of!(FarDrawUniform, sphere)),
                ("origin", offset_of!(FarDrawUniform, origin)),
                ("fade", offset_of!(FarDrawUniform, fade)),
                ("tint", offset_of!(FarDrawUniform, tint)),
            ],
        );
        let mesh: Vec<wgpu::VertexAttribute> = Vertex::LAYOUT
            .attributes
            .iter()
            .chain(MeshInstanceGpu::LAYOUT.attributes)
            .copied()
            .collect();
        assert_vertex_inputs_match("mesh.wgsl", MESH_SHADER, "vs_main", &mesh);
    }

    /// `[check: far props selection tests]`: the fade is full before its start, none from its
    /// end, linear between; its mask covers as many of a 2 x 2 block's 16 samples as its
    /// level, spread over the block.
    #[test]
    fn the_fade_falls_with_the_distance_and_its_mask_covers_its_share() {
        assert_eq!(fade_amount(100.0, 2700.0, 3000.0), 1.0);
        assert_eq!(fade_amount(2850.0, 2700.0, 3000.0), 0.5);
        assert_eq!(fade_amount(3000.0, 2700.0, 3000.0), 0.0);
        assert_eq!(fade_amount(5000.0, 2700.0, 3000.0), 0.0);
        assert_eq!(fade_amount(10.0, 100.0, 100.0), 1.0);
        for level in 0..=16 {
            let amount = level as f32 / 16.0;
            let masks: Vec<u32> = [(0, 0), (1, 0), (0, 1), (1, 1)]
                .iter()
                .map(|&pixel| fade_mask(amount, pixel))
                .collect();
            let covered: u32 = masks.iter().map(|mask| mask.count_ones()).sum();
            assert_eq!(covered, level, "{amount}");
            // no pixel gets two more samples than another
            let (low, high) = masks.iter().fold((4, 0), |(low, high), mask| {
                (low.min(mask.count_ones()), high.max(mask.count_ones()))
            });
            assert!(high - low <= 1, "{amount}: {masks:?}");
        }
        assert_eq!(fade_mask(1.0, (7, 3)), 0b1111);
        assert_eq!(fade_mask(0.0, (7, 3)), 0);
    }
}
