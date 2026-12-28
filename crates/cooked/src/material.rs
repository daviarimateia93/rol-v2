//! The cooked material (milestone 9, D5 (a)): what a submesh's surface is made of, the
//! client's `Material` as a file. glTF's base color (its factor, linear RGB, as the tint)
//! and `KHR_texture_transform`'s scale; an optional base color texture key, which no test
//! prop has (they are flat-colored), so milestone 10's cooked textures add data, not a
//! format change.
//!
//! Since **version 2** (milestone 11, scope item 1) it carries how its alpha is drawn: glTF's
//! `alphaMode` (opaque, or **masked** at a cutoff), `doubleSided` and the base color factor's
//! alpha, which glTF multiplies with the texture's. A version and not an optional section: a
//! reader of version 1 skips unknown sections, and would have drawn a masked material opaque
//! without a word.
//!
//! The file, version 2, little-endian: magic `ROLMATL\0`, the version (`u32`), the source's
//! stamp (`u64`), the tint (three `f32`, linear RGB), the UV scale (two `f32`), the base color
//! factor's alpha (`f32`, 0 to 1), the alpha mode (`u32`: 0 opaque, 1 masked), the cutoff
//! (`f32`, 0 to 1; 0 when opaque) and whether it is double-sided (`u32`, 0 or 1), then tagged
//! sections: `BASE`, the base color texture's key (a length `u16` and UTF-8 bytes), absent
//! for a flat color.

use super::bytes::{CookedError, Reader, invalid, write_section, write_text};

/// The cooked material format's version this crate reads and writes.
pub const MATERIAL_FORMAT_VERSION: u32 = 2;
const MATERIAL_MAGIC: &[u8; 8] = b"ROLMATL\0";
const BASE_COLOR_TAG: [u8; 4] = *b"BASE";

/// How a material's alpha is drawn (milestone 11; glTF's `alphaMode`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum MaterialAlpha {
    #[default]
    Opaque,
    /// Cut where the alpha is below `cutoff` (0 to 1).
    Mask { cutoff: f32 },
}

/// A cooked material.
#[derive(Debug, Clone, PartialEq)]
pub struct CookedMaterial {
    /// Linear RGB, multiplies the texture (or is the color, without one).
    pub tint: [f32; 3],
    /// How many times the texture repeats across the UVs' 0..1, along u and v.
    pub uv_scale: [f32; 2],
    /// The base color texture's asset key; `None` for a flat color.
    pub base_color: Option<String>,
    /// The base color factor's alpha (milestone 11), multiplying the texture's.
    pub alpha_factor: f32,
    /// How its alpha is drawn (milestone 11).
    pub alpha: MaterialAlpha,
    /// Whether its back faces are drawn too (milestone 11).
    pub double_sided: bool,
    /// Which source and cooker made it.
    pub source: u64,
}

impl CookedMaterial {
    /// An opaque, single-sided material of `tint` (a factor alpha of 1): milestone 10's kind.
    pub fn opaque(
        tint: [f32; 3],
        uv_scale: [f32; 2],
        base_color: Option<String>,
        source: u64,
    ) -> Self {
        Self {
            tint,
            uv_scale,
            base_color,
            alpha_factor: 1.0,
            alpha: MaterialAlpha::Opaque,
            double_sided: false,
            source,
        }
    }
}

