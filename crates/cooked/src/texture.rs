//! Textures as plain data (milestone 4, moved here from the client's `render::texture` by
//! milestone 10) and the **cooked texture** file the cooker writes and the client reads
//! (milestone 10, D2 (a)).
//!
//! - A **texel** is one pixel of a texture. [`TextureData`] holds the texels of every **mip
//!   level**: level 0 is the image, each next level is half as wide and half as tall, down to
//!   1 x 1. The GPU reads the level whose texels are about the size of a screen pixel, so a
//!   distant surface shows the average of its texels instead of a random one of them (which
//!   shimmers when the camera moves: aliasing).
//! - **sRGB**: images store colors sRGB-encoded (more of the 256 steps spent on dark tones,
//!   where the eye is more sensitive). Lighting must happen on linear values, so color
//!   textures are uploaded in an sRGB format and the GPU decodes each texel when sampling.
//!   Averaging for mipmaps must also happen in linear space: the average of sRGB black (0)
//!   and white (255) is linear 0.5, which is sRGB 188, not 128.
//! - **Block compression** (BC, milestone 10, D3 (a)): a GPU-compressed format stores 4 x 4
//!   texels in one **block** the GPU reads directly, without decoding the texture first.
//!   **BC7** keeps a block in 16 bytes (a byte per texel, a quarter of RGBA8) with alpha and
//!   an sRGB variant; its sides must be multiples of 4, while levels smaller than a block
//!   still take a whole block (their **physical** size is the block's).
//!
//! **The cooked texture** ([`CookedTexture`]), version 1, little-endian: magic `ROLTEXT\0`,
//! the version (`u32`), the source's stamp (`u64`), the format, width, height, layers and
//! level count (`u32` each), then **a table of each stored level's offset and length** (`u32`
//! each), then the levels **smallest first** (KTX2's order), each level holding all its
//! layers one after the other, each level's data starting at a multiple of 16 bytes. A reader
//! that only wants the small levels reads a prefix of the file (mip streaming, milestone 7's
//! D9, when textures are large enough to need it).

use std::fmt;
use std::sync::LazyLock;

use super::bytes::{CookedError, Reader, invalid};

/// The largest texture side accepted, checked before anything is allocated.
pub const MAX_TEXTURE_SIDE: u32 = 4096;

/// How a texture's texels are stored, and so which GPU format it is uploaded as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TextureFormat {
    /// RGBA, 8 bits per channel, colors sRGB-encoded: decoded to linear by the GPU when
    /// sampled. For colors (base color textures).
    Rgba8Srgb,
    /// RGBA, 8 bits per channel, used as they are: for data that is not a color, such as the
    /// terrain's splat map (blending weights), later normal maps and masks. Decoding it as
    /// sRGB would bend the weights.
    Rgba8Linear,
    /// One 32-bit float per texel: the terrain's heights in meters (milestone 8, D13 (b)), the
    /// very values the ground queries read. Not filterable without an optional feature; the
    /// vertex shader reads texels exactly (`textureLoad`), so it needs none.
    R32Float,
    /// Two signed 8-bit channels per texel, read as -1 to 1 (`c / 127`): the horizontal
    /// components of the terrain's normals (milestone 8, D7 (b)); the up component is rebuilt
    /// from them, so a normal takes two bytes.
    Rg8Snorm,
    /// BC7, colors sRGB-encoded (milestone 10, D3 (a)): 4 x 4 texels in 16 bytes, decoded by
    /// the GPU when sampled. Every cooked color texture.
    Bc7Srgb,
    /// BC7 with values used as they are (milestone 11, D5 (α)): data that is not a color, the
    /// impostors' normal atlases (three channels, so a normal in any direction).
    Bc7Linear,
}

impl TextureFormat {
    /// Every format, in the order of their codes in a cooked file.
    pub const ALL: [Self; 6] = [
        Self::Rgba8Srgb,
        Self::Rgba8Linear,
        Self::R32Float,
        Self::Rg8Snorm,
        Self::Bc7Srgb,
        Self::Bc7Linear,
    ];

    /// The format's code in a cooked texture file.
    pub fn code(self) -> u32 {
        match self {
            Self::Rgba8Srgb => 1,
            Self::Rgba8Linear => 2,
            Self::R32Float => 3,
            Self::Rg8Snorm => 4,
            Self::Bc7Srgb => 5,
            Self::Bc7Linear => 6,
        }
    }

    /// The format of a code, if it names one.
    pub fn from_code(code: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|format| format.code() == code)
    }

    /// Texels per side of one block: the unit the format stores (1 for plain formats, 4 for
    /// the BC formats).
    pub fn block_size(self) -> u32 {
        match self {
            Self::Rgba8Srgb | Self::Rgba8Linear | Self::R32Float | Self::Rg8Snorm => 1,
            Self::Bc7Srgb | Self::Bc7Linear => 4,
        }
    }

    /// Bytes of one block.
    pub fn bytes_per_block(self) -> u32 {
        match self {
            Self::Rgba8Srgb | Self::Rgba8Linear | Self::R32Float => 4,
            Self::Rg8Snorm => 2,
            Self::Bc7Srgb | Self::Bc7Linear => 16,
        }
    }

    /// Bytes of one row of blocks of a level `width` texels wide.
    pub fn bytes_per_row(self, width: u32) -> u32 {
        width.div_ceil(self.block_size()) * self.bytes_per_block()
    }

    /// Rows of blocks of a level `height` texels tall.
    pub fn rows(self, height: u32) -> u32 {
        height.div_ceil(self.block_size())
    }

    /// Bytes of a whole level.
    pub fn level_bytes(self, width: u32, height: u32) -> usize {
        self.bytes_per_row(width) as usize * self.rows(height) as usize
    }

    /// The size a level of `width` x `height` texels takes in memory: rounded up to whole
    /// blocks (a 2 x 2 level of a BC format is one 4 x 4 block). What a copy to the GPU must
    /// name (milestone 10: wgpu refuses a BC copy narrower than a block).
    pub fn physical_size(self, width: u32, height: u32) -> (u32, u32) {
        let block = self.block_size();
        (
            width.div_ceil(block) * block,
            height.div_ceil(block) * block,
        )
    }

    pub fn is_srgb(self) -> bool {
        match self {
            Self::Rgba8Srgb | Self::Bc7Srgb => true,
            Self::Rgba8Linear | Self::R32Float | Self::Rg8Snorm | Self::Bc7Linear => false,
        }
    }

    /// Whether texels are stored in compressed blocks.
    pub fn is_compressed(self) -> bool {
        self.block_size() > 1
    }

    /// A short name, for logs and the overlay.
    pub fn name(self) -> &'static str {
        match self {
            Self::Rgba8Srgb => "RGBA8 sRGB",
            Self::Rgba8Linear => "RGBA8",
            Self::R32Float => "R32F",
            Self::Rg8Snorm => "RG8 snorm",
            Self::Bc7Srgb => "BC7 sRGB",
            Self::Bc7Linear => "BC7",
        }
    }
}

