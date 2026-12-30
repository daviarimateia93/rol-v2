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
//! Since milestone 11 a texture has a **use** ([`TextureUse`]): opaque, as above, or
//! **masked** at a cutoff (glTF's `MASK`), cooked by `super::masked_texture` (its
//! transparent texels' color filled, its mipmaps keeping its coverage at the cutoff) and
//! compressed with BC7's alpha preset. Which textures are masked comes from the **cooked
//! materials** ([`plan_texture_uses`], D2 (1) by the expert's mechanism): the props cook
//! first, then this planning step reads every kind's cooked materials (version 2 carries the
//! alpha mode and cutoff, so an up-to-date prop is not imported again) into a map from texture
//! key to use, with the main scene's own ([`texture_uses`]); then the sweep cooks every texture
//! for its use, one writer per file. A texture named by two masked materials with different
//! cutoffs is refused naming both (D2 (i)); one named by an opaque and a masked material is
//! cooked for the masked use, which the opaque one samples (its transparent texels filled, so
//! nothing shows), and the cooker logs it.
//!
//! Only what is stale is cooked again: every file is stamped with a stable hash of the
//! texture cooker's version and the source's bytes, and of its cutoff when masked (an opaque
//! texture's stamp is milestone 10's, so its cooked file does not change). The encoder uses no threads and only
//! `+ - * /` and square roots, so the same source gives the same bytes on a machine (cooked
//! data is a cache, milestone 7, D2 (b)).

use std::collections::BTreeMap;
use std::path::Path;

use block_compression::{BC7Settings, CompressionVariant, decode, encode};
use rol_cooked::keys::{TEXTURES, cooked_texture_key, resolve};
use rol_cooked::texture::{CookedTexture, TextureData, TextureFormat};

use super::cook::{CookError, write_atomically};
use super::masked_texture::masked_levels;
use super::png_image::{ImageError, decode_png};
use super::stable_hash::StableHasher;

/// The texture cooker's version: part of every cooked texture's stamp. Raise it whenever what
/// it writes for the same source changes.
pub const TEXTURE_COOKER_VERSION: u32 = 1;

/// The BC7 preset for opaque textures (D3 (a): fixed by measuring the cooking time; see
/// `docs/PLAN.md`).
pub fn opaque_settings() -> BC7Settings {
    BC7Settings::opaque_basic()
}

/// The BC7 preset for masked textures (milestone 11): the alpha channel encoded with the
/// color, at the same effort as the opaque preset.
pub fn masked_settings() -> BC7Settings {
    BC7Settings::alpha_basic()
}

/// How a texture is used, which decides how it is cooked (milestone 11).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TextureUse {
    /// A color drawn whole (milestone 10's cooking).
    Opaque,
    /// A color whose alpha a material cuts at `cutoff` (0 to 1): its mipmaps keep the share
    /// of texels at or above it.
    Masked { cutoff: f32 },
}

/// Each source texture's use, by key; a texture not named is opaque.
pub type TextureUses = BTreeMap<String, TextureUse>;

/// The cutoff of the main scene's leaf card (milestone 11, build step 1): glTF's default.
pub const LEAF_CARD_CUTOFF: f32 = 0.5;

/// The uses of the textures the content draws masked: today the main scene's leaf card,
/// whose material is set in the client's code (milestone 11, build step 1). The props'
/// cooked materials add theirs when they carry an alpha mode (D2).
pub fn texture_uses() -> TextureUses {
    BTreeMap::from([(
        super::textures::LEAVES_TEXTURE.to_owned(),
        TextureUse::Masked {
            cutoff: LEAF_CARD_CUTOFF,
        },
    )])
}

/// Who uses a texture how, while planning: the use and the material that asked for it.
type Planned = BTreeMap<String, (TextureUse, String)>;

