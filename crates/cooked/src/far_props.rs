//! The region's **far props** (milestone 10, D10 (a) with (i)): what is drawn of each cell's
//! props when they are not drawn from the cell itself (beyond its kind's draw distance, or a
//! cell not loaded). An **HLOD** ("hierarchical level of detail": a cell's stand-in for far
//! away) made of **instances**: since every copy of a prop kind is already drawn in one
//! instanced call, a far cell needs no merged geometry, only where its props are. So the file
//! holds, for every cell of the region, its props of the kinds that have a far
//! representation (the region's prop table says which), with the very values of the cell's
//! `PROP` section (no quantizing: a prop drawn far is where it is drawn near), grouped by
//! kind. One file for the whole region, next to its manifest, always loaded (about 2 MiB
//! for the test region).
//!
//! The file, version 1, little-endian: magic `ROLFARP\0`, the version (`u32`), the region's
//! source stamp (`u64`, the manifest's), the cell count (`u32`), then each cell: its
//! coordinates (two `i32`), its prop count (`u32`) and each prop: its kind (`u16`), its
//! position relative to the cell's corner (three `f32`), its rotation about +y (`f32`,
//! radians) and its scale (`f32`): 22 bytes, the `PROP` section's layout. A cell's props are
//! grouped by kind, in the kinds' order; the cells in the region's order (row by row).

use super::bytes::{CookedError, Reader, invalid};

/// The far props format's version this crate reads and writes.
pub const FAR_PROPS_FORMAT_VERSION: u32 = 1;
const FAR_PROPS_MAGIC: &[u8; 8] = b"ROLFARP\0";
/// A far prop's bytes.
const PROP_BYTES: usize = 2 + 3 * 4 + 4 + 4;

/// One far prop: one of a cell's props, as its `PROP` section has it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FarProp {
    /// Its kind's index in the region's prop table.
    pub kind: u16,
    /// Relative to its cell's corner.
    pub position: [f32; 3],
    /// Its rotation about +y, radians.
    pub yaw: f32,
    pub scale: f32,
}

/// One cell's far props, grouped by kind.
#[derive(Debug, Clone, PartialEq)]
pub struct FarCell {
    pub x: i32,
    pub z: i32,
    pub props: Vec<FarProp>,
}

/// The far props of a region.
#[derive(Debug, Clone, PartialEq)]
pub struct FarProps {
    /// The region's source stamp (its manifest's): another is out of date.
    pub source: u64,
    pub cells: Vec<FarCell>,
}

impl FarProps {
    pub fn encode(&self) -> Vec<u8> {
        let props: usize = self.cells.iter().map(|cell| cell.props.len()).sum();
        let mut out = Vec::with_capacity(24 + self.cells.len() * 12 + props * PROP_BYTES);
        out.extend_from_slice(FAR_PROPS_MAGIC);
        out.extend_from_slice(&FAR_PROPS_FORMAT_VERSION.to_le_bytes());
        out.extend_from_slice(&self.source.to_le_bytes());
        let count = u32::try_from(self.cells.len()).expect("fewer than 2^32 cells");
        out.extend_from_slice(&count.to_le_bytes());
        for cell in &self.cells {
            out.extend_from_slice(&cell.x.to_le_bytes());
            out.extend_from_slice(&cell.z.to_le_bytes());
            let count = u32::try_from(cell.props.len()).expect("fewer than 2^32 props");
            out.extend_from_slice(&count.to_le_bytes());
            for prop in &cell.props {
                out.extend_from_slice(&prop.kind.to_le_bytes());
                for value in prop.position.iter().chain([&prop.yaw, &prop.scale]) {
                    out.extend_from_slice(&value.to_le_bytes());
                }
            }
        }
        out
    }