/// A texture on the CPU with its whole mip chain, ready to upload: the texture's counterpart
/// of a mesh's data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextureData {
    pub width: u32,
    pub height: u32,
    pub format: TextureFormat,
    /// The bytes of every mip level, level 0 (full size) first, rows top to bottom.
    pub levels: Vec<Vec<u8>>,
}

/// Why texels cannot become a texture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextureError {
    TooLarge { width: u32, height: u32 },
    NotPowerOfTwo { width: u32, height: u32 },
}

impl fmt::Display for TextureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge { width, height } => write!(
                f,
                "the image is {width} x {height}, larger than the {MAX_TEXTURE_SIDE} x \
                 {MAX_TEXTURE_SIDE} limit"
            ),
            Self::NotPowerOfTwo { width, height } => write!(
                f,
                "the image is {width} x {height}: texture sides must be powers of two \
                 (1, 2, 4, ... {MAX_TEXTURE_SIDE})"
            ),
        }
    }
}

impl std::error::Error for TextureError {}

/// The number of levels of a full mip chain from `width` x `height` down to 1 x 1.
pub fn full_chain_length(width: u32, height: u32) -> usize {
    width.max(height).max(1).ilog2() as usize + 1
}

impl TextureData {
    /// A texture from RGBA 8-bit texels (top row first), with its mip chain built. Sides must
    /// be powers of two, so halving them is always exact.
    pub fn from_rgba8(
        width: u32,
        height: u32,
        format: TextureFormat,
        rgba: Vec<u8>,
    ) -> Result<Self, TextureError> {
        if width > MAX_TEXTURE_SIDE || height > MAX_TEXTURE_SIDE {
            return Err(TextureError::TooLarge { width, height });
        }
        if !width.is_power_of_two() || !height.is_power_of_two() {
            return Err(TextureError::NotPowerOfTwo { width, height });
        }
        assert_eq!(
            rgba.len(),
            format.level_bytes(width, height),
            "the RGBA bytes do not match a {width} x {height} image"
        );
        Ok(Self {
            width,
            height,
            format,
            levels: mip_chain(width, height, format, rgba),
        })
    }

    /// A texture of one level only, any size up to [`MAX_TEXTURE_SIDE`]: for data textures
    /// read where their texels are about pixel-sized or larger, which need neither mipmaps
    /// nor power-of-two sides (the terrain's splat map, 257 x 257: one texel per height
    /// sample).
    pub fn single_level(
        width: u32,
        height: u32,
        format: TextureFormat,
        rgba: Vec<u8>,
    ) -> Result<Self, TextureError> {
        if width > MAX_TEXTURE_SIDE || height > MAX_TEXTURE_SIDE {
            return Err(TextureError::TooLarge { width, height });
        }
        assert!(width > 0 && height > 0, "a texture has at least one texel");
        assert_eq!(
            rgba.len(),
            format.level_bytes(width, height),
            "the RGBA bytes do not match a {width} x {height} image"
        );
        Ok(Self {
            width,
            height,
            format,
            levels: vec![rgba],
        })
    }

    /// A linear RGBA data texture of any size with its mip chain (milestone 8, D3 (a)): each
    /// level half the one above, rounded down (257, 128, 64 ... 1, as the GPU sizes them),
    /// each texel the average of the 2 x 2 texels above it. On an odd side the last texel is
    /// left out of the next level, so a level's texel centers drift from the samples by up to
    /// half of its texel: accepted for the terrain's splat maps, whose smaller levels are only
    /// seen from far away.
    pub fn linear_with_mipmaps(
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) -> Result<Self, TextureError> {
        let format = TextureFormat::Rgba8Linear;
        if width > MAX_TEXTURE_SIDE || height > MAX_TEXTURE_SIDE {
            return Err(TextureError::TooLarge { width, height });
        }
        assert!(width > 0 && height > 0, "a texture has at least one texel");
        assert_eq!(
            rgba.len(),
            format.level_bytes(width, height),
            "the RGBA bytes do not match a {width} x {height} image"
        );
        Ok(Self {
            width,
            height,
            format,
            levels: mip_chain(width, height, format, rgba),
        })
    }

