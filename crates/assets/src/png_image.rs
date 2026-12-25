//! PNG files, read and written by the cooker (milestone 4's decoder, moved here from the
//! client by milestone 10: the client reads cooked textures and no longer decodes PNG, so
//! `png` left it). Decoding any color type at 8 or 16 bits, turning an image into a color
//! texture with its mipmaps, and writing PNG for the generated textures and the tests.

use std::fmt;
use std::io::{Cursor, ErrorKind};

use rol_cooked::texture::{MAX_TEXTURE_SIDE, TextureData, TextureError, TextureFormat};

/// The 8 bytes every PNG file starts with.
const PNG_SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

/// Why a file could not become an image, or the image a texture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageError {
    Empty,
    NotPng,
    Truncated,
    /// The PNG data is damaged; the decoder's message.
    Invalid(String),
    Unsupported(String),
    /// The image cannot be a texture (its size).
    Texture(TextureError),
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "the file is empty"),
            Self::NotPng => write!(f, "not a PNG file (wrong signature)"),
            Self::Truncated => write!(f, "the PNG data ends too early (truncated file)"),
            Self::Invalid(reason) => write!(f, "invalid PNG data: {reason}"),
            Self::Unsupported(what) => write!(f, "unsupported PNG: {what}"),
            Self::Texture(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for ImageError {}

impl From<TextureError> for ImageError {
    fn from(error: TextureError) -> Self {
        Self::Texture(error)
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

/// The samples of a decoded image, row by row, with the file's bit depth (a 16-bit gray
/// image keeps its 16 bits).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Samples {
    Eight(Vec<u8>),
    Sixteen(Vec<u16>),
}

/// A decoded PNG, before it becomes a texture. Palette images and gray images of fewer than 8
/// bits are already expanded to 8-bit samples.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub channels: Channels,
    pub samples: Samples,
}

fn png_error(error: png::DecodingError) -> ImageError {
    match error {
        png::DecodingError::IoError(error) if error.kind() == ErrorKind::UnexpectedEof => {
            ImageError::Truncated
        }
        other => ImageError::Invalid(other.to_string()),
    }
}

/// Decodes a PNG file of any color type, 8 or 16 bits per sample. The image's size is read
/// from its header and checked against [`MAX_TEXTURE_SIDE`] before the pixels are decoded.
pub fn decode_png(bytes: &[u8]) -> Result<DecodedImage, ImageError> {
    if bytes.is_empty() {
        return Err(ImageError::Empty);
    }
    if !bytes.starts_with(&PNG_SIGNATURE) {
        return Err(if PNG_SIGNATURE.starts_with(bytes) {
            ImageError::Truncated
        } else {
            ImageError::NotPng
        });
    }

    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    // palette -> RGB(A), gray below 8 bits -> 8 bits, transparency chunk -> alpha; 16-bit
    // samples stay 16-bit
    decoder.set_transformations(png::Transformations::EXPAND);
    let header = decoder.read_header_info().map_err(png_error)?;
    let (width, height) = (header.width, header.height);
    if width > MAX_TEXTURE_SIDE || height > MAX_TEXTURE_SIDE {
        return Err(TextureError::TooLarge { width, height }.into());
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
            return Err(ImageError::Unsupported("palette left unexpanded".into()));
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
            return Err(ImageError::Unsupported(format!(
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
    /// The image as RGBA, 8 bits per channel: gray is copied to red, green and blue, and a
    /// missing alpha is opaque.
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

    /// The image as a texture in `format` (an 8-bit RGBA format), with its mipmaps.
    pub fn to_texture(&self, format: TextureFormat) -> Result<TextureData, TextureError> {
        TextureData::from_rgba8(self.width, self.height, format, self.to_rgba8())
    }
}

/// Decodes a PNG into a color texture (RGBA8, sRGB) with its mipmaps.
pub fn color_texture_from_png(bytes: &[u8]) -> Result<TextureData, ImageError> {
    Ok(decode_png(bytes)?.to_texture(TextureFormat::Rgba8Srgb)?)
}

/// Encodes a PNG: the generated textures and the tests.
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

/// Encodes 8-bit RGBA texels as a PNG.
pub fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    encode_png(
        width,
        height,
        png::ColorType::Rgba,
        png::BitDepth::Eight,
        rgba,
        None,
    )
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
        let png = encode_rgba_png(2, 2, &pixels);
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
        let texture = color_texture_from_png(&png).expect("valid");
        assert_eq!(texture.format, TextureFormat::Rgba8Srgb);
        assert_eq!((texture.width, texture.height), (1, 2));
        assert_eq!(texture.levels[0], [9, 8, 7, 255, 6, 5, 4, 255]);
        assert_eq!(texture.levels.len(), 2);
    }

    #[test]
    fn bad_data_gives_errors_that_name_the_problem() {
        let valid = encode_png(2, 2, ColorType::Rgb, BitDepth::Eight, &[0; 12], None);
        let cases: [(&[u8], ImageError); 4] = [
            (&[], ImageError::Empty),
            (b"GIF89a, not a png", ImageError::NotPng),
            (&valid[..5], ImageError::Truncated),
            (&valid[..valid.len() / 2], ImageError::Truncated),
        ];
        for (bytes, expected) in cases {
            assert_eq!(decode_png(bytes), Err(expected), "{} bytes", bytes.len());
        }
        // a damaged byte inside a chunk fails its checksum
        let mut damaged = valid.clone();
        damaged[20] ^= 0xFF;
        let error = decode_png(&damaged).expect_err("damaged");
        assert!(matches!(error, ImageError::Invalid(_)), "{error:?}");

        let messages = [
            ImageError::Empty.to_string(),
            ImageError::NotPng.to_string(),
            ImageError::Truncated.to_string(),
        ];
        assert!(messages[0].contains("empty"));
        assert!(messages[1].contains("not a PNG"));
        assert!(messages[2].contains("truncated"));
    }

    #[test]
    fn sides_must_be_powers_of_two() {
        let png = encode_png(3, 2, ColorType::Rgb, BitDepth::Eight, &[0; 18], None);
        let error = color_texture_from_png(&png).expect_err("3 is not a power of two");
        assert_eq!(
            error,
            ImageError::Texture(TextureError::NotPowerOfTwo {
                width: 3,
                height: 2
            })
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

    /// A file that is only a PNG header declaring a huge image, with no pixel data: refused
    /// from the header alone, before decoding (or allocating) anything.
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
            ImageError::Texture(TextureError::TooLarge {
                width: 8192,
                height: 64
            })
        );
        assert!(error.to_string().contains("4096"), "{error}");
        // the hand-made header is valid: the same file 64 wide fails only later, because it
        // has no pixel data
        let mut small = png.clone();
        small[16..20].copy_from_slice(&64_u32.to_be_bytes());
        let crc_at = 8 + 4 + 4 + 13;
        let crc = crc32(&small[12..crc_at]);
        small[crc_at..crc_at + 4].copy_from_slice(&crc.to_be_bytes());
        assert_eq!(decode_png(&small), Err(ImageError::Truncated));
    }
}
