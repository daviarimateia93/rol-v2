//! Textures on the CPU: decoding PNG files, turning an image into a texture and
//! building its mipmaps. Plain data, testable without a GPU; only the upload
//! (`render::gpu_texture`) uses wgpu. Nothing here names wgpu, so this file can move
//! as it is to the loader thread (milestone 7) or the asset cooker (milestone 9).
//!
//! - A **texel** is one pixel of a texture. `TextureData` holds the texels of every
//!   **mip level**: level 0 is the image, each next level is half as wide and half as
//!   tall, down to 1 x 1. The GPU reads the level whose texels are about the size of
//!   a screen pixel, so a distant surface shows the average of its texels instead of
//!   a random one of them (which shimmers when the camera moves: aliasing).
//! - **sRGB**: images store colors sRGB-encoded (more of the 256 steps spent on dark
//!   tones, where the eye is more sensitive). Lighting must happen on linear values,
//!   so color textures are uploaded in an sRGB format and the GPU decodes each texel
//!   when sampling. Averaging for mipmaps must also happen in linear space: the
//!   average of sRGB black (0) and white (255) is linear 0.5, which is sRGB 188, not 128.
//! - Decoding PNG at run time is temporary: after milestone 9 the client reads
//!   textures cooked offline, and this code serves the cooker, the tests and development.

use std::fmt;
use std::io::{Cursor, ErrorKind};
use std::sync::LazyLock;

/// The largest texture side accepted, checked from the PNG header before anything
/// is allocated. The decoder's own memory limit does not cover the RGBA expansion
/// and the mip chain built afterwards.
pub const MAX_TEXTURE_SIDE: u32 = 4096;

/// The 8 bytes every PNG file starts with.
const PNG_SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

/// How a texture's texels are stored, and so which GPU format it is uploaded as.
/// GPU-compressed formats (BC, with 4 x 4 texel blocks) arrive with the cooker in
/// milestone 9; the upload already works in blocks, so they fit without rewriting it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureFormat {
    /// RGBA, 8 bits per channel, colors sRGB-encoded: decoded to linear by the GPU
    /// when sampled. For colors (base color textures).
    Rgba8Srgb,
    /// RGBA, 8 bits per channel, used as they are: for data that is not a color, such
    /// as the terrain's splat map (blending weights), later normal maps and masks.
    /// Decoding it as sRGB would bend the weights.
    Rgba8Linear,
    /// One 32-bit float per texel: the terrain's heights in meters (milestone 8, D13 (b)),
    /// the very values the ground queries read. Not filterable without an optional
    /// feature; the vertex shader reads texels exactly (`textureLoad`), so it needs none.
    R32Float,
    /// Two signed 8-bit channels per texel, read as -1 to 1 (`c / 127`): the horizontal
    /// components of the terrain's normals (milestone 8, D7 (b)); the up component is
    /// rebuilt from them, so a normal takes two bytes.
    Rg8Snorm,
}

impl TextureFormat {
    /// Texels per side of one block: the unit the format stores (1 for plain
    /// formats, 4 for the BC formats).
    pub fn block_size(self) -> u32 {
        match self {
            Self::Rgba8Srgb | Self::Rgba8Linear | Self::R32Float | Self::Rg8Snorm => 1,
        }
    }

    /// Bytes of one block.
    pub fn bytes_per_block(self) -> u32 {
        match self {
            Self::Rgba8Srgb | Self::Rgba8Linear | Self::R32Float => 4,
            Self::Rg8Snorm => 2,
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

    pub fn is_srgb(self) -> bool {
        match self {
            Self::Rgba8Srgb => true,
            Self::Rgba8Linear | Self::R32Float | Self::Rg8Snorm => false,
        }
    }
}

/// A texture on the CPU with its whole mip chain, ready to upload: the texture's
/// counterpart of `MeshData`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextureData {
    pub width: u32,
    pub height: u32,
    pub format: TextureFormat,
    /// The bytes of every mip level, level 0 (full size) first, rows top to bottom.
    pub levels: Vec<Vec<u8>>,
}

/// Why an image could not become a texture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextureError {
    Empty,
    NotPng,
    Truncated,
    /// The PNG data is damaged; the decoder's message.
    Invalid(String),
    Unsupported(String),
    TooLarge {
        width: u32,
        height: u32,
    },
    NotPowerOfTwo {
        width: u32,
        height: u32,
    },
}

