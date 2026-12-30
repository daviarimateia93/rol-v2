//! Measures how long the GPU takes to run the frame's passes: the shadow passes (milestone
//! 12) and the main pass.
//!
//! The CPU only *records* commands and submits them; the GPU runs them later, in
//! parallel, often a frame or two behind. So the CPU clock cannot time GPU work.
//! Instead the GPU writes its own clock into a *query set* when the pass begins and
//! ends (`RenderPassTimestampWrites`, feature `TIMESTAMP_QUERY`). Those values are
//! resolved into a buffer, copied into a buffer the CPU can map (`MAP_READ`) and
//! read with `map_async`, which calls back once the GPU has finished.
//!
//! To never make the frame wait for the GPU, readback goes through a ring of
//! [`RING_SIZE`] buffers: each frame writes into a free one, and results are
//! collected from the ones whose mapping has completed. If all are still busy, that
//! frame is simply not measured.
//!
//! Pass-level timestamps cover shadows, the HDR scene, bloom and display composition.
//! The frame's time runs from its first to its last pass. On a tile-based GPU passes may
//! overlap, so the parts need not add up to the whole.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

pub const RING_SIZE: usize = 3;
const QUERY_COUNT: u32 = 8;
const MAIN_FIRST: u32 = 2;
const BLOOM_FIRST: u32 = 4;
const COMPOSITION_FIRST: u32 = 6;
const RESULT_BYTES: u64 = QUERY_COUNT as u64 * size_of::<u64>() as u64;

/// A frame's GPU times: the whole frame's, and the shadow passes' when there were any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GpuTimes {
    pub frame: Option<Duration>,
    pub shadows: Option<Duration>,
    pub scene: Option<Duration>,
    pub bloom: Option<Duration>,
    pub composition: Option<Duration>,
}

/// An out-of-order pair or an error sentinel cannot measure a pass. Treating reversed samples
/// as a wrap can make a Metal frame appear to have taken hundreds of years.
fn timestamp_duration(begin: u64, end: u64, period: f64) -> Option<Duration> {
    if end == u64::MAX {
        return None;
    }
    let ticks = end.checked_sub(begin)?;
    Some(Duration::from_nanos((ticks as f64 * period).round() as u64))
}

#[test]
fn reversed_or_failed_timestamps_are_unavailable() {
    assert_eq!(
        timestamp_duration(1000, 3000, 0.5),
        Some(Duration::from_nanos(1000))
    );
    assert_eq!(timestamp_duration(3000, 1000, 1.0), None);
    assert_eq!(timestamp_duration(3000, u64::MAX, 1.0), None);
}

// The life of a readback slot.
const FREE: u8 = 0;
/// Its copy was recorded in the frame being built.
const RECORDED: u8 = 1;
/// `map_async` was called; waiting for the GPU.
const MAPPING: u8 = 2;
/// Mapped: the timestamps can be read.
const READY: u8 = 3;
/// The mapping failed (for example the device was lost): the slot is retired, since
/// unmapping a buffer that never mapped would be an error of its own.
const FAILED: u8 = 4;

struct Slot {
    buffer: wgpu::Buffer,
    /// Which frame's timestamps it holds (frames are numbered as they are armed).
    frame: u64,
    /// Whether that frame had shadow passes (else only the main pass's two were written).
    shadows: bool,
    bloom: bool,
    /// Written by the `map_async` callback, which may run on another thread.
    state: Arc<AtomicU8>,
}

pub struct GpuTimer {
    query_set: wgpu::QuerySet,
    resolve_buffer: wgpu::Buffer,
    slots: [Slot; RING_SIZE],
    /// Nanoseconds per timestamp tick.
    period: f64,
    /// The slot armed for the frame being recorded.
    armed: Option<usize>,
    /// Frames measured so far, to number them.
    frames_armed: u64,
    /// The newest result and the number of its frame.
    latest: Option<(u64, GpuTimes)>,
}

