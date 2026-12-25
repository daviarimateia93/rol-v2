//! Cooking textures (milestone 10, scope item 2, D3 (a), D17 (c)): every PNG under
//! `assets/textures/` is a **color** texture (sRGB; every texture is a color today, and a data
//! texture would come with a material saying so), cooked to
//! `target/cooked/textures/<name>.texture` (`rol_cooked::keys::cooked_texture_key`):
//!
//! 1. decoded, its sides checked (powers of two and multiples of 4, the BC7 block);
//! 2. its mipmaps built in linear space (milestone 4's builder, `rol_cooked::texture`);
//! 3. every level **block-compressed to BC7** by `block_compression` (a port of Intel's ISPC
//!    texture compressor, pure Rust, on the CPU), with an opaque preset; the levels smaller
//!    than a block (2 x 2, 1 x 1) are padded into one block first by repeating their edge
//!    texels, since the encoder takes whole blocks only;
//! 4. written as a cooked texture (`rol_cooked::texture::CookedTexture`).
//!
//! Only what is stale is cooked again: every file is stamped with a stable hash of the
//! texture cooker's version and the source's bytes. The encoder uses no threads and only
//! `+ - * /` and square roots, so the same source gives the same bytes on a machine (cooked
//! data is a cache, milestone 7, D2 (b)).

use std::path::Path;

use block_compression::{BC7Settings, CompressionVariant, decode, encode};
use rol_cooked::keys::{TEXTURES, cooked_texture_key, resolve};
use rol_cooked::texture::{CookedTexture, TextureData, TextureFormat};

use super::cook::{CookError, write_atomically};
use super::png_image::{ImageError, decode_png};
use super::stable_hash::StableHasher;

/// The texture cooker's version: part of every cooked texture's stamp. Raise it whenever what
/// it writes for the same source changes.
pub const TEXTURE_COOKER_VERSION: u32 = 1;

/// The BC7 preset for opaque textures (D3 (a): fixed by measuring the cooking time; see
/// `docs/PLAN.md`).
fn opaque_settings() -> BC7Settings {
    BC7Settings::opaque_basic()
}

/// Where a cooked texture's stamp is: after the magic (8 bytes) and the version (4).
const TEXTURE_STAMP_OFFSET: usize = 12;

/// The stamp of a texture cooked from `source`.
pub fn texture_stamp(source: &[u8]) -> u64 {
    StableHasher::new()
        .text("rol-v2 texture")
        .u32(TEXTURE_COOKER_VERSION)
        .bytes(source)
        .finish()
}

/// `rgba` (`width` x `height` texels, RGBA8) padded to its physical size in BC blocks: the
/// edge texels repeated.
fn padded(rgba: &[u8], width: u32, height: u32) -> (Vec<u8>, u32, u32) {
    let (padded_width, padded_height) = TextureFormat::Bc7Srgb.physical_size(width, height);
    if (padded_width, padded_height) == (width, height) {
        return (rgba.to_vec(), width, height);
    }
    let mut out = Vec::with_capacity((padded_width * padded_height * 4) as usize);
    for y in 0..padded_height {
        for x in 0..padded_width {
            let at = ((y.min(height - 1) * width + x.min(width - 1)) * 4) as usize;
            out.extend_from_slice(&rgba[at..at + 4]);
        }
    }
    (out, padded_width, padded_height)
}

/// One level of RGBA8 texels compressed to BC7 with `settings`; a level smaller than a block
/// is padded into one.
pub fn compress_bc7(rgba: &[u8], width: u32, height: u32, settings: BC7Settings) -> Vec<u8> {
    let (rgba, width, height) = padded(rgba, width, height);
    let variant = CompressionVariant::BC7(settings);
    let mut blocks = vec![0; variant.blocks_byte_size(width, height)];
    encode::compress_rgba8(variant, &rgba, &mut blocks, width, height, width * 4);
    blocks
}

/// One BC7 level decoded back to RGBA8 texels (`width` x `height`, the padding of a level
/// smaller than a block left out): how the tests measure what compressing lost.
pub fn decompress_bc7(blocks: &[u8], width: u32, height: u32) -> Vec<u8> {
    let (padded_width, padded_height) = TextureFormat::Bc7Srgb.physical_size(width, height);
    let mut rgba = vec![0; (padded_width * padded_height * 4) as usize];
    decode::decompress_blocks_as_rgba8(
        CompressionVariant::BC7(opaque_settings()),
        padded_width,
        padded_height,
        blocks,
        &mut rgba,
    );
    (0..height)
        .flat_map(|y| {
            let start = (y * padded_width * 4) as usize;
            rgba[start..start + (width * 4) as usize].to_vec()
        })
        .collect()
}