impl fmt::Display for TextureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "the file is empty"),
            Self::NotPng => write!(f, "not a PNG file (wrong signature)"),
            Self::Truncated => write!(f, "the PNG data ends too early (truncated file)"),
            Self::Invalid(reason) => write!(f, "invalid PNG data: {reason}"),
            Self::Unsupported(what) => write!(f, "unsupported PNG: {what}"),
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

/// The channels of a decoded image, as the file has them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channels {
    Gray,
    GrayAlpha,
    Rgb,
    Rgba,
}

impl Channels {
    pub fn count(self) -> usize {
        match self {
            Self::Gray => 1,
            Self::GrayAlpha => 2,
            Self::Rgb => 3,
            Self::Rgba => 4,
        }
    }
}

/// The samples of a decoded image, row by row, with the file's bit depth (a 16-bit
/// gray heightmap keeps its 16 bits).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Samples {
    Eight(Vec<u8>),
    Sixteen(Vec<u16>),
}

/// A decoded PNG, before it becomes a texture. Palette images and gray images of
/// fewer than 8 bits are already expanded to 8-bit samples.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub channels: Channels,
    pub samples: Samples,
}

fn png_error(error: png::DecodingError) -> TextureError {
    match error {
        png::DecodingError::IoError(error) if error.kind() == ErrorKind::UnexpectedEof => {
            TextureError::Truncated
        }
        other => TextureError::Invalid(other.to_string()),
    }
}

/// Decodes a PNG file of any color type, 8 or 16 bits per sample. The image's size
/// is read from its header and checked against [`MAX_TEXTURE_SIDE`] before the
/// pixels are decoded.
pub fn decode_png(bytes: &[u8]) -> Result<DecodedImage, TextureError> {
    if bytes.is_empty() {
        return Err(TextureError::Empty);
    }
    if !bytes.starts_with(&PNG_SIGNATURE) {
        return Err(if PNG_SIGNATURE.starts_with(bytes) {
            TextureError::Truncated
        } else {
            TextureError::NotPng
        });
    }

    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    // palette -> RGB(A), gray below 8 bits -> 8 bits, transparency chunk -> alpha;
    // 16-bit samples stay 16-bit
    decoder.set_transformations(png::Transformations::EXPAND);
    let header = decoder.read_header_info().map_err(png_error)?;
    let (width, height) = (header.width, header.height);
    if width > MAX_TEXTURE_SIDE || height > MAX_TEXTURE_SIDE {
        return Err(TextureError::TooLarge { width, height });
    }

    let mut reader = decoder.read_info().map_err(png_error)?;
    let size = reader
        .output_buffer_size()
        .ok_or(TextureError::TooLarge { width, height })?;
    let mut buffer = vec![0; size];
    let frame = reader.next_frame(&mut buffer).map_err(png_error)?;
    buffer.truncate(frame.buffer_size());

    let channels = match frame.color_type {
        png::ColorType::Grayscale => Channels::Gray,
        png::ColorType::GrayscaleAlpha => Channels::GrayAlpha,
        png::ColorType::Rgb => Channels::Rgb,
        png::ColorType::Rgba => Channels::Rgba,
        png::ColorType::Indexed => {
            return Err(TextureError::Unsupported("palette left unexpanded".into()));
        }
    };
    let samples = match frame.bit_depth {
        png::BitDepth::Eight => Samples::Eight(buffer),
        // PNG stores 16-bit samples big-endian
        png::BitDepth::Sixteen => Samples::Sixteen(
            buffer
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&bytes| u16::from_be_bytes(bytes))
                .collect(),
        ),
        depth => {
            return Err(TextureError::Unsupported(format!(
                "{} bits per sample after expansion",
                depth as u8
            )));
        }
    };
    Ok(DecodedImage {
        width,
        height,
        channels,
        samples,
    })
}

/// A 16-bit sample rounded to the nearest 8-bit one.
fn sample_to_8_bits(sample: u16) -> u8 {
    ((u32::from(sample) * 255 + 32767) / 65535) as u8
}