impl CookedMaterial {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(MATERIAL_MAGIC);
        out.extend_from_slice(&MATERIAL_FORMAT_VERSION.to_le_bytes());
        out.extend_from_slice(&self.source.to_le_bytes());
        for value in self.tint.iter().chain(&self.uv_scale) {
            out.extend_from_slice(&value.to_le_bytes());
        }
        let (mode, cutoff) = match self.alpha {
            MaterialAlpha::Opaque => (0_u32, 0.0_f32),
            MaterialAlpha::Mask { cutoff } => (1, cutoff),
        };
        out.extend_from_slice(&self.alpha_factor.to_le_bytes());
        out.extend_from_slice(&mode.to_le_bytes());
        out.extend_from_slice(&cutoff.to_le_bytes());
        out.extend_from_slice(&u32::from(self.double_sided).to_le_bytes());
        if let Some(key) = &self.base_color {
            let mut payload = Vec::new();
            write_text(&mut payload, key);
            write_section(&mut out, BASE_COLOR_TAG, &payload);
        }
        out
    }

    /// Reads a cooked material; bad bytes are an error naming what is wrong.
    pub fn decode(bytes: &[u8]) -> Result<Self, CookedError> {
        let mut reader = Reader::new(bytes);
        reader.preamble(MATERIAL_MAGIC, "cooked material", MATERIAL_FORMAT_VERSION)?;
        let source = reader.u64("the source's stamp")?;
        let mut values = [0.0; 5];
        for value in &mut values {
            *value = reader.f32("the tint and UV scale")?;
        }
        if let Some(bad) = values.iter().find(|value| !value.is_finite()) {
            return Err(invalid(
                "the tint and UV scale",
                format!("{bad} is not a number"),
            ));
        }
        let unit = |value: f32| (0.0..=1.0).contains(&value);
        let alpha_factor = reader.f32("the alpha factor")?;
        if !unit(alpha_factor) {
            return Err(invalid(
                "the alpha factor",
                format!("{alpha_factor} is not between 0 and 1"),
            ));
        }
        let mode = reader.u32("the alpha mode")?;
        let cutoff = reader.f32("the alpha cutoff")?;
        let alpha = match mode {
            0 => MaterialAlpha::Opaque,
            1 if unit(cutoff) => MaterialAlpha::Mask { cutoff },
            1 => {
                return Err(invalid(
                    "the alpha cutoff",
                    format!("{cutoff} is not between 0 and 1"),
                ));
            }
            other => return Err(invalid("the alpha mode", format!("{other} is unknown"))),
        };
        let double_sided = match reader.u32("the double-sidedness")? {
            0 => false,
            1 => true,
            other => {
                return Err(invalid(
                    "the double-sidedness",
                    format!("{other} is not 0 or 1"),
                ));
            }
        };
        let mut base_color = None;
        while reader.left() > 0 {
            let (tag, payload) = reader.section()?;
            if tag == BASE_COLOR_TAG {
                let mut section = Reader::new(payload);
                base_color = Some(section.text("the base color texture's key")?);
                section.end("base color")?;
            }
        }
        Ok(Self {
            tint: [values[0], values[1], values[2]],
            uv_scale: [values[3], values[4]],
            base_color,
            alpha_factor,
            alpha,
            double_sided,
            source,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bark() -> CookedMaterial {
        CookedMaterial::opaque([0.2, 0.1, 0.05], [1.0, 2.0], None, 7)
    }

    #[test]
    fn a_material_round_trips_with_and_without_a_texture() {
        let flat = bark();
        let bytes = flat.encode();
        assert_eq!(&bytes[..8], MATERIAL_MAGIC);
        assert_eq!(bytes[8..12], MATERIAL_FORMAT_VERSION.to_le_bytes());
        assert_eq!(CookedMaterial::decode(&bytes), Ok(flat));
        let textured = CookedMaterial {
            base_color: Some("textures/bark ü.png".into()),
            ..bark()
        };
        assert_eq!(CookedMaterial::decode(&textured.encode()), Ok(textured));
        // `[check: cooked material tests]` (milestone 11): a masked, double-sided material with
        // a factor alpha round-trips
        let leaves = CookedMaterial {
            base_color: Some("textures/leaves.png".into()),
            alpha_factor: 0.75,
            alpha: MaterialAlpha::Mask { cutoff: 0.3 },
            double_sided: true,
            ..bark()
        };
        assert_eq!(CookedMaterial::decode(&leaves.encode()), Ok(leaves));
    }

    #[test]
    fn bad_material_bytes_are_refused_with_descriptive_errors() {
        let good = bark().encode();
        let refused = |bytes: &[u8], text: &str| {
            let message = CookedMaterial::decode(bytes).expect_err(text).to_string();
            assert!(message.contains(text), "{message} should mention {text:?}");
        };
        refused(b"ROLMESH\0\x01\x00\x00\x00", "not a cooked material");
        let mut version = good.clone();
        version[8] = 3;
        refused(&version, "version 3");
        // milestone 10's version 1 is refused: it would have drawn a masked material opaque
        version[8] = 1;
        refused(&version, "version 1");
        // milestone 11: the alpha's fields, at 40 (factor), 44 (mode), 48 (cutoff), 52 (sides)
        let with = |at: usize, bytes: [u8; 4]| {
            let mut edited = good.clone();
            edited[at..at + 4].copy_from_slice(&bytes);
            edited
        };
        refused(&with(40, 1.5f32.to_le_bytes()), "alpha factor");
        refused(&with(44, 7u32.to_le_bytes()), "alpha mode: 7 is unknown");
        let masked = with(44, 1u32.to_le_bytes());
        assert!(CookedMaterial::decode(&masked).is_ok());
        let mut negative = masked.clone();
        negative[48..52].copy_from_slice(&(-0.1f32).to_le_bytes());
        refused(&negative, "cutoff: -0.1 is not between 0 and 1");
        let mut above = masked.clone();
        above[48..52].copy_from_slice(&1.5f32.to_le_bytes());
        refused(&above, "cutoff: 1.5");
        refused(&with(52, 2u32.to_le_bytes()), "double-sidedness");
        refused(&good[..30], "truncated");
        let mut nan = good.clone();
        nan[20..24].copy_from_slice(&f32::NAN.to_le_bytes());
        refused(&nan, "not a number");
        let mut texture = good.clone();
        write_section(&mut texture, BASE_COLOR_TAG, &[200, 0, b'a']);
        refused(&texture, "truncated");
        let mut unknown = good.clone();
        write_section(&mut unknown, *b"NRML", b"a future section");
        assert_eq!(CookedMaterial::decode(&unknown), Ok(bark()));
    }
}