/// Why a source texture cannot be cooked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextureCookError {
    Image(ImageError),
    /// A side that is not a multiple of the BC7 block.
    NotMultipleOfBlock {
        width: u32,
        height: u32,
    },
}

impl std::fmt::Display for TextureCookError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Image(error) => error.fmt(f),
            Self::NotMultipleOfBlock { width, height } => write!(
                f,
                "the image is {width} x {height}: a BC7 texture's sides must be multiples of 4"
            ),
        }
    }
}

/// The level-by-level BC7 compression of a color texture (RGBA8 sRGB, its mipmaps built).
pub fn to_bc7(texture: &TextureData, settings: BC7Settings) -> TextureData {
    assert_eq!(
        texture.format,
        TextureFormat::Rgba8Srgb,
        "an sRGB RGBA8 texture"
    );
    let levels = texture
        .levels
        .iter()
        .enumerate()
        .map(|(level, rgba)| {
            let (width, height) = texture.level_size(level);
            compress_bc7(rgba, width, height, settings)
        })
        .collect();
    TextureData {
        width: texture.width,
        height: texture.height,
        format: TextureFormat::Bc7Srgb,
        levels,
    }
}

/// A color texture cooked from a PNG's bytes: its mipmaps built in linear space, then
/// compressed to BC7, stamped with `stamp`.
pub fn cook_color_texture(png: &[u8], stamp: u64) -> Result<CookedTexture, TextureCookError> {
    let image = decode_png(png).map_err(TextureCookError::Image)?;
    let (width, height) = (image.width, image.height);
    if !width.is_multiple_of(4) || !height.is_multiple_of(4) {
        return Err(TextureCookError::NotMultipleOfBlock { width, height });
    }
    let texture = image
        .to_texture(TextureFormat::Rgba8Srgb)
        .map_err(|error| TextureCookError::Image(error.into()))?;
    Ok(CookedTexture::from_texture(
        &to_bc7(&texture, opaque_settings()),
        stamp,
    ))
}

/// The keys of the source textures under `assets_root`: every `.png` in `textures/`, sorted.
pub fn source_textures(assets_root: &Path) -> Result<Vec<String>, CookError> {
    let directory = assets_root.join(TEXTURES);
    let entries = std::fs::read_dir(&directory).map_err(|error| CookError {
        kind: "textures",
        key: TEXTURES.to_owned(),
        path: Some(directory.clone()),
        reason: error.to_string(),
    })?;
    let mut keys: Vec<String> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "png"))
        .filter_map(|path| {
            path.file_name()
                .map(|name| format!("{TEXTURES}/{}", name.to_string_lossy()))
        })
        .collect();
    keys.sort();
    Ok(keys)
}

/// The stamp a cooked texture carries, from its header; `None` if missing or shorter.
fn stamp_of(path: &Path) -> Option<u64> {
    let bytes = std::fs::read(path).ok()?;
    let stamp = bytes.get(TEXTURE_STAMP_OFFSET..TEXTURE_STAMP_OFFSET + 8)?;
    Some(u64::from_le_bytes(stamp.try_into().ok()?))
}

/// Cooks the texture `source_key` names under `assets_root` into `cooked_root`, if its
/// cooked file is missing or stale (`force`: always). Returns whether it was cooked.
pub fn cook_texture(
    assets_root: &Path,
    cooked_root: &Path,
    source_key: &str,
    force: bool,
) -> Result<bool, CookError> {
    let error = |what: &'static str, key: &str, path: Option<&Path>, reason: String| CookError {
        kind: what,
        key: key.to_owned(),
        path: path.map(Path::to_path_buf),
        reason,
    };
    let source_path = resolve(assets_root, source_key)
        .map_err(|e| error("texture", source_key, None, e.to_string()))?;
    let source = std::fs::read(&source_path)
        .map_err(|e| error("texture", source_key, Some(&source_path), e.to_string()))?;
    let stamp = texture_stamp(&source);
    let cooked_key = cooked_texture_key(source_key);
    let cooked_path = resolve(cooked_root, &cooked_key)
        .map_err(|e| error("cooked texture", &cooked_key, None, e.to_string()))?;
    if !force && stamp_of(&cooked_path) == Some(stamp) {
        return Ok(false);
    }
    let cooked = cook_color_texture(&source, stamp)
        .map_err(|e| error("texture", source_key, Some(&source_path), e.to_string()))?;
    write_atomically(&cooked_path, &cooked.encode()).map_err(|e| {
        error(
            "cooked texture",
            &cooked_key,
            Some(&cooked_path),
            e.to_string(),
        )
    })?;
    log::info!(
        "cooked texture {source_key}: {} x {}, {} levels, {} ({} bytes)",
        cooked.width,
        cooked.height,
        cooked.levels.len(),
        cooked.format.name(),
        cooked.levels.iter().map(Vec::len).sum::<usize>()
    );
    Ok(true)
}

