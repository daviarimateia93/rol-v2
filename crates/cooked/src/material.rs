//! The cooked material (milestone 9, D5 (a)): what a submesh's surface is made of, the
//! client's `Material` as a file. glTF's base color (its factor, linear RGB, as the tint)
//! and `KHR_texture_transform`'s scale; an optional base color texture key, which no test
//! prop has (they are flat-colored), so milestone 10's cooked textures add data, not a
//! format change.
//!
//! The file, version 1, little-endian: magic `ROLMATL\0`, the version (`u32`), the source's
//! stamp (`u64`), the tint (three `f32`, linear RGB), the UV scale (two `f32`), then tagged
//! sections: `BASE`, the base color texture's key (a length `u16` and UTF-8 bytes), absent
//! for a flat color.

use super::bytes::{CookedError, Reader, invalid, write_section, write_text};

/// The cooked material format's version this crate reads and writes.
pub const MATERIAL_FORMAT_VERSION: u32 = 1;
const MATERIAL_MAGIC: &[u8; 8] = b"ROLMATL\0";
const BASE_COLOR_TAG: [u8; 4] = *b"BASE";

/// A cooked material.
#[derive(Debug, Clone, PartialEq)]
pub struct CookedMaterial {
    /// Linear RGB, multiplies the texture (or is the color, without one).
    pub tint: [f32; 3],
    /// How many times the texture repeats across the UVs' 0..1, along u and v.
    pub uv_scale: [f32; 2],
    /// The base color texture's asset key; `None` for a flat color.
    pub base_color: Option<String>,
    /// Which source and cooker made it.
    pub source: u64,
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
            source,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bark() -> CookedMaterial {
        CookedMaterial {
            tint: [0.2, 0.1, 0.05],
            uv_scale: [1.0, 2.0],
            base_color: None,
            source: 7,
        }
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
