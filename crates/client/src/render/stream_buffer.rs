//! A GPU buffer whose contents are rewritten every frame from the CPU (debug lines,
//! text). The buffer is kept between frames and only replaced by a bigger one when
//! the data no longer fits, so a normal frame allocates nothing.

pub struct StreamBuffer {
    label: &'static str,
    usage: wgpu::BufferUsages,
    buffer: wgpu::Buffer,
}

impl StreamBuffer {
    pub fn new(
        device: &wgpu::Device,
        label: &'static str,
        usage: wgpu::BufferUsages,
        initial_bytes: u64,
    ) -> Self {
        let usage = usage | wgpu::BufferUsages::COPY_DST;
        Self {
            label,
            usage,
            buffer: create(device, label, usage, initial_bytes),
        }
    }

    /// Copies `bytes` to the start of the buffer, growing it first if needed
    /// (to the next power of two, so a slowly growing amount reallocates rarely).
    pub fn write(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        let needed = bytes.len() as u64;
        if needed > self.buffer.size() {
            log::debug!("growing the {} buffer to {needed} bytes", self.label);
            self.buffer = create(device, self.label, self.usage, needed.next_power_of_two());
        }
        queue.write_buffer(&self.buffer, 0, bytes);
    }

    pub fn buffer(&self) -> &wgpu::Buffer {
        &self.buffer
    }
}

fn create(
    device: &wgpu::Device,
    label: &str,
    usage: wgpu::BufferUsages,
    size: u64,
) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        // a buffer copied with write_buffer must be a multiple of 4 bytes
        size: size.max(4).next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT),
        usage,
        mapped_at_creation: false,
    })
}