/// Cooks every source texture under `assets_root` into `cooked_root` whose cooked file is
/// missing or stale (`force`: all of them). Returns their source keys and how many were
/// cooked.
pub fn cook_textures(
    assets_root: &Path,
    cooked_root: &Path,
    force: bool,
) -> Result<(Vec<String>, usize), CookError> {
    let keys = source_textures(assets_root)?;
    let mut cooked = 0;
    for key in &keys {
        if cook_texture(assets_root, cooked_root, key, force)? {
            cooked += 1;
        }
    }
    Ok((keys, cooked))
}

#[cfg(test)]
pub(crate) mod tests {
    use rol_cooked::texture::{linear_to_srgb_byte, srgb_byte_to_linear};

    use super::*;
    use crate::cook::tests::scratch_dir;
    use crate::png_image::encode_rgba_png;
    use crate::textures::{SIDE, generated};

    /// The peak signal-to-noise ratio of `found` against `expected` (RGB bytes; alpha left
    /// out): 10 log10(255² / mean squared error), infinite when equal.
    pub fn psnr(expected: &[u8], found: &[u8]) -> f64 {
        let (mut sum, mut count) = (0.0, 0.0);
        for (a, b) in expected
            .as_chunks::<4>()
            .0
            .iter()
            .zip(found.as_chunks::<4>().0)
        {
            for channel in 0..3 {
                let difference = f64::from(a[channel]) - f64::from(b[channel]);
                sum += difference * difference;
                count += 1.0;
            }
        }
        if sum == 0.0 {
            return f64::INFINITY;
        }
        10.0 * (255.0 * 255.0 / (sum / count)).log10()
    }

    /// `[check: texture cooking tests]`: every level of every generated texture, decoded back
    /// from BC7, stays over 40 dB of PSNR against its source level (the mipmaps built in
    /// linear space before compressing).
    #[test]
    fn bc7_keeps_every_level_of_the_test_patterns_close_to_its_source() {
        for (key, rgba) in generated() {
            let source =
                TextureData::from_rgba8(SIDE, SIDE, TextureFormat::Rgba8Srgb, rgba).expect("valid");
            let compressed = to_bc7(&source, opaque_settings());
            assert_eq!(compressed.levels.len(), source.levels.len());
            for (level, blocks) in compressed.levels.iter().enumerate() {
                let (width, height) = source.level_size(level);
                assert_eq!(
                    blocks.len(),
                    TextureFormat::Bc7Srgb.level_bytes(width, height)
                );
                let decoded = decompress_bc7(blocks, width, height);
                let quality = psnr(&source.levels[level], &decoded);
                assert!(quality > 40.0, "{key}, level {level}: {quality:.1} dB");
            }
        }
    }

    /// `[check: texture cooking tests]`: milestone 4's black and white checker still averages
    /// to sRGB 188 (linear 0.5) once compressed, since the mipmaps are built in linear space
    /// before compressing; and levels under 4 x 4 are padded into one block.
    #[test]
    fn mipmaps_are_built_in_linear_space_and_small_levels_padded() {
        let side: u32 = 16;
        let rgba: Vec<u8> = (0..side * side)
            .flat_map(|i| {
                let value = if (i % side + i / side).is_multiple_of(2) {
                    0
                } else {
                    255
                };
                [value, value, value, 255]
            })
            .collect();
        let cooked = cook_color_texture(&encode_rgba_png(side, side, &rgba), 1).expect("cooks");
        assert_eq!(cooked.format, TextureFormat::Bc7Srgb);
        assert_eq!(cooked.levels.len(), 5);
        let texture = cooked.layer(0);
        for level in 1..texture.levels.len() {
            let (width, height) = texture.level_size(level);
            assert_eq!(
                texture.levels[level].len(),
                TextureFormat::Bc7Srgb.level_bytes(width, height)
            );
            let decoded = decompress_bc7(&texture.levels[level], width, height);
            for texel in decoded.as_chunks::<4>().0 {
                assert!(
                    texel[0].abs_diff(188) <= 3,
                    "level {level}: {texel:?}, not about 188"
                );
            }
        }
        // the 2 x 2 and 1 x 1 levels are one whole block each
        assert_eq!(texture.levels[3].len(), 16);
        assert_eq!(texture.levels[4].len(), 16);
        assert_eq!(linear_to_srgb_byte(srgb_byte_to_linear(188)), 188);
    }