impl GpuTimer {
    /// `None` when the device was created without `TIMESTAMP_QUERY` (not every
    /// adapter has it); the statistics then show "n/a".
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Self> {
        if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let query_set = device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("main pass timestamps"),
            ty: wgpu::QueryType::Timestamp,
            count: QUERY_COUNT,
        });
        let resolve_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("timestamp resolve"),
            size: RESULT_BYTES,
            // QUERY_RESOLVE cannot be combined with MAP_READ, hence the extra copy
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let slots = std::array::from_fn(|index| Slot {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(&format!("timestamp readback {index}")),
                size: RESULT_BYTES,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            frame: 0,
            shadows: false,
            bloom: false,
            state: Arc::new(AtomicU8::new(FREE)),
        });
        Some(Self {
            query_set,
            resolve_buffer,
            slots,
            period: f64::from(queue.get_timestamp_period()),
            armed: None,
            frames_armed: 0,
            latest: None,
        })
    }

    /// Reads every slot whose mapping finished and returns the most recent GPU times.
    /// Call `device.poll` before, so finished mappings run their callbacks.
    pub fn collect(&mut self) -> Option<GpuTimes> {
        for slot in &self.slots {
            if slot.state.load(Ordering::Acquire) != READY {
                continue;
            }
            let stamps: [u64; QUERY_COUNT as usize] = {
                let view = slot
                    .buffer
                    .get_mapped_range(..)
                    .expect("a READY timestamp slot is mapped");
                std::array::from_fn(|i| {
                    bytemuck::pod_read_unaligned::<u64>(&view[i * 8..i * 8 + 8])
                })
            };
            slot.buffer.unmap();
            slot.state.store(FREE, Ordering::Release);
            let between = |begin, end| timestamp_duration(begin, end, self.period);
            let pair = |first: u32| between(stamps[first as usize], stamps[first as usize + 1]);
            let first = if slot.shadows { 0 } else { MAIN_FIRST as usize };
            let times = GpuTimes {
                frame: between(stamps[first], stamps[COMPOSITION_FIRST as usize + 1]),
                shadows: slot.shadows.then(|| pair(0)).flatten(),
                scene: pair(MAIN_FIRST),
                bloom: slot.bloom.then(|| pair(BLOOM_FIRST)).flatten(),
                composition: pair(COMPOSITION_FIRST),
            };
            // slots can finish in any order: keep the newest frame's time
            if self.latest.is_none_or(|(frame, _)| slot.frame > frame) {
                self.latest = Some((slot.frame, times));
            }
        }
        self.latest.map(|(_, times)| times)
    }

    /// The GPU times of the last frame armed, once collected; `None` if that frame was not
    /// measured or its result has not arrived.
    pub fn last_frame(&self) -> Option<GpuTimes> {
        self.latest
            .filter(|&(frame, _)| frame == self.frames_armed)
            .map(|(_, times)| times)
    }

    /// Picks a free slot for the frame being recorded, which has shadow passes or not;
    /// `false` if every slot is still busy (the frame is not measured).
    pub fn arm(&mut self, shadows: bool, bloom: bool) -> bool {
        let Some(free) = self
            .slots
            .iter()
            .position(|slot| slot.state.load(Ordering::Acquire) == FREE)
        else {
            self.armed = None;
            return false;
        };
        self.frames_armed += 1;
        let slot = &mut self.slots[free];
        slot.frame = self.frames_armed;
        slot.shadows = shadows;
        slot.bloom = bloom;
        slot.state.store(RECORDED, Ordering::Release);
        self.armed = Some(free);
        true
    }

    /// The timestamp writes of a shadow pass (milestone 12): the first writes the shadows'
    /// beginning, the last their end; `None` when the frame is not measured or the pass is
    /// neither.
    pub fn shadow_pass_timestamps(
        &self,
        first: bool,
        last: bool,
    ) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        self.armed?;
        (first || last).then_some(wgpu::RenderPassTimestampWrites {
            query_set: &self.query_set,
            beginning_of_pass_write_index: first.then_some(0),
            end_of_pass_write_index: last.then_some(1),
        })
    }

    /// The timestamp writes of the main pass, or `None` when the frame is not measured.
    pub fn main_pass_timestamps(&self) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        self.armed?;
        Some(wgpu::RenderPassTimestampWrites {
            query_set: &self.query_set,
            beginning_of_pass_write_index: Some(MAIN_FIRST),
            end_of_pass_write_index: Some(MAIN_FIRST + 1),
        })
    }

    pub fn composition_timestamps(&self) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        self.armed?;
        Some(wgpu::RenderPassTimestampWrites {
            query_set: &self.query_set,
            beginning_of_pass_write_index: Some(COMPOSITION_FIRST),
            end_of_pass_write_index: Some(COMPOSITION_FIRST + 1),
        })
    }

    pub fn bloom_timestamps(&self, first: bool) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        self.armed?;
        Some(wgpu::RenderPassTimestampWrites {
            query_set: &self.query_set,
            beginning_of_pass_write_index: first.then_some(BLOOM_FIRST),
            end_of_pass_write_index: (!first).then_some(BLOOM_FIRST + 1),
        })
    }

    /// Copy only written queries into the readback slot.
    pub fn resolve(&self, encoder: &mut wgpu::CommandEncoder) {
        let Some(armed) = self.armed else {
            return;
        };
        let first = if self.slots[armed].shadows {
            0
        } else {
            MAIN_FIRST
        };
        let mut resolve = |start, end| {
            let word = size_of::<u64>() as u64;
            // Resolves require 256-byte alignment. Resolve at zero, then copy into place.
            encoder.resolve_query_set(&self.query_set, start..end, &self.resolve_buffer, 0);
            encoder.copy_buffer_to_buffer(
                &self.resolve_buffer,
                0,
                &self.slots[armed].buffer,
                u64::from(start) * word,
                u64::from(end - start) * word,
            );
        };
        if self.slots[armed].bloom {
            resolve(first, QUERY_COUNT);
        } else {
            resolve(first, BLOOM_FIRST);
            resolve(COMPOSITION_FIRST, QUERY_COUNT);
        }
    }

    /// After the frame was submitted: asks for the armed slot to be mapped. The
    /// callback only flips the slot's state; [`Self::collect`] reads it later.
    pub fn submitted(&mut self) {
        let Some(armed) = self.armed.take() else {
            return;
        };
        let slot = &self.slots[armed];
        slot.state.store(MAPPING, Ordering::Release);
        let state = Arc::clone(&slot.state);
        slot.buffer
            .map_async(wgpu::MapMode::Read, .., move |result| {
                let next = if result.is_ok() { READY } else { FAILED };
                state.store(next, Ordering::Release);
            });
    }
}