    /// Reads a region's far props; bad bytes are an error naming what is wrong.
    pub fn decode(bytes: &[u8]) -> Result<Self, CookedError> {
        let mut reader = Reader::new(bytes);
        reader.preamble(FAR_PROPS_MAGIC, "far props", FAR_PROPS_FORMAT_VERSION)?;
        let source = reader.u64("the source's stamp")?;
        let count = reader.u32("the cell count")? as usize;
        // each cell takes at least 12 bytes: refuse a count the bytes cannot hold before
        // allocating for it
        if count > reader.left() / 12 {
            return Err(CookedError::Truncated {
                what: "the cells",
                needed: count * 12,
                available: reader.left(),
            });
        }
        let mut cells = Vec::with_capacity(count);
        for _ in 0..count {
            let x = reader.u32("a cell's x")? as i32;
            let z = reader.u32("a cell's z")? as i32;
            let count = reader.u32("a cell's prop count")? as usize;
            if count > reader.left() / PROP_BYTES {
                return Err(CookedError::Truncated {
                    what: "a cell's props",
                    needed: count * PROP_BYTES,
                    available: reader.left(),
                });
            }
            let mut props = Vec::with_capacity(count);
            for _ in 0..count {
                let kind = reader.u16("a prop's kind")?;
                let mut values = [0.0; 5];
                for value in &mut values {
                    *value = reader.f32("a prop's placement")?;
                }
                if let Some(bad) = values.iter().find(|value| !value.is_finite()) {
                    return Err(invalid(
                        "a far prop",
                        format!("cell ({x}, {z}) has a prop placed at {bad}"),
                    ));
                }
                props.push(FarProp {
                    kind,
                    position: [values[0], values[1], values[2]],
                    yaw: values[3],
                    scale: values[4],
                });
            }
            if props.windows(2).any(|pair| pair[1].kind < pair[0].kind) {
                return Err(invalid(
                    "a far cell",
                    format!("cell ({x}, {z})'s props are not grouped by kind"),
                ));
            }
            cells.push(FarCell { x, z, props });
        }
        if reader.left() > 0 {
            return Err(invalid(
                "the far props",
                format!("{} bytes after the last cell", reader.left()),
            ));
        }
        Ok(Self { source, cells })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> FarProps {
        let prop = |kind, x| FarProp {
            kind,
            position: [x, 12.5, 3.25],
            yaw: 1.5,
            scale: 0.9,
        };
        FarProps {
            source: 0x1234_5678,
            cells: vec![
                FarCell {
                    x: -16,
                    z: -16,
                    props: vec![prop(0, 1.0), prop(0, 2.0), prop(1, 255.5)],
                },
                FarCell {
                    x: 3,
                    z: -16,
                    props: Vec::new(),
                },
                FarCell {
                    x: 4,
                    z: 15,
                    props: vec![prop(1, 0.0)],
                },
            ],
        }
    }

    /// `[check: far props tests]`: the far props round-trip, every value as written.
    #[test]
    fn the_far_props_round_trip() {
        let far = sample();
        let bytes = far.encode();
        assert_eq!(&bytes[..8], FAR_PROPS_MAGIC);
        assert_eq!(bytes[8..12], FAR_PROPS_FORMAT_VERSION.to_le_bytes());
        assert_eq!(bytes.len(), 24 + 3 * 12 + 4 * PROP_BYTES);
        assert_eq!(FarProps::decode(&bytes), Ok(far));
    }

    /// `[check: far props tests]`: bad bytes are refused with errors naming what is wrong.
    #[test]
    fn bad_far_props_bytes_are_refused_with_descriptive_errors() {
        let good = sample().encode();
        let refused = |bytes: &[u8], text: &str| {
            let message = FarProps::decode(bytes).expect_err(text).to_string();
            assert!(message.contains(text), "{message} should mention {text:?}");
        };
        refused(b"ROLMATL\0\x01\x00\x00\x00", "not a far props");
        let mut version = good.clone();
        version[8] = 7;
        refused(&version, "version 7");
        refused(&good[..30], "truncated");
        refused(&good[..good.len() - 3], "truncated");
        let mut count = good.clone();
        count[20..24].copy_from_slice(&u32::MAX.to_le_bytes());
        refused(&count, "truncated");
        let mut nan = good.clone();
        // the first prop's x: after the header (24), the cell's 12 bytes and its kind (2)
        nan[38..42].copy_from_slice(&f32::NAN.to_le_bytes());
        refused(&nan, "placed at NaN");
        let mut order = good.clone();
        // the first prop's kind: 1, before a prop of kind 0
        order[36..38].copy_from_slice(&1_u16.to_le_bytes());
        refused(&order, "not grouped by kind");
        let mut extra = good.clone();
        extra.push(0);
        refused(&extra, "1 bytes after the last cell");
    }
}