pub(crate) fn plan_material(
    planned: &mut Planned,
    material_key: &str,
    material: &rol_cooked::CookedMaterial,
) -> Result<(), CookError> {
    let Some(texture) = &material.base_color else {
        return Ok(());
    };
    let texture_use = match material.alpha {
        rol_cooked::MaterialAlpha::Opaque => TextureUse::Opaque,
        rol_cooked::MaterialAlpha::Mask { cutoff } => TextureUse::Masked { cutoff },
    };
    plan_use(planned, texture, texture_use, material_key)
}

/// Adds `material`'s use of texture `key` to `planned` (see [`plan_texture_uses`]).
fn plan_use(
    planned: &mut Planned,
    key: &str,
    texture_use: TextureUse,
    material: &str,
) -> Result<(), CookError> {
    let Some((known, by)) = planned.get(key).cloned() else {
        planned.insert(key.to_owned(), (texture_use, material.to_owned()));
        return Ok(());
    };
    match (known, texture_use) {
        (TextureUse::Masked { cutoff: a }, TextureUse::Masked { cutoff: b }) if a != b => {
            Err(CookError {
                kind: "texture",
                key: key.to_owned(),
                path: None,
                reason: format!(
                    "{by} masks it at {a} and {material} at {b}: one texture's mipmaps keep \
                     its coverage at one cutoff (give the materials one cutoff, or each its own \
                     texture)"
                ),
            })
        }
        (TextureUse::Opaque, TextureUse::Masked { .. }) => {
            log::info!(
                "texture {key}: {by} draws it opaque, {material} masked: cooked for the masked \
                 use (its transparent texels filled), which {by} samples"
            );
            planned.insert(key.to_owned(), (texture_use, material.to_owned()));
            Ok(())
        }
        (TextureUse::Masked { .. }, TextureUse::Opaque) => {
            log::info!(
                "texture {key}: {by} draws it masked, {material} opaque: cooked for the masked \
                 use (its transparent texels filled), which {material} samples"
            );
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Every texture's use (milestone 11, D2): the cooked materials of `kinds` under `cooked_root`
/// (the props cook first) and the main scene's ([`texture_uses`]). A texture two masked
/// materials cut at different cutoffs is refused naming both.
pub fn plan_texture_uses(cooked_root: &Path, kinds: &[String]) -> Result<TextureUses, CookError> {
    plan_uses_for_materials(cooked_root, kinds, &[])
}

/// Include character and attachment materials in the same texture-use plan as props.
pub fn plan_uses_for_materials(
    cooked_root: &Path,
    kinds: &[String],
    additional_materials: &[String],
) -> Result<TextureUses, CookError> {
    use rol_cooked::keys::prop_mesh_key;
    use rol_cooked::{CookedMaterial, CookedMesh};

    let read = |key: &str| {
        let path = resolve(cooked_root, key).map_err(|e| CookError {
            kind: "cooked prop",
            key: key.to_owned(),
            path: None,
            reason: e.to_string(),
        })?;
        std::fs::read(&path).map_err(|e| CookError {
            kind: "cooked prop",
            key: key.to_owned(),
            path: Some(path.clone()),
            reason: e.to_string(),
        })
    };
    let mut planned = Planned::new();
    for (key, texture_use) in texture_uses() {
        plan_use(
            &mut planned,
            &key,
            texture_use,
            "the main scene's leaf card",
        )?;
    }
    let mut material_keys: std::collections::BTreeSet<_> =
        additional_materials.iter().cloned().collect();
    for kind in kinds {
        let mesh_key = prop_mesh_key(kind);
        let mesh = CookedMesh::decode(&read(&mesh_key)?).map_err(|e| CookError {
            kind: "cooked prop",
            key: mesh_key.clone(),
            path: None,
            reason: e.to_string(),
        })?;
        material_keys.extend(mesh.submeshes);
    }
    for key in material_keys {
        let material = CookedMaterial::decode(&read(&key)?).map_err(|e| CookError {
            kind: "cooked material",
            key: key.clone(),
            path: None,
            reason: e.to_string(),
        })?;
        plan_material(&mut planned, &key, &material)?;
    }
    Ok(planned
        .into_iter()
        .map(|(key, (texture_use, _))| (key, texture_use))
        .collect())
}

/// Where a cooked texture's stamp is: after the magic (8 bytes) and the version (4).
const TEXTURE_STAMP_OFFSET: usize = 12;

/// The stamp of a texture cooked from `source` for `texture_use`: an opaque texture's is
/// milestone 10's, a masked one's adds its cutoff, so a changed cutoff cooks it again.
pub fn texture_stamp(source: &[u8], texture_use: TextureUse) -> u64 {
    let hasher = StableHasher::new()
        .text("rol-v2 texture")
        .u32(TEXTURE_COOKER_VERSION)
        .bytes(source);
    match texture_use {
        TextureUse::Opaque => hasher.finish(),
        TextureUse::Masked { cutoff } => hasher
            .text("masked")
            .u32(MASKED_COOKER_VERSION)
            .u32(cutoff.to_bits())
            .finish(),
    }
}

/// The masked textures' own cooking version (milestone 11), in their stamps alone, so a change
/// to it leaves the opaque textures' stamps (milestone 10's) as they are. 2: the small levels'
/// coverage measured after compressing.
pub const MASKED_COOKER_VERSION: u32 = 2;

/// The largest side of a level whose coverage is fixed after compressing: at 16 x 16 and under
/// a texel is a large share and the level a few BC7 blocks, whose alpha error moves the
/// coverage by points (the leaf texture's 8 x 8 level fell from 27% to 20%), and such a level
/// is cheap to compress again.
const FIX_AFTER_BC7: u32 = 16;

/// A small masked level compressed to BC7 with its coverage at `cutoff` brought back to
/// `target` (a share): its alpha bytes scaled by the factor (tried from half to twice, in steps
/// of 5%) whose decoded level comes nearest, the original first, so a level already right stays
/// as it is.
fn bc7_keeping_coverage(rgba: &[u8], width: u32, height: u32, cutoff: f32, target: f32) -> Vec<u8> {
    let compress = |factor: f32| {
        let scaled: Vec<u8> = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|&[r, g, b, a]| {
                let alpha = (f32::from(a) * factor).round().clamp(0.0, 255.0) as u8;
                [r, g, b, alpha]
            })
            .collect();
        let blocks = compress_bc7(&scaled, width, height, masked_settings());
        let decoded = decompress_bc7(&blocks, width, height);
        let miss = (super::masked_texture::coverage(&decoded, cutoff) - target).abs();
        (miss, blocks)
    };
    let mut best = compress(1.0);
    let mut factor = 0.5_f32;
    while factor <= 2.0 && best.0 > 0.0 {
        let tried = compress(factor);
        if tried.0 < best.0 {
            best = tried;
        }
        factor *= 1.05;
    }
    best.1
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

/// The level-by-level BC7 compression of a texture (RGBA8, its mipmaps built): a color
/// (sRGB) becomes BC7 sRGB, values used as they are (milestone 11's normal atlases) linear BC7.
pub fn to_bc7(texture: &TextureData, settings: BC7Settings) -> TextureData {
    let format = match texture.format {
        TextureFormat::Rgba8Srgb => TextureFormat::Bc7Srgb,
        TextureFormat::Rgba8Linear => TextureFormat::Bc7Linear,
        other => panic!("an RGBA8 texture, not {}", other.name()),
    };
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
        format,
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

/// A masked texture cooked from a PNG's bytes (milestone 11): its transparent texels' color
/// filled and its mipmaps keeping its coverage at `cutoff` (`masked_levels`), then
/// compressed to BC7 with the alpha preset, stamped with `stamp`.
pub fn cook_masked_texture(
    png: &[u8],
    cutoff: f32,
    stamp: u64,
) -> Result<CookedTexture, TextureCookError> {
    let image = decode_png(png).map_err(TextureCookError::Image)?;
    let (width, height) = (image.width, image.height);
    if !width.is_multiple_of(4) || !height.is_multiple_of(4) {
        return Err(TextureCookError::NotMultipleOfBlock { width, height });
    }
    // the sides' checks (powers of two, the largest side)
    TextureData::from_rgba8(width, height, TextureFormat::Rgba8Srgb, image.to_rgba8())
        .map_err(|error| TextureCookError::Image(error.into()))?;
    let levels = masked_levels(width, height, &image.to_rgba8(), cutoff);
    let target = super::masked_texture::coverage(&levels[0], cutoff);
    let texture = TextureData::from_levels(width, height, TextureFormat::Rgba8Srgb, levels)
        .map_err(|error| TextureCookError::Image(error.into()))?;
    let mut compressed = to_bc7(&texture, masked_settings());
    // the small levels' coverage, measured on what the GPU will read
    for (level, blocks) in compressed.levels.iter_mut().enumerate().skip(1) {
        let (w, h) = texture.level_size(level);
        if w.max(h) <= FIX_AFTER_BC7 {
            *blocks = bc7_keeping_coverage(&texture.levels[level], w, h, cutoff, target);
        }
    }
    Ok(CookedTexture::from_texture(&compressed, stamp))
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

/// Cooks the texture `source_key` names under `assets_root` into `cooked_root` for
/// `texture_use`, if its cooked file is missing or stale (`force`: always). Returns whether
/// it was cooked.
pub fn cook_texture(
    assets_root: &Path,
    cooked_root: &Path,
    source_key: &str,
    texture_use: TextureUse,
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
    let stamp = texture_stamp(&source, texture_use);
    let cooked_key = cooked_texture_key(source_key);
    let cooked_path = resolve(cooked_root, &cooked_key)
        .map_err(|e| error("cooked texture", &cooked_key, None, e.to_string()))?;
    if !force && stamp_of(&cooked_path) == Some(stamp) {
        return Ok(false);
    }
    let cooked = match texture_use {
        TextureUse::Opaque => cook_color_texture(&source, stamp),
        TextureUse::Masked { cutoff } => cook_masked_texture(&source, cutoff, stamp),
    }
    .map_err(|e| error("texture", source_key, Some(&source_path), e.to_string()))?;
    write_atomically(&cooked_path, &cooked.encode()).map_err(|e| {
        error(
            "cooked texture",
            &cooked_key,
            Some(&cooked_path),
            e.to_string(),
        )
    })?;
    let masked = match texture_use {
        TextureUse::Opaque => String::new(),
        TextureUse::Masked { cutoff } => format!(", masked at {cutoff}"),
    };
    log::info!(
        "cooked texture {source_key}: {} x {}, {} levels, {} ({} bytes){masked}",
        cooked.width,
        cooked.height,
        cooked.levels.len(),
        cooked.format.name(),
        cooked.levels.iter().map(Vec::len).sum::<usize>()
    );
    Ok(true)
}

/// Cooks every source texture under `assets_root` into `cooked_root`, each for its use in
/// `uses` (opaque when not named), whose cooked file is missing or stale (`force`: all of
/// them). Returns their source keys and how many were cooked.
pub fn cook_textures(
    assets_root: &Path,
    cooked_root: &Path,
    uses: &TextureUses,
    force: bool,
) -> Result<(Vec<String>, usize), CookError> {
    let keys = source_textures(assets_root)?;
    let mut cooked = 0;
    for key in &keys {
        let texture_use = uses.get(key).copied().unwrap_or(TextureUse::Opaque);
        if cook_texture(assets_root, cooked_root, key, texture_use, force)? {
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
        let none = TextureUses::new();
        let (keys, count) = cook_textures(&assets, &cooked, &none, false).expect("cooks");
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
        assert_eq!(
            cook_textures(&assets, &cooked, &none, false)
                .expect("cooks")
                .1,
            0
        );
        assert_eq!(
            cook_textures(&assets, &cooked, &none, true)
                .expect("cooks")
                .1,
            3
        );
        assert!(
            read(&keys[0]) == first,
            "the same source gives the same bytes"
        );
        // a changed source: only that texture
        let changed = resolve(&assets, &keys[1]).expect("key");
        std::fs::write(&changed, encode_rgba_png(4, 4, &[7; 64])).expect("write");
        assert_eq!(
            cook_textures(&assets, &cooked, &none, false)
                .expect("cooks")
                .1,
            1
        );
        // a source of 2 x 2 texels: refused, naming the file
        std::fs::write(&changed, encode_rgba_png(2, 2, &[7; 16])).expect("write");
        let error = cook_textures(&assets, &cooked, &none, false).expect_err("2 x 2");
        let message = error.to_string();
        assert!(
            message.contains(&keys[1]) && message.contains("multiples of 4"),
            "{message}"
        );
    }

    /// The digests of milestone 10's cooked opaque textures (their levels' bytes), measured
    /// before milestone 11 changed the cooker (the foliage texture, removed with the leaf
    /// cards, left out).
    const MILESTONE_10_DIGESTS: [(&str, u64); 8] = [
        ("textures/ground.png", 0x1389d0fa2be773e7),
        ("textures/test-quadrants.png", 0xbab60568c941a603),
        ("textures/tiles.png", 0xaa57b2e42e3dc20e),
        ("textures/terrain-dirt.png", 0x417a5075607fbde0),
        ("textures/terrain-rock.png", 0x62ac351815e5cc7e),
        ("textures/terrain-moss.png", 0x0de7f48ec2c68007),
        ("textures/prop-bark.png", 0xec5ffa968e18d781),
        ("textures/prop-rock.png", 0xd6ea683105693b45),
    ];

    /// `[check: alpha coverage tests]` (D3): masked textures change, opaque ones do not:
    /// milestone 10's textures cook to the very bytes they did, with the same stamps.
    #[test]
    fn the_opaque_textures_keep_their_cooked_bytes() {
        let generated = generated();
        for (key, digest) in MILESTONE_10_DIGESTS {
            let (_, rgba) = generated
                .iter()
                .find(|(generated_key, _)| generated_key == key)
                .expect("a generated texture");
            let png = encode_rgba_png(SIDE, SIDE, rgba);
            let cooked = cook_color_texture(&png, 0).expect("cooks");
            let found = cooked
                .levels
                .iter()
                .fold(StableHasher::new(), |hasher, level| hasher.bytes(level))
                .finish();
            assert_eq!(found, digest, "{key}");
            assert!(!texture_uses().contains_key(key), "{key} stays opaque");
            assert_eq!(
                texture_stamp(&png, TextureUse::Opaque),
                StableHasher::new()
                    .text("rol-v2 texture")
                    .u32(1)
                    .bytes(&png)
                    .finish(),
                "{key}: milestone 10's stamp"
            );
        }
    }

    /// How far a masked level's coverage, decoded back from BC7, may stray from level 0's: 3
    /// points, measured. Before compressing the levels stay within 2 (`masked_texture`'s
    /// test); BC7's alpha error moves a few texels near the cutoff across it, the most on the
    /// sparse random leaves at 16 x 16 (2.4 points, where a texel is 0.4).
    const COVERAGE_TOLERANCE: f32 = 0.03;

    /// The smallest level whose coverage is checked: 8 x 8, where a texel is 1.6 points. BC7's
    /// alpha moved the leaf texture's 8 x 8 level from 27% to 20% until its small levels were
    /// fixed after compressing (`bc7_keeping_coverage`).
    const SMALLEST_CHECKED: u32 = 8;

    /// The share of each level drawn at `cutoff`, decoded back from BC7.
    fn decoded_coverage(cooked: &CookedTexture, cutoff: f32) -> Vec<(u32, f32)> {
        let texture = cooked.layer(0);
        (0..texture.levels.len())
            .map(|level| {
                let (width, height) = texture.level_size(level);
                let decoded = decompress_bc7(&texture.levels[level], width, height);
                (width, crate::masked_texture::coverage(&decoded, cutoff))
            })
            .collect()
    }

    /// `[check: alpha coverage tests]` (scope item 2): a masked texture's every level down to
    /// [`SMALLEST_CHECKED`], decoded back from BC7, keeps level 0's share of texels at or above the cutoff
    /// within [`COVERAGE_TOLERANCE`], where plain mipmaps compressed the same way thin out; its transparent
    /// texels are filled with the leaves' colors, not black.
    #[test]
    fn masked_textures_keep_their_coverage_through_bc7() {
        let sparse = crate::masked_texture::tests::sparse_leaves(128);
        let leaves = crate::textures::leaves();
        for (name, side, rgba) in [("sparse leaves", 128, &sparse), ("leaves", SIDE, &leaves)] {
            let png = encode_rgba_png(side, side, rgba);
            let cooked = cook_masked_texture(&png, 0.5, 1).expect("cooks");
            assert_eq!(cooked.format, TextureFormat::Bc7Srgb);
            let levels = decoded_coverage(&cooked, 0.5);
            let target = crate::masked_texture::coverage(rgba, 0.5);
            for &(width, share) in levels
                .iter()
                .filter(|(width, _)| *width >= SMALLEST_CHECKED)
            {
                assert!(
                    (share - target).abs() <= COVERAGE_TOLERANCE,
                    "{name}, {width} x {width}: {share} drawn, level 0 {target}; every level: {levels:?}"
                );
            }
            // the transparent texels of level 0 carry a leaf's color, not black
            let decoded = decompress_bc7(&cooked.layer(0).levels[0], side, side);
            let dark = decoded
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|texel| texel[3] == 0 && texel[..3].iter().all(|&c| c < 20))
                .count();
            assert_eq!(dark, 0, "{name}: {dark} transparent texels left dark");
        }
        // plain mipmaps, compressed the same way, thin the sparse leaves out
        let plain = TextureData::from_rgba8(128, 128, TextureFormat::Rgba8Srgb, sparse.clone())
            .expect("a texture");
        let plain = CookedTexture::from_texture(&to_bc7(&plain, masked_settings()), 1);
        let thinned = decoded_coverage(&plain, 0.5)[2].1;
        assert!(thinned < 0.1, "plain mipmaps: {thinned} at 32 x 32");
    }

    /// `[check: alpha coverage tests]` (expert review): a texture's use enters its stamp, so
    /// the leaf texture is cooked again when it turns masked, when its cutoff changes and when
    /// it turns opaque again, its source unchanged; a masked cook decodes to texels with alpha.
    #[test]
    fn a_textures_use_and_cutoff_are_in_its_stamp() {
        let (assets, cooked) = (scratch_dir("uses-assets"), scratch_dir("uses-cooked"));
        std::fs::create_dir_all(assets.join(TEXTURES)).expect("directory");
        let key = crate::textures::LEAVES_TEXTURE;
        std::fs::write(
            resolve(&assets, key).expect("key"),
            encode_rgba_png(SIDE, SIDE, &crate::textures::leaves()),
        )
        .expect("write");
        let cook = |uses: &TextureUses| {
            cook_textures(&assets, &cooked, uses, false)
                .expect("cooks")
                .1
        };
        let masked = |cutoff| TextureUses::from([(key.to_owned(), TextureUse::Masked { cutoff })]);
        assert_eq!(cook(&TextureUses::new()), 1);
        assert_eq!(cook(&TextureUses::new()), 0);
        assert_eq!(cook(&masked(0.5)), 1, "turned masked");
        assert_eq!(cook(&masked(0.5)), 0);
        assert_eq!(
            cook(&texture_uses()),
            0,
            "the scene's use is a cutoff of 0.5"
        );
        assert_eq!(cook(&masked(0.3)), 1, "its cutoff changed");
        assert_eq!(cook(&TextureUses::new()), 1, "opaque again");
        cook(&masked(0.5));
        let bytes = std::fs::read(resolve(&cooked, &cooked_texture_key(key)).expect("key"))
            .expect("a file");
        let texture = CookedTexture::decode(&bytes).expect("a cooked texture");
        let decoded = decompress_bc7(&texture.layer(0).levels[0], SIDE, SIDE);
        assert!(decoded.as_chunks::<4>().0.iter().any(|texel| texel[3] == 0));
        assert!(
            decoded
                .as_chunks::<4>()
                .0
                .iter()
                .any(|texel| texel[3] == 255)
        );
    }

    /// `[check: alpha coverage tests]` (D2 (1) and (i)): the uses come from the cooked
    /// materials, also when the props are up to date (not imported again): the leaf texture
    /// masked at 0.5 (the props' and the main scene's), the bark and the stone opaque; a texture
    /// two masked materials cut at different cutoffs is refused naming both; one named by an
    /// opaque and a masked material is cooked for the masked use.
    #[test]
    fn the_textures_uses_come_from_the_cooked_materials() {
        let (assets, cooked) = (scratch_dir("plan-assets"), scratch_dir("plan-cooked"));
        std::fs::create_dir_all(assets.join(rol_cooked::keys::PROPS)).expect("directory");
        std::fs::create_dir_all(assets.join(TEXTURES)).expect("directory");
        for (key, bytes) in crate::props::test_props() {
            std::fs::write(resolve(&assets, key).expect("key"), bytes).expect("write");
        }
        for (key, rgba) in generated() {
            let path = resolve(&assets, &key).expect("key");
            std::fs::write(path, encode_rgba_png(SIDE, SIDE, &rgba)).expect("write");
        }
        let (kinds, count) = crate::prop_cook::cook_props(&assets, &cooked, false).expect("props");
        assert_eq!(count, 3);
        let uses = plan_texture_uses(&cooked, &kinds).expect("uses");
        let masked = TextureUse::Masked { cutoff: 0.5 };
        assert_eq!(uses.get(crate::textures::LEAVES_TEXTURE), Some(&masked));
        assert_eq!(
            uses.get(crate::textures::PROP_BARK_TEXTURE),
            Some(&TextureUse::Opaque)
        );
        // the props up to date: nothing imported, the same uses
        assert_eq!(
            crate::prop_cook::cook_props(&assets, &cooked, false)
                .expect("props")
                .1,
            0
        );
        assert_eq!(plan_texture_uses(&cooked, &kinds).expect("uses"), uses);
        // the sweep cooks the leaves masked: transparent texels survive
        cook_textures(&assets, &cooked, &uses, false).expect("textures");
        let leaves = CookedTexture::decode(
            &std::fs::read(
                resolve(
                    &cooked,
                    &cooked_texture_key(crate::textures::LEAVES_TEXTURE),
                )
                .expect("key"),
            )
            .expect("a file"),
        )
        .expect("a texture");
        assert_eq!(
            leaves.source,
            texture_stamp(
                &std::fs::read(resolve(&assets, crate::textures::LEAVES_TEXTURE).expect("key"))
                    .expect("the source"),
                masked
            )
        );
        // conflicts and mixes
        let mut planned = Planned::new();
        plan_use(&mut planned, "t.png", masked, "props/a/leaves.material").expect("first");
        let error = plan_use(
            &mut planned,
            "t.png",
            TextureUse::Masked { cutoff: 0.3 },
            "props/b/leaves.material",
        )
        .expect_err("two cutoffs");
        let message = error.to_string();
        assert!(
            message.contains("props/a/leaves.material")
                && message.contains("props/b/leaves.material"),
            "{message}"
        );
        plan_use(
            &mut planned,
            "u.png",
            TextureUse::Opaque,
            "props/a/bark.material",
        )
        .expect("ok");
        plan_use(&mut planned, "u.png", masked, "props/b/twigs.material").expect("ok");
        assert_eq!(planned["u.png"].0, masked);
        plan_use(
            &mut planned,
            "u.png",
            TextureUse::Opaque,
            "props/c/bark.material",
        )
        .expect("ok");
        assert_eq!(planned["u.png"].0, masked);
    }
}