    /// A texture from levels built by their own rule (the terrain's normal maps, a cooked
    /// texture's compressed levels): every level from `width` x `height` down to 1 x 1, each
    /// half the one above rounded down.
    pub fn from_levels(
        width: u32,
        height: u32,
        format: TextureFormat,
        levels: Vec<Vec<u8>>,
    ) -> Result<Self, TextureError> {
        if width > MAX_TEXTURE_SIDE || height > MAX_TEXTURE_SIDE {
            return Err(TextureError::TooLarge { width, height });
        }
        let texture = Self {
            width,
            height,
            format,
            levels,
        };
        assert_eq!(
            texture.levels.len(),
            full_chain_length(width, height),
            "a full mip chain"
        );
        for (level, bytes) in texture.levels.iter().enumerate() {
            let (w, h) = texture.level_size(level);
            assert_eq!(bytes.len(), format.level_bytes(w, h), "level {level}");
        }
        Ok(texture)
    }

    /// The size in texels of mip level `level`.
    pub fn level_size(&self, level: usize) -> (u32, u32) {
        ((self.width >> level).max(1), (self.height >> level).max(1))
    }

    /// The bytes of every level.
    pub fn bytes(&self) -> u64 {
        self.levels.iter().map(|level| level.len() as u64).sum()
    }

    /// One white texel: what a material without a texture samples, so its tint is its color.
    pub fn white() -> Self {
        Self::from_rgba8(1, 1, TextureFormat::Rgba8Srgb, vec![255; 4])
            .expect("1 x 1 is a valid texture size")
    }

    /// A magenta and black checkerboard, used instead of a texture that failed to load: the
    /// problem shows on screen and the client keeps running.
    pub fn fallback() -> Self {
        Self::fallback_sized(64, 64).expect("64 x 64 is a valid texture size")
    }

    /// The fallback checkerboard at a given size (8 x 8 squares), for where the size is
    /// imposed: a layer of a texture array, whose layers all have the same size.
    pub fn fallback_sized(width: u32, height: u32) -> Result<Self, TextureError> {
        let (cell_x, cell_y) = ((width / 8).max(1), (height / 8).max(1));
        let rgba = (0..width * height)
            .flat_map(|i| {
                let (x, y) = (i % width, i / width);
                if (x / cell_x + y / cell_y).is_multiple_of(2) {
                    [255, 0, 255, 255]
                } else {
                    [0, 0, 0, 255]
                }
            })
            .collect();
        Self::from_rgba8(width, height, TextureFormat::Rgba8Srgb, rgba)
    }

    /// This sRGB RGBA8 texture as BC7 made only of **solid blocks** (milestone 10, D3 (i)):
    /// each 4 x 4 block one color, the average of its texels (in linear space). Exact for an
    /// image of solid 4 x 4 squares such as the fallback checkerboard, and no encoder needed:
    /// what a BC7 layer array holds in place of a layer that failed to load, since every
    /// layer of an array shares one format. Sides must be multiples of 4.
    pub fn to_solid_bc7(&self) -> Self {
        assert_eq!(
            self.format,
            TextureFormat::Rgba8Srgb,
            "an sRGB RGBA8 texture"
        );
        assert!(
            self.width.is_multiple_of(4) && self.height.is_multiple_of(4),
            "BC7 sides are multiples of 4"
        );
        let levels = self
            .levels
            .iter()
            .enumerate()
            .map(|(level, rgba)| {
                let (width, height) = self.level_size(level);
                let (blocks_x, blocks_y) = (width.div_ceil(4), height.div_ceil(4));
                let mut blocks = Vec::with_capacity((blocks_x * blocks_y * 16) as usize);
                for block_y in 0..blocks_y {
                    for block_x in 0..blocks_x {
                        let mut sum = [0.0_f32; 4];
                        let mut count = 0.0;
                        for y in block_y * 4..(block_y * 4 + 4).min(height) {
                            for x in block_x * 4..(block_x * 4 + 4).min(width) {
                                let at = ((y * width + x) * 4) as usize;
                                for channel in 0..3 {
                                    sum[channel] += srgb_byte_to_linear(rgba[at + channel]);
                                }
                                sum[3] += f32::from(rgba[at + 3]) / 255.0;
                                count += 1.0;
                            }
                        }
                        let [r, g, b, a] = sum.map(|value| value / count);
                        blocks.extend_from_slice(&solid_bc7_block([
                            linear_to_srgb_byte(r),
                            linear_to_srgb_byte(g),
                            linear_to_srgb_byte(b),
                            unorm_to_byte(a),
                        ]));
                    }
                }
                blocks
            })
            .collect();
        Self {
            width: self.width,
            height: self.height,
            format: TextureFormat::Bc7Srgb,
            levels,
        }
    }
}

/// A BC7 block of one color (RGBA, 8 bits per channel): mode 5 (one subset, color and alpha
/// apart, no rotation), both endpoints the color and every index 0. Color endpoints have 7
/// bits (the decoder widens `c` to `c << 1 | c >> 6`), alpha 8: black, white and the
/// fallback's magenta come out exact, other colors within one step.
pub fn solid_bc7_block(rgba: [u8; 4]) -> [u8; 16] {
    // the 7-bit value whose widening is nearest to the byte
    let seven = |byte: u8| {
        (0..128_u32)
            .min_by_key(|&c| ((c << 1) | (c >> 6)).abs_diff(u32::from(byte)))
            .expect("128 candidates")
    };
    let mut bits: u128 = 1 << 5; // mode 5: five 0 bits, then a 1
    let mut at = 8; // after the mode (6 bits) and the rotation (2 bits, 0)
    let mut put = |value: u32, width: u32| {
        bits |= u128::from(value) << at;
        at += width;
    };
    for &byte in &rgba[..3] {
        let value = seven(byte);
        // the two endpoints of the channel
        put(value, 7);
        put(value, 7);
    }
    put(u32::from(rgba[3]), 8);
    put(u32::from(rgba[3]), 8);
    // the color and alpha indices (31 bits each) stay 0: every texel is endpoint 0
    bits.to_le_bytes()
}