impl DecodedImage {
    /// The image as RGBA, 8 bits per channel: gray is copied to red, green and
    /// blue, and a missing alpha is opaque.
    pub fn to_rgba8(&self) -> Vec<u8> {
        let samples: Vec<u8> = match &self.samples {
            Samples::Eight(samples) => samples.clone(),
            Samples::Sixteen(samples) => samples.iter().map(|&s| sample_to_8_bits(s)).collect(),
        };
        let mut rgba = Vec::with_capacity(self.width as usize * self.height as usize * 4);
        for pixel in samples.chunks_exact(self.channels.count()) {
            rgba.extend_from_slice(&match *pixel {
                [gray] => [gray, gray, gray, 255],
                [gray, alpha] => [gray, gray, gray, alpha],
                [r, g, b] => [r, g, b, 255],
                [r, g, b, a] => [r, g, b, a],
                _ => unreachable!("chunks of 1 to 4 samples"),
            });
        }
        rgba
    }
}

/// Decodes a PNG into a color texture (sRGB) with its mipmaps.
pub fn load_color_texture(bytes: &[u8]) -> Result<TextureData, TextureError> {
    TextureData::from_image(&decode_png(bytes)?, TextureFormat::Rgba8Srgb)
}

impl TextureData {
    /// A texture from a decoded image, in `format` (an 8-bit RGBA format).
    pub fn from_image(image: &DecodedImage, format: TextureFormat) -> Result<Self, TextureError> {
        Self::from_rgba8(image.width, image.height, format, image.to_rgba8())
    }

    /// A texture from RGBA 8-bit texels (top row first), with its mip chain built.
    /// Sides must be powers of two, so halving them is always exact.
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

    /// A texture of one level only, any size up to [`MAX_TEXTURE_SIDE`]: for data
    /// textures read where their texels are about pixel-sized or larger, which need
    /// neither mipmaps nor power-of-two sides (the terrain's splat map, 257 x 257: one
    /// texel per height sample).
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

    /// A linear RGBA data texture of any size with its mip chain (milestone 8, D3 (a)):
    /// each level half the one above, rounded down (257, 128, 64 ... 1, as the GPU sizes
    /// them), each texel the average of the 2 x 2 texels above it. On an odd side the last
    /// texel is left out of the next level, so a level's texel centers drift from the
    /// samples by up to half of its texel: accepted for the terrain's splat maps, whose
    /// smaller levels are only seen from far away.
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

    /// A texture from levels built by their own rule (the terrain's normal maps): every
    /// level from `width` x `height` down to 1 x 1, each half the one above rounded down.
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
            width.max(height).ilog2() as usize + 1,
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

    /// One white texel: what a material without a texture samples, so its tint is
    /// its color.
    pub fn white() -> Self {
        Self::from_rgba8(1, 1, TextureFormat::Rgba8Srgb, vec![255; 4])
            .expect("1 x 1 is a valid texture size")
    }

    /// A magenta and black checkerboard, used instead of a texture that failed to
    /// load: the problem shows on screen and the client keeps running.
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
}

/// The exact sRGB decode (the standard's transfer function), in f64.
fn srgb_to_linear_exact(encoded: f64) -> f64 {
    if encoded <= 0.04045 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    }
}

/// Linear value of every sRGB byte. A table, because a `powf` per channel is slow
/// in our own code's builds (`opt-level = 1`).
static SRGB_TO_LINEAR: LazyLock<[f32; 256]> =
    LazyLock::new(|| std::array::from_fn(|byte| srgb_to_linear_exact(byte as f64 / 255.0) as f32));

/// The linear values halfway (in sRGB) between consecutive bytes: the byte nearest
/// to a linear value is the number of thresholds below it. Exactly the rounding of
/// the sRGB encode, without a `powf`.
static SRGB_THRESHOLDS: LazyLock<[f32; 255]> = LazyLock::new(|| {
    std::array::from_fn(|byte| srgb_to_linear_exact((byte as f64 + 0.5) / 255.0) as f32)
});

fn srgb_byte_to_linear(byte: u8) -> f32 {
    SRGB_TO_LINEAR[byte as usize]
}

fn linear_to_srgb_byte(linear: f32) -> u8 {
    SRGB_THRESHOLDS.partition_point(|&threshold| threshold < linear) as u8
}