    /// Padding a level smaller than a block repeats its edge texels.
    #[test]
    fn a_level_under_a_block_is_padded_with_its_edge_texels() {
        let rgba = [1, 2, 3, 4, 5, 6, 7, 8];
        let (out, width, height) = padded(&rgba, 2, 1);
        assert_eq!((width, height), (4, 4));
        let first_row = [1, 2, 3, 4, 5, 6, 7, 8, 5, 6, 7, 8, 5, 6, 7, 8];
        assert_eq!(out[..16], first_row);
        assert_eq!(out[48..], first_row);
        let decoded = decompress_bc7(&compress_bc7(&rgba, 2, 1, opaque_settings()), 2, 1);
        assert_eq!(decoded.len(), 8);
    }

    /// `[check: texture cooking tests]`: the cooker's solid BC7 blocks (the terrain layers'
    /// fallback, `rol_cooked`) decode to their colors: magenta and black exactly.
    #[test]
    fn solid_bc7_blocks_decode_to_their_color() {
        for color in [[255, 0, 255, 255], [0, 0, 0, 255], [255, 255, 255, 128]] {
            let block = rol_cooked::texture::solid_bc7_block(color);
            assert_eq!(decompress_bc7(&block, 4, 4), color.repeat(16), "{color:?}");
        }
        let gray = rol_cooked::texture::solid_bc7_block([188, 100, 37, 255]);
        for texel in decompress_bc7(&gray, 4, 4).as_chunks::<4>().0 {
            for (found, expected) in texel.iter().zip([188, 100, 37, 255]) {
                assert!(found.abs_diff(expected) <= 1, "{texel:?}");
            }
        }
    }

    /// `[check: texture cooking tests]`: every texture under `assets/textures/` cooks; the
    /// same sources give the same bytes; only stale textures are cooked again; a source whose
    /// sides are not multiples of 4 is refused naming the file.
    #[test]
    fn the_textures_cook_deterministically_and_only_stale_ones_again() {
        let (assets, cooked) = (
            scratch_dir("textures-assets"),
            scratch_dir("textures-cooked"),
        );
        std::fs::create_dir_all(assets.join(TEXTURES)).expect("directory");
        let generated = generated();
        for (key, rgba) in &generated[..3] {
            let path = resolve(&assets, key).expect("key");
            std::fs::write(path, encode_rgba_png(SIDE, SIDE, rgba)).expect("write");
        }
        let (keys, count) = cook_textures(&assets, &cooked, false).expect("cooks");
        assert_eq!(keys.len(), 3);
        assert_eq!(count, 3);
        let read = |key: &str| {
            std::fs::read(resolve(&cooked, &cooked_texture_key(key)).expect("key")).expect("a file")
        };
        let first = read(&keys[0]);
        let texture = CookedTexture::decode(&first).expect("a cooked texture");
        assert_eq!((texture.width, texture.height), (SIDE, SIDE));
        assert_eq!(texture.format, TextureFormat::Bc7Srgb);
        assert_eq!(texture.levels.len(), 9);
        assert_eq!(cook_textures(&assets, &cooked, false).expect("cooks").1, 0);
        assert_eq!(cook_textures(&assets, &cooked, true).expect("cooks").1, 3);
        assert!(
            read(&keys[0]) == first,
            "the same source gives the same bytes"
        );
        // a changed source: only that texture
        let changed = resolve(&assets, &keys[1]).expect("key");
        std::fs::write(&changed, encode_rgba_png(4, 4, &[7; 64])).expect("write");
        assert_eq!(cook_textures(&assets, &cooked, false).expect("cooks").1, 1);
        // a source of 2 x 2 texels: refused, naming the file
        std::fs::write(&changed, encode_rgba_png(2, 2, &[7; 16])).expect("write");
        let error = cook_textures(&assets, &cooked, false).expect_err("2 x 2");
        let message = error.to_string();
        assert!(
            message.contains(&keys[1]) && message.contains("multiples of 4"),
            "{message}"
        );
    }
}