/// The exact sRGB decode (the standard's transfer function), in f64.
fn srgb_to_linear_exact(encoded: f64) -> f64 {
    if encoded <= 0.04045 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    }
}

/// Linear value of every sRGB byte. A table, because a `powf` per channel is slow in our own
/// code's builds (`opt-level = 1`).
static SRGB_TO_LINEAR: LazyLock<[f32; 256]> =
    LazyLock::new(|| std::array::from_fn(|byte| srgb_to_linear_exact(byte as f64 / 255.0) as f32));

/// The linear values halfway (in sRGB) between consecutive bytes: the byte nearest to a
/// linear value is the number of thresholds below it. Exactly the rounding of the sRGB
/// encode, without a `powf`.
static SRGB_THRESHOLDS: LazyLock<[f32; 255]> = LazyLock::new(|| {
    std::array::from_fn(|byte| srgb_to_linear_exact((byte as f64 + 0.5) / 255.0) as f32)
});

/// The linear value of an sRGB-encoded byte.
pub fn srgb_byte_to_linear(byte: u8) -> f32 {
    SRGB_TO_LINEAR[byte as usize]
}

/// The sRGB-encoded byte nearest to a linear value.
pub fn linear_to_srgb_byte(linear: f32) -> u8 {
    SRGB_THRESHOLDS.partition_point(|&threshold| threshold < linear) as u8
}

fn unorm_to_byte(value: f32) -> u8 {
    (value * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Every mip level from `level0` down to 1 x 1, each texel the average of the 2 x 2 texels
/// above it (a box filter). Colors of an sRGB texture are averaged in linear space; alpha is
/// always linear. The chain is carried in f32 from level to level and only quantized to
/// bytes when each level is written: re-quantizing at every level would add up rounding
/// errors.
fn mip_chain(width: u32, height: u32, format: TextureFormat, level0: Vec<u8>) -> Vec<Vec<u8>> {
    let srgb = format.is_srgb();
    let color_to_linear = |byte: u8| {
        if srgb {
            srgb_byte_to_linear(byte)
        } else {
            f32::from(byte) / 255.0
        }
    };
    let color_to_byte = |value: f32| {
        if srgb {
            linear_to_srgb_byte(value)
        } else {
            unorm_to_byte(value)
        }
    };

    let mut current: Vec<[f32; 4]> = level0
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&[r, g, b, a]| {
            [
                color_to_linear(r),
                color_to_linear(g),
                color_to_linear(b),
                f32::from(a) / 255.0,
            ]
        })
        .collect();
    let mut levels = vec![level0];
    let (mut level_width, mut level_height) = (width as usize, height as usize);

    while level_width > 1 || level_height > 1 {
        let (next_width, next_height) = ((level_width / 2).max(1), (level_height / 2).max(1));
        let mut next = Vec::with_capacity(next_width * next_height);
        for y in 0..next_height {
            // a side already at 1 averages the same texel twice
            let rows = [2 * y, (2 * y + 1).min(level_height - 1)];
            for x in 0..next_width {
                let columns = [2 * x, (2 * x + 1).min(level_width - 1)];
                let mut sum = [0.0_f32; 4];
                for row in rows {
                    for column in columns {
                        let texel = current[row * level_width + column];
                        for channel in 0..4 {
                            sum[channel] += texel[channel];
                        }
                    }
                }
                next.push(sum.map(|value| value / 4.0));
            }
        }

        levels.push(
            next.iter()
                .flat_map(|&[r, g, b, a]| {
                    [
                        color_to_byte(r),
                        color_to_byte(g),
                        color_to_byte(b),
                        unorm_to_byte(a),
                    ]
                })
                .collect(),
        );
        current = next;
        (level_width, level_height) = (next_width, next_height);
    }
    levels
}

/// The cooked texture format's version this crate reads and writes.
pub const TEXTURE_FORMAT_VERSION: u32 = 1;
const TEXTURE_MAGIC: &[u8; 8] = b"ROLTEXT\0";
/// Where every level's data starts: a multiple of this many bytes.
pub const LEVEL_ALIGNMENT: usize = 16;
/// The bytes before the level table: magic, version, stamp, format, width, height, layers,
/// level count.
const HEADER_BYTES: usize = 8 + 4 + 8 + 5 * 4;

/// A cooked texture: a 2D texture or an array of layers of one size and format, with its mip
/// levels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CookedTexture {
    pub format: TextureFormat,
    pub width: u32,
    pub height: u32,
    pub layers: u32,
    /// Every level, level 0 (full size) first; a level holds all its layers one after the
    /// other.
    pub levels: Vec<Vec<u8>>,
    /// Which source and cooker made it.
    pub source: u64,
}

/// A cooked texture's header: what its levels hold, without them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextureHeader {
    pub format: TextureFormat,
    pub width: u32,
    pub height: u32,
    pub layers: u32,
    pub level_count: u32,
    pub source: u64,
}

impl TextureHeader {
    /// The size in texels of mip level `level`.
    pub fn level_size(&self, level: usize) -> (u32, u32) {
        ((self.width >> level).max(1), (self.height >> level).max(1))
    }

    /// The bytes of mip level `level`, all its layers.
    pub fn level_bytes(&self, level: usize) -> usize {
        let (width, height) = self.level_size(level);
        self.format.level_bytes(width, height) * self.layers as usize
    }
}

/// Where each stored level is: (offset from the file's start, length), smallest level
/// first.
type LevelTable = Vec<(usize, usize)>;

impl CookedTexture {
    /// A cooked 2D texture of `texture`.
    pub fn from_texture(texture: &TextureData, source: u64) -> Self {
        Self {
            format: texture.format,
            width: texture.width,
            height: texture.height,
            layers: 1,
            levels: texture.levels.clone(),
            source,
        }
    }