fn unorm_to_byte(value: f32) -> u8 {
    (value * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Every mip level from `level0` down to 1 x 1, each texel the average of the 2 x 2
/// texels above it (a box filter). Colors of an sRGB texture are averaged in linear
/// space; alpha is always linear. The chain is carried in f32 from level to level
/// and only quantized to bytes when each level is written: re-quantizing at every
/// level would add up rounding errors.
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

/// PNG encoding, for tests and the generated textures (`app::generated_textures`).
#[cfg(test)]
pub fn encode_png(
    width: u32,
    height: u32,
    color: png::ColorType,
    depth: png::BitDepth,
    data: &[u8],
    palette: Option<&[u8]>,
) -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(color);
        encoder.set_depth(depth);
        if let Some(palette) = palette {
            encoder.set_palette(palette.to_vec());
        }
        let mut writer = encoder.write_header().expect("PNG header");
        writer.write_image_data(data).expect("PNG data");
        writer.finish().expect("PNG end");
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use png::{BitDepth, ColorType};

    fn decode_rgba8(bytes: &[u8]) -> Vec<u8> {
        decode_png(bytes).expect("decodes").to_rgba8()
    }

    #[test]
    fn rgba_png_decodes_to_its_pixels() {
        let pixels = [255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 0, 10, 20, 30, 40];
        let png = encode_png(2, 2, ColorType::Rgba, BitDepth::Eight, &pixels, None);
        let image = decode_png(&png).expect("decodes");
        assert_eq!((image.width, image.height), (2, 2));
        assert_eq!(image.channels, Channels::Rgba);
        assert_eq!(image.to_rgba8(), pixels);
    }

    #[test]
    fn rgb_png_becomes_opaque_rgba() {
        let png = encode_png(
            2,
            1,
            ColorType::Rgb,
            BitDepth::Eight,
            &[1, 2, 3, 4, 5, 6],
            None,
        );
        assert_eq!(decode_rgba8(&png), [1, 2, 3, 255, 4, 5, 6, 255]);
    }

    #[test]
    fn gray_png_copies_gray_to_every_color_channel() {
        let png = encode_png(2, 1, ColorType::Grayscale, BitDepth::Eight, &[7, 200], None);
        assert_eq!(decode_rgba8(&png), [7, 7, 7, 255, 200, 200, 200, 255]);
    }

    #[test]
    fn gray_alpha_png_keeps_its_alpha() {
        let png = encode_png(
            1,
            2,
            ColorType::GrayscaleAlpha,
            BitDepth::Eight,
            &[50, 60, 70, 80],
            None,
        );
        assert_eq!(decode_rgba8(&png), [50, 50, 50, 60, 70, 70, 70, 80]);
    }

    #[test]
    fn palette_png_expands_to_its_colors() {
        let palette = [255, 0, 0, 0, 0, 255];
        let png = encode_png(
            2,
            2,
            ColorType::Indexed,
            BitDepth::Eight,
            &[0, 1, 1, 0],
            Some(&palette),
        );
        assert_eq!(
            decode_rgba8(&png),
            [
                255, 0, 0, 255, 0, 0, 255, 255, //
                0, 0, 255, 255, 255, 0, 0, 255
            ]
        );
    }

    #[test]
    fn sixteen_bit_png_keeps_16_bits_and_rounds_to_8() {
        // a 16-bit gray image, as a terrain tool exports a heightmap (big-endian)
        let samples: [u16; 2] = [0x1234, 0xFFFF];
        let data: Vec<u8> = samples.iter().flat_map(|s| s.to_be_bytes()).collect();
        let png = encode_png(2, 1, ColorType::Grayscale, BitDepth::Sixteen, &data, None);
        let image = decode_png(&png).expect("decodes");
        assert_eq!(image.samples, Samples::Sixteen(samples.to_vec()));
        // 0x1234 = 4660 -> 4660 * 255 / 65535 = 18.13 -> 18
        assert_eq!(image.to_rgba8(), [18, 18, 18, 255, 255, 255, 255, 255]);

        let rgba16: Vec<u8> = [0_u16, 0x8000, 0xFFFF, 0x7FFF]
            .iter()
            .flat_map(|s| s.to_be_bytes())
            .collect();
        let png = encode_png(1, 1, ColorType::Rgba, BitDepth::Sixteen, &rgba16, None);
        assert_eq!(decode_rgba8(&png), [0, 128, 255, 127]);
    }

    #[test]
    fn decoded_image_becomes_a_color_texture() {
        let png = encode_png(
            1,
            2,
            ColorType::Rgb,
            BitDepth::Eight,
            &[9, 8, 7, 6, 5, 4],
            None,
        );
        let texture = load_color_texture(&png).expect("valid");
        assert_eq!(texture.format, TextureFormat::Rgba8Srgb);
        assert_eq!((texture.width, texture.height), (1, 2));
        assert_eq!(texture.levels[0], [9, 8, 7, 255, 6, 5, 4, 255]);
        assert_eq!(texture.levels.len(), 2);
    }

    #[test]
    fn bad_data_gives_errors_that_name_the_problem() {
        let valid = encode_png(2, 2, ColorType::Rgb, BitDepth::Eight, &[0; 12], None);
        let cases: [(&[u8], TextureError); 4] = [
            (&[], TextureError::Empty),
            (b"GIF89a, not a png", TextureError::NotPng),
            (&valid[..5], TextureError::Truncated),
            (&valid[..valid.len() / 2], TextureError::Truncated),
        ];
        for (bytes, expected) in cases {
            assert_eq!(decode_png(bytes), Err(expected), "{} bytes", bytes.len());
        }
        // a damaged byte inside a chunk fails its checksum
        let mut damaged = valid.clone();
        damaged[20] ^= 0xFF;
        let error = decode_png(&damaged).expect_err("damaged");
        assert!(matches!(error, TextureError::Invalid(_)), "{error:?}");

        let messages = [
            TextureError::Empty.to_string(),
            TextureError::NotPng.to_string(),
            TextureError::Truncated.to_string(),
        ];
        assert!(messages[0].contains("empty"));
        assert!(messages[1].contains("not a PNG"));
        assert!(messages[2].contains("truncated"));
    }

    #[test]
    fn sides_must_be_powers_of_two() {
        let png = encode_png(3, 2, ColorType::Rgb, BitDepth::Eight, &[0; 18], None);
        let error = load_color_texture(&png).expect_err("3 is not a power of two");
        assert_eq!(
            error,
            TextureError::NotPowerOfTwo {
                width: 3,
                height: 2
            }
        );
        assert!(error.to_string().contains("powers of two"), "{error}");
    }

    /// The CRC-32 of PNG chunks, to build a header by hand.
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = !0_u32;
        for &byte in bytes {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    /// A file that is only a PNG header declaring a huge image, with no pixel data:
    /// refused from the header alone, before decoding (or allocating) anything.
    #[test]
    fn huge_image_is_refused_from_its_header() {
        let mut ihdr = b"IHDR".to_vec();
        ihdr.extend_from_slice(&8192_u32.to_be_bytes());
        ihdr.extend_from_slice(&64_u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8 bits, RGBA, no interlace
        let mut png = PNG_SIGNATURE.to_vec();
        png.extend_from_slice(&13_u32.to_be_bytes());
        png.extend_from_slice(&ihdr);
        png.extend_from_slice(&crc32(&ihdr).to_be_bytes());

        let error = decode_png(&png).expect_err("too large");
        assert_eq!(
            error,
            TextureError::TooLarge {
                width: 8192,
                height: 64
            }
        );
        assert!(error.to_string().contains("4096"), "{error}");
        // the hand-made header is valid: the same file 64 wide fails only later,
        // because it has no pixel data
        let mut small = png.clone();
        small[16..20].copy_from_slice(&64_u32.to_be_bytes());
        let crc_at = 8 + 4 + 4 + 13;
        let crc = crc32(&small[12..crc_at]);
        small[crc_at..crc_at + 4].copy_from_slice(&crc.to_be_bytes());
        assert_eq!(decode_png(&small), Err(TextureError::Truncated));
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

    fn uniform(side: u32, format: TextureFormat, texel: [u8; 4]) -> TextureData {
        let rgba = texel.repeat((side * side) as usize);
        TextureData::from_rgba8(side, side, format, rgba).expect("valid")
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

    /// Averaging sRGB black and white in linear space gives linear 0.5, which is
    /// sRGB 188; averaging the bytes would give 128, much too dark.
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

    /// A slow gradient stays within one step of the exact average at the last
    /// levels, because the chain is carried in f32 and not re-quantized per level.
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
}