    /// The header this texture writes.
    pub fn header(&self) -> TextureHeader {
        TextureHeader {
            format: self.format,
            width: self.width,
            height: self.height,
            layers: self.layers,
            level_count: self.levels.len() as u32,
            source: self.source,
        }
    }

    /// Layer `layer` as a texture of its own.
    pub fn layer(&self, layer: u32) -> TextureData {
        assert!(layer < self.layers, "layer {layer} of {}", self.layers);
        let header = self.header();
        let levels = self
            .levels
            .iter()
            .enumerate()
            .map(|(level, bytes)| {
                let size = header.level_bytes(level) / self.layers as usize;
                bytes[size * layer as usize..size * (layer as usize + 1)].to_vec()
            })
            .collect();
        TextureData {
            width: self.width,
            height: self.height,
            format: self.format,
            levels,
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let header = self.header();
        let mut out = Vec::new();
        out.extend_from_slice(TEXTURE_MAGIC);
        out.extend_from_slice(&TEXTURE_FORMAT_VERSION.to_le_bytes());
        out.extend_from_slice(&self.source.to_le_bytes());
        for value in [
            self.format.code(),
            self.width,
            self.height,
            self.layers,
            header.level_count,
        ] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        // the table, then the levels smallest first, each aligned
        let table_end = HEADER_BYTES + self.levels.len() * 8;
        let mut offset = table_end.next_multiple_of(LEVEL_ALIGNMENT);
        let mut table = Vec::with_capacity(self.levels.len());
        for level in self.levels.iter().rev() {
            table.push((offset, level.len()));
            offset = (offset + level.len()).next_multiple_of(LEVEL_ALIGNMENT);
        }
        for &(offset, length) in &table {
            let offset = u32::try_from(offset).expect("a texture is smaller than 4 GiB");
            let length = u32::try_from(length).expect("a level is smaller than 4 GiB");
            out.extend_from_slice(&offset.to_le_bytes());
            out.extend_from_slice(&length.to_le_bytes());
        }
        for (level, (offset, _)) in self.levels.iter().rev().zip(&table) {
            out.resize(*offset, 0);
            out.extend_from_slice(level);
        }
        out
    }

    /// Reads a cooked texture's header and level table; bad bytes are an error naming what is
    /// wrong. Needs only the bytes up to the end of the table.
    fn read_table(bytes: &[u8]) -> Result<(TextureHeader, LevelTable), CookedError> {
        let mut reader = Reader::new(bytes);
        reader.preamble(TEXTURE_MAGIC, "cooked texture", TEXTURE_FORMAT_VERSION)?;
        let source = reader.u64("the source's stamp")?;
        let code = reader.u32("the texture's format")?;
        let format = TextureFormat::from_code(code).ok_or_else(|| {
            invalid(
                "the texture's format",
                format!("unknown format code {code}"),
            )
        })?;
        let width = reader.u32("the texture's width")?;
        let height = reader.u32("the texture's height")?;
        let layers = reader.u32("the texture's layers")?;
        let level_count = reader.u32("the texture's level count")?;
        let sides = |reason: String| invalid("the texture's size", reason);
        if width == 0 || height == 0 || width > MAX_TEXTURE_SIDE || height > MAX_TEXTURE_SIDE {
            return Err(sides(format!(
                "{width} x {height} is not between 1 and {MAX_TEXTURE_SIDE} texels a side"
            )));
        }
        let block = format.block_size();
        if !width.is_multiple_of(block) || !height.is_multiple_of(block) {
            return Err(sides(format!(
                "{width} x {height}: the sides of a {} texture must be multiples of its \
                 {block} x {block} blocks",
                format.name()
            )));
        }
        if layers == 0 {
            return Err(invalid(
                "the texture's layers",
                "a texture has at least one",
            ));
        }
        let full = full_chain_length(width, height);
        if level_count == 0 || level_count as usize > full {
            return Err(invalid(
                "the texture's level count",
                format!("{level_count} levels, a {width} x {height} texture has 1 to {full}"),
            ));
        }
        let header = TextureHeader {
            format,
            width,
            height,
            layers,
            level_count,
            source,
        };
        let table_end = HEADER_BYTES + level_count as usize * 8;
        let mut table = Vec::with_capacity(level_count as usize);
        let mut previous_end = table_end;
        for stored in 0..level_count as usize {
            let level = level_count as usize - 1 - stored;
            let offset = reader.u32("the level table")? as usize;
            let length = reader.u32("the level table")? as usize;
            let expected = header.level_bytes(level);
            let what = "a level of the table";
            if length != expected {
                return Err(invalid(
                    what,
                    format!(
                        "level {level} has {length} bytes, a {} x {} level of {layers} layer(s) \
                         in {} needs {expected}",
                        header.level_size(level).0,
                        header.level_size(level).1,
                        format.name()
                    ),
                ));
            }
            if !offset.is_multiple_of(LEVEL_ALIGNMENT) || offset < previous_end {
                return Err(invalid(
                    what,
                    format!(
                        "level {level} starts at byte {offset}: not a multiple of \
                         {LEVEL_ALIGNMENT} after byte {previous_end}"
                    ),
                ));
            }
            previous_end = offset + length;
            table.push((offset, length));
        }
        Ok((header, table))
    }

    /// The header of a cooked texture, from its first bytes.
    pub fn read_header(bytes: &[u8]) -> Result<TextureHeader, CookedError> {
        Self::read_table(bytes).map(|(header, _)| header)
    }

    /// The `count` smallest levels of a cooked texture, smallest first, each holding all its
    /// layers: what a reader of a prefix of the file gets (the levels are stored smallest
    /// first, so `bytes` may end right after the last of them).
    pub fn read_smallest_levels(bytes: &[u8], count: usize) -> Result<Vec<Vec<u8>>, CookedError> {
        let (header, table) = Self::read_table(bytes)?;
        let count = count.min(header.level_count as usize);
        table[..count]
            .iter()
            .map(|&(offset, length)| {
                bytes
                    .get(offset..offset + length)
                    .map(<[u8]>::to_vec)
                    .ok_or(CookedError::Truncated {
                        what: "a level's data",
                        needed: offset + length,
                        available: bytes.len(),
                    })
            })
            .collect()
    }

    /// Reads a whole cooked texture; bad bytes are an error naming what is wrong.
    pub fn decode(bytes: &[u8]) -> Result<Self, CookedError> {
        let header = Self::read_header(bytes)?;
        let mut levels = Self::read_smallest_levels(bytes, header.level_count as usize)?;
        levels.reverse();
        Ok(Self {
            format: header.format,
            width: header.width,
            height: header.height,
            layers: header.layers,
            levels,
            source: header.source,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uniform(side: u32, format: TextureFormat, texel: [u8; 4]) -> TextureData {
        let rgba = texel.repeat((side * side) as usize);
        TextureData::from_rgba8(side, side, format, rgba).expect("valid")
    }

    #[test]
    fn formats_give_bytes_per_row_by_block() {
        for format in [TextureFormat::Rgba8Srgb, TextureFormat::Rgba8Linear] {
            assert_eq!(format.block_size(), 1);
            assert_eq!(format.bytes_per_block(), 4);
            // every mip level of a 256 x 128 texture
            let rows: Vec<(u32, u32)> = (0..9)
                .map(|level| {
                    let (width, height) = ((256_u32 >> level).max(1), (128_u32 >> level).max(1));
                    (format.bytes_per_row(width), format.rows(height))
                })
                .collect();
            assert_eq!(
                rows,
                [
                    (1024, 128),
                    (512, 64),
                    (256, 32),
                    (128, 16),
                    (64, 8),
                    (32, 4),
                    (16, 2),
                    (8, 1),
                    (4, 1)
                ]
            );
            assert_eq!(format.level_bytes(256, 128), 256 * 128 * 4);
        }
        assert!(TextureFormat::Rgba8Srgb.is_srgb());
        assert!(!TextureFormat::Rgba8Linear.is_srgb());
    }

    /// Milestone 10: BC7 keeps 4 x 4 texels in 16 bytes, a byte per texel; a level smaller
    /// than a block still takes a whole block.
    #[test]
    fn bc7_takes_a_byte_per_texel_in_whole_blocks() {
        let bc7 = TextureFormat::Bc7Srgb;
        assert!(bc7.is_srgb() && bc7.is_compressed());
        assert_eq!(bc7.level_bytes(256, 256), 256 * 256);
        assert_eq!(bc7.bytes_per_row(256), 64 * 16);
        assert_eq!(bc7.rows(256), 64);
        for side in [1, 2, 4] {
            assert_eq!(bc7.level_bytes(side, side), 16, "{side}");
            assert_eq!(bc7.physical_size(side, side), (4, 4), "{side}");
        }
        assert_eq!(bc7.physical_size(8, 2), (8, 4));
        assert_eq!(TextureFormat::Rgba8Srgb.physical_size(2, 1), (2, 1));
        for format in TextureFormat::ALL {
            assert_eq!(TextureFormat::from_code(format.code()), Some(format));
        }
        assert_eq!(TextureFormat::from_code(0), None);
    }

    #[test]
    fn mip_chain_halves_down_to_one_texel() {
        let texture = uniform(256, TextureFormat::Rgba8Srgb, [1, 2, 3, 4]);
        assert_eq!(texture.levels.len(), 9);
        for (level, bytes) in texture.levels.iter().enumerate() {
            let (width, height) = texture.level_size(level);
            assert_eq!(width, 256 >> level);
            assert_eq!(bytes.len(), (width * height * 4) as usize);
        }
        assert_eq!(texture.level_size(8), (1, 1));

        // a non-square texture keeps halving its long side once the short one is 1
        let wide =
            TextureData::from_rgba8(8, 2, TextureFormat::Rgba8Linear, vec![0; 64]).expect("valid");
        let sizes: Vec<_> = (0..wide.levels.len()).map(|l| wide.level_size(l)).collect();
        assert_eq!(sizes, [(8, 2), (4, 1), (2, 1), (1, 1)]);
        assert_eq!(full_chain_length(8, 2), 4);
    }

    #[test]
    fn uniform_texture_keeps_its_color_at_every_level() {
        for format in [TextureFormat::Rgba8Srgb, TextureFormat::Rgba8Linear] {
            let texel = [90, 130, 60, 200];
            let texture = uniform(64, format, texel);
            for level in &texture.levels {
                assert!(
                    level.as_chunks::<4>().0.iter().all(|&t| t == texel),
                    "{format:?}"
                );
            }
        }
    }

    fn checker(side: u32, format: TextureFormat) -> TextureData {
        let rgba = (0..side * side)
            .flat_map(|i| {
                let value = if (i % side + i / side).is_multiple_of(2) {
                    0
                } else {
                    255
                };
                [value, value, value, 255]
            })
            .collect();
        TextureData::from_rgba8(side, side, format, rgba).expect("valid")
    }

    /// Averaging sRGB black and white in linear space gives linear 0.5, which is sRGB 188;
    /// averaging the bytes would give 128, much too dark.
    #[test]
    fn srgb_checker_averages_in_linear_space() {
        let texture = checker(4, TextureFormat::Rgba8Srgb);
        assert!(
            texture.levels[1]
                .as_chunks::<4>()
                .0
                .iter()
                .all(|&t| t == [188, 188, 188, 255]),
            "{:?}",
            texture.levels[1]
        );
        assert_eq!(texture.levels[2], [188, 188, 188, 255]);
    }

    #[test]
    fn linear_texture_is_averaged_directly() {
        let texture = checker(4, TextureFormat::Rgba8Linear);
        // (0 + 255) / 2 = 127.5, rounded
        assert_eq!(texture.levels[2], [128, 128, 128, 255]);
    }

    #[test]
    fn srgb_table_matches_the_exact_decode() {
        for byte in 0..=255_u8 {
            let exact = srgb_to_linear_exact(f64::from(byte) / 255.0);
            assert!(
                (f64::from(srgb_byte_to_linear(byte)) - exact).abs() < 1e-7,
                "byte {byte}"
            );
            // and encoding a byte's linear value gives the byte back
            assert_eq!(linear_to_srgb_byte(srgb_byte_to_linear(byte)), byte);
        }
        assert_eq!(linear_to_srgb_byte(0.5), 188);
        assert_eq!(linear_to_srgb_byte(-1.0), 0);
        assert_eq!(linear_to_srgb_byte(2.0), 255);
    }

    /// The exact sRGB byte for a linear value (encode, then round).
    fn exact_srgb_byte(linear: f64) -> u8 {
        let encoded = if linear <= 0.0031308 {
            linear * 12.92
        } else {
            1.055 * linear.powf(1.0 / 2.4) - 0.055
        };
        (encoded * 255.0).round() as u8
    }

    /// A slow gradient stays within one step of the exact average at the last levels,
    /// because the chain is carried in f32 and not re-quantized per level.
    #[test]
    fn mip_chain_of_a_slow_gradient_stays_exact() {
        let side = 256_u32;
        let bytes_of = |x: u32| (60 + x / 4) as u8; // 60..=123, one step every 4 texels
        let rgba = (0..side * side)
            .flat_map(|i| {
                let value = bytes_of(i % side);
                [value, value, value, 255]
            })
            .collect();
        let texture =
            TextureData::from_rgba8(side, side, TextureFormat::Rgba8Srgb, rgba).expect("valid");

        for level in 4..texture.levels.len() {
            let (width, _) = texture.level_size(level);
            let footprint = side / width;
            for x in 0..width {
                let exact_linear = (x * footprint..(x + 1) * footprint)
                    .map(|column| srgb_to_linear_exact(f64::from(bytes_of(column)) / 255.0))
                    .sum::<f64>()
                    / f64::from(footprint);
                let expected = exact_srgb_byte(exact_linear);
                let found = texture.levels[level][(x * 4) as usize];
                assert!(
                    found.abs_diff(expected) <= 1,
                    "level {level}, texel {x}: {found}, exact {expected}"
                );
            }
        }
    }

    #[test]
    fn white_and_fallback_are_valid_srgb_textures() {
        let white = TextureData::white();
        assert_eq!(white.levels, [vec![255; 4]]);
        assert_eq!(white.format, TextureFormat::Rgba8Srgb);

        let fallback = TextureData::fallback();
        let level0 = &fallback.levels[0];
        let texel = |x: u32, y: u32| {
            let at = ((y * fallback.width + x) * 4) as usize;
            &level0[at..at + 4]
        };
        assert_eq!(texel(0, 0), [255, 0, 255, 255]);
        assert_eq!(texel(8, 0), [0, 0, 0, 255]);
        assert_eq!(texel(8, 8), [255, 0, 255, 255]);
        assert_eq!(fallback.levels.len(), 7);
    }

    #[test]
    fn fallback_can_take_any_power_of_two_size() {
        let fallback = TextureData::fallback_sized(256, 256).expect("valid");
        assert_eq!((fallback.width, fallback.height), (256, 256));
        assert_eq!(fallback.levels.len(), 9);
        // still 8 x 8 squares: the first square ends at 32 texels
        assert_eq!(fallback.levels[0][..4], [255, 0, 255, 255]);
        assert_eq!(fallback.levels[0][32 * 4..32 * 4 + 4], [0, 0, 0, 255]);
        assert!(TextureData::fallback_sized(100, 100).is_err());
    }

    /// A data texture of one level: any size, no mip chain, its bytes as given.
    #[test]
    fn single_level_texture_keeps_its_size_and_bytes() {
        let rgba: Vec<u8> = (0..257 * 257 * 4).map(|i| (i % 251) as u8).collect();
        let texture = TextureData::single_level(257, 257, TextureFormat::Rgba8Linear, rgba.clone())
            .expect("257 needs no power of two");
        assert_eq!(texture.levels, [rgba]);
        assert_eq!(texture.format, TextureFormat::Rgba8Linear);
        assert_eq!(
            TextureData::single_level(5000, 1, TextureFormat::Rgba8Linear, vec![0; 20_000]),
            Err(TextureError::TooLarge {
                width: 5000,
                height: 1
            })
        );
    }

    #[test]
    fn texture_errors_name_the_problem() {
        let error = TextureError::NotPowerOfTwo {
            width: 3,
            height: 2,
        };
        assert!(error.to_string().contains("powers of two"), "{error}");
        let error = TextureError::TooLarge {
            width: 8192,
            height: 64,
        };
        assert!(error.to_string().contains("4096"), "{error}");
    }

    /// The fallback as solid BC7 blocks: the right size, format and number of bytes, every
    /// level a whole number of blocks.
    #[test]
    fn the_solid_bc7_fallback_has_bc7_levels_of_whole_blocks() {
        let fallback = TextureData::fallback_sized(256, 256)
            .expect("valid")
            .to_solid_bc7();
        assert_eq!(fallback.format, TextureFormat::Bc7Srgb);
        assert_eq!(fallback.levels.len(), 9);
        for (level, bytes) in fallback.levels.iter().enumerate() {
            let (width, height) = fallback.level_size(level);
            assert_eq!(
                bytes.len(),
                TextureFormat::Bc7Srgb.level_bytes(width, height)
            );
        }
        // a magenta square's block and a black one's
        assert_eq!(
            fallback.levels[0][..16],
            solid_bc7_block([255, 0, 255, 255])
        );
        assert_eq!(
            fallback.levels[0][8 * 16..9 * 16],
            solid_bc7_block([0, 0, 0, 255])
        );
        assert_eq!(fallback.bytes(), 87_408);
    }

    fn sample() -> CookedTexture {
        // a 16 x 8 array of 2 layers, levels 16x8, 8x4, 4x2, 2x1, 1x1, its bytes counting up
        let header = TextureHeader {
            format: TextureFormat::Rgba8Srgb,
            width: 16,
            height: 8,
            layers: 2,
            level_count: 5,
            source: 0xABCD,
        };
        let levels = (0..5)
            .map(|level| {
                (0..header.level_bytes(level))
                    .map(|byte| (byte * 7 + level * 13) as u8)
                    .collect()
            })
            .collect();
        CookedTexture {
            format: header.format,
            width: header.width,
            height: header.height,
            layers: header.layers,
            levels,
            source: header.source,
        }
    }

    /// `[check: cooked texture format tests]`: a 2D texture and an array round-trip, in every
    /// format; the levels are stored smallest first, each aligned, the level table matching.
    #[test]
    fn textures_and_arrays_round_trip_smallest_level_first() {
        let array = sample();
        let bytes = array.encode();
        assert_eq!(&bytes[..8], TEXTURE_MAGIC);
        assert_eq!(bytes[8..12], TEXTURE_FORMAT_VERSION.to_le_bytes());
        assert_eq!(bytes[12..20], 0xABCD_u64.to_le_bytes());
        assert_eq!(CookedTexture::decode(&bytes), Ok(array.clone()));
        // the table: smallest first, aligned, each level's bytes where it says
        let (header, table) = CookedTexture::read_table(&bytes).expect("valid");
        assert_eq!(header, array.header());
        assert_eq!(table.len(), 5);
        for (stored, &(offset, length)) in table.iter().enumerate() {
            assert_eq!(offset % LEVEL_ALIGNMENT, 0);
            assert_eq!(&bytes[offset..offset + length], array.levels[4 - stored]);
        }
        assert!(table.windows(2).all(|pair| pair[0].0 < pair[1].0));
        // each level holds the layers one after the other
        let second = array.layer(1);
        assert_eq!(second.levels[0], array.levels[0][16 * 8 * 4..]);
        assert_eq!(second.level_size(1), (8, 4));

        for format in TextureFormat::ALL {
            let side = 8;
            let texture = TextureData {
                width: side,
                height: side,
                format,
                levels: (0..full_chain_length(side, side))
                    .map(|level| {
                        let size = (side >> level).max(1);
                        vec![level as u8; format.level_bytes(size, size)]
                    })
                    .collect(),
            };
            let cooked = CookedTexture::from_texture(&texture, 1);
            let decoded = CookedTexture::decode(&cooked.encode()).expect("decodes");
            assert_eq!(decoded.layer(0), texture, "{format:?}");
        }
    }

    /// A prefix of the file gives the smallest levels of every layer.
    #[test]
    fn a_prefix_of_the_file_gives_the_smallest_levels() {
        let array = sample();
        let bytes = array.encode();
        let (_, table) = CookedTexture::read_table(&bytes).expect("valid");
        let (offset, length) = table[2];
        let prefix = &bytes[..offset + length];
        let smallest = CookedTexture::read_smallest_levels(prefix, 3).expect("the prefix reads");
        assert_eq!(
            smallest,
            [
                array.levels[4].clone(),
                array.levels[3].clone(),
                array.levels[2].clone()
            ]
        );
        // the 2 x 1 level: both layers
        assert_eq!(smallest[1].len(), 2 * 2 * 4);
        let more = CookedTexture::read_smallest_levels(prefix, 4).expect_err("not in the prefix");
        assert!(more.to_string().contains("truncated"), "{more}");
    }

    /// `[check: cooked texture format tests]`: bad bytes are refused with errors naming what
    /// is wrong.
    #[test]
    fn bad_texture_bytes_are_refused_with_descriptive_errors() {
        let good = sample().encode();
        let refused = |bytes: &[u8], text: &str| {
            let message = CookedTexture::decode(bytes).expect_err(text).to_string();
            assert!(message.contains(text), "{message} should mention {text:?}");
        };
        let with = |at: usize, value: u32| {
            let mut bytes = good.clone();
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
            bytes
        };
        refused(b"ROLMATL\0\x01\x00\x00\x00", "not a cooked texture");
        refused(&with(8, 2), "version 2");
        refused(&good[..30], "truncated");
        refused(&good[..good.len() - 3], "truncated");
        refused(&with(20, 99), "unknown format code 99");
        refused(&with(24, 0), "between 1 and 4096");
        refused(&with(24, 8192), "between 1 and 4096");
        refused(&with(32, 0), "at least one");
        refused(&with(36, 0), "a 16 x 8 texture has 1 to 5");
        refused(&with(36, 6), "a 16 x 8 texture has 1 to 5");
        // the first entry of the table (the 1 x 1 level): a wrong length, a bad offset
        refused(&with(HEADER_BYTES + 4, 5), "level 4 has 5 bytes");
        refused(&with(HEADER_BYTES, 81), "not a multiple of 16");
        // a BC7 texture's sides must be multiples of its blocks
        let mut bc7 = with(20, TextureFormat::Bc7Srgb.code());
        bc7[24..28].copy_from_slice(&6_u32.to_le_bytes());
        refused(&bc7, "multiples of its 4 x 4 blocks");
    }
}
