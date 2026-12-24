//! The cooked mesh (milestone 9, D5 (a), D18 (a), D19 (a)): a prop's shape with its levels
//! of detail, in our own versioned binary file.
//!
//! **One vertex buffer for every level** (the simplifier collapses vertices onto existing
//! ones, D4 (b)), **submeshes** (one per material: a tree's trunk and crown) and, for each
//! level, an index range per submesh and the level's **error in meters**: how far its
//! surface may be from level 0's, which the client turns into pixels to choose a level.
//!
//! The file, version 1, little-endian:
//!
//! | bytes | what |
//! |---|---|
//! | 8 | magic `ROLMESH\0` |
//! | 4 | format version (`u32`) |
//! | 4 | the vertex layout (`u32`): 1 is position, normal and UV, 32 bytes ([`VertexLayout`]) |
//! | 4 | the index width in bytes (`u32`): 2 when every index fits 16 bits, else 4 |
//! | 4 | the vertex count (`u32`) |
//! | 8 | the source's stamp (`u64`): which source and cooker made it |
//!
//! then tagged sections (a reader skips a tag it does not know):
//!
//! - `VERT`, the vertices, packed in the layout;
//! - `INDX`, the indices, at the width the header says; every 3 are a triangle;
//! - `SUBM`, the submeshes: a count (`u32`), then each one's material key (a length `u16`
//!   and UTF-8 bytes);
//! - `LEVL`, the levels: a count (`u32`), then each one's error in meters (`f32`) and, per
//!   submesh, its first index and index count (`u32` each).
//!
//! The layout and the index width are in the header so tangents, vertex colors or a
//! quantized vertex (D5) become a new layout value and a re-cook, not a new format.

use std::ops::Range;

use super::bytes::{CookedError, Reader, invalid, write_section, write_text};

/// The cooked mesh format's version this crate reads and writes.
pub const MESH_FORMAT_VERSION: u32 = 1;
const MESH_MAGIC: &[u8; 8] = b"ROLMESH\0";
const VERTICES_TAG: [u8; 4] = *b"VERT";
const INDICES_TAG: [u8; 4] = *b"INDX";
const SUBMESHES_TAG: [u8; 4] = *b"SUBM";
const LEVELS_TAG: [u8; 4] = *b"LEVL";

/// How a vertex is laid out in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VertexLayout {
    /// Position, normal and UV, three `f32`, three `f32` and two `f32`: 32 bytes, the
    /// client's `Vertex`.
    PositionNormalUv = 1,
}

impl VertexLayout {
    pub const fn bytes(self) -> usize {
        match self {
            Self::PositionNormalUv => 32,
        }
    }

    fn from_u32(value: u32) -> Option<Self> {
        (value == 1).then_some(Self::PositionNormalUv)
    }
}

/// One vertex: its position, its unit normal (pointing out) and its texture coordinates
/// (glTF's convention: (0, 0) the image's top-left corner, v down).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

/// One level of detail: its error in meters and, per submesh, its range of the index list.
#[derive(Debug, Clone, PartialEq)]
pub struct MeshLevel {
    pub error: f32,
    pub ranges: Vec<Range<u32>>,
}

/// A cooked mesh: every level's vertices, the index list, the submeshes' material keys and
/// the levels.
#[derive(Debug, Clone, PartialEq)]
pub struct CookedMesh {
    pub vertices: Vec<MeshVertex>,
    pub indices: Vec<u32>,
    /// The material key of each submesh, in order.
    pub submeshes: Vec<String>,
    /// Level 0, the source's triangles, first; each next one coarser.
    pub levels: Vec<MeshLevel>,
    /// Which source and cooker made it.
    pub source: u64,
}

impl CookedMesh {
    /// The index width the file stores: 2 bytes when every index fits 16 bits.
    pub fn index_width(&self) -> u32 {
        if self.vertices.len() <= 1 << 16 { 2 } else { 4 }
    }

    /// The axis-aligned box of its vertices: (min, max); `None` without vertices.
    pub fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        let first = self.vertices.first()?.position;
        Some(
            self.vertices
                .iter()
                .fold((first, first), |(low, high), vertex| {
                    let p = vertex.position;
                    (
                        [low[0].min(p[0]), low[1].min(p[1]), low[2].min(p[2])],
                        [high[0].max(p[0]), high[1].max(p[1]), high[2].max(p[2])],
                    )
                }),
        )
    }

    /// Why it is not a valid mesh, if it is not: an index past the vertices, a level
    /// without a range per submesh, a range outside the index list or not whole
    /// triangles, an error that is not a finite non-negative number of meters, no level or
    /// no submesh.
    pub fn check(&self) -> Result<(), CookedError> {
        if self.submeshes.is_empty() {
            return Err(invalid("the submeshes", "a mesh has at least one"));
        }
        if self.levels.is_empty() {
            return Err(invalid("the levels", "a mesh has at least one"));
        }
        if let Some(index) = self
            .indices
            .iter()
            .find(|&&i| i as usize >= self.vertices.len())
        {
            return Err(invalid(
                "the indices",
                format!("index {index} is past the {} vertices", self.vertices.len()),
            ));
        }
        for (number, level) in self.levels.iter().enumerate() {
            if !(level.error.is_finite() && level.error >= 0.0) {
                return Err(invalid(
                    "a level's error",
                    format!("level {number}'s error is {} m", level.error),
                ));
            }
            if level.ranges.len() != self.submeshes.len() {
                return Err(invalid(
                    "a level's ranges",
                    format!(
                        "level {number} has {} ranges for {} submeshes",
                        level.ranges.len(),
                        self.submeshes.len()
                    ),
                ));
            }
            for range in &level.ranges {
                let whole = range.start <= range.end
                    && range.end as usize <= self.indices.len()
                    && range.start % 3 == 0
                    && (range.end - range.start) % 3 == 0;
                if !whole {
                    return Err(invalid(
                        "a level's ranges",
                        format!(
                            "level {number}'s range {range:?} is not whole triangles of the {} \
                             indices",
                            self.indices.len()
                        ),
                    ));
                }
            }
        }
        Ok(())
    }

    /// The file. A mesh that fails [`Self::check`] is a bug of whoever made it.
    pub fn encode(&self) -> Vec<u8> {
        debug_assert_eq!(self.check(), Ok(()), "an invalid mesh was encoded");
        let width = self.index_width();
        let mut out = Vec::new();
        out.extend_from_slice(MESH_MAGIC);
        out.extend_from_slice(&MESH_FORMAT_VERSION.to_le_bytes());
        out.extend_from_slice(&(VertexLayout::PositionNormalUv as u32).to_le_bytes());
        out.extend_from_slice(&width.to_le_bytes());
        let count = u32::try_from(self.vertices.len()).expect("fewer than 2^32 vertices");
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&self.source.to_le_bytes());
        let mut vertices = Vec::with_capacity(self.vertices.len() * 32);
        for vertex in &self.vertices {
            for value in vertex
                .position
                .iter()
                .chain(&vertex.normal)
                .chain(&vertex.uv)
            {
                vertices.extend_from_slice(&value.to_le_bytes());
            }
        }
        write_section(&mut out, VERTICES_TAG, &vertices);
        let indices: Vec<u8> = if width == 2 {
            self.indices
                .iter()
                .flat_map(|&i| (i as u16).to_le_bytes())
                .collect()
        } else {
            self.indices.iter().flat_map(|i| i.to_le_bytes()).collect()
        };
        write_section(&mut out, INDICES_TAG, &indices);
        let mut submeshes = (self.submeshes.len() as u32).to_le_bytes().to_vec();
        for key in &self.submeshes {
            write_text(&mut submeshes, key);
        }
        write_section(&mut out, SUBMESHES_TAG, &submeshes);
        let mut levels = (self.levels.len() as u32).to_le_bytes().to_vec();
        for level in &self.levels {
            levels.extend_from_slice(&level.error.to_le_bytes());
            for range in &level.ranges {
                levels.extend_from_slice(&range.start.to_le_bytes());
                levels.extend_from_slice(&(range.end - range.start).to_le_bytes());
            }
        }
        write_section(&mut out, LEVELS_TAG, &levels);
        out
    }

    /// Reads a cooked mesh; bad bytes are an error naming what is wrong.
    pub fn decode(bytes: &[u8]) -> Result<Self, CookedError> {
        let mut reader = Reader::new(bytes);
        reader.preamble(MESH_MAGIC, "cooked mesh", MESH_FORMAT_VERSION)?;
        let layout = reader.u32("the vertex layout")?;
        let layout = VertexLayout::from_u32(layout).ok_or_else(|| {
            invalid(
                "the vertex layout",
                format!("{layout} is not a known layout"),
            )
        })?;
        let width = reader.u32("the index width")?;
        if width != 2 && width != 4 {
            return Err(invalid(
                "the index width",
                format!("{width} bytes; an index is 2 or 4 bytes"),
            ));
        }
        let count = reader.u32("the vertex count")? as usize;
        let source = reader.u64("the source's stamp")?;
        let (mut vertices, mut indices, mut submeshes, mut levels) = (None, None, None, None);
        while reader.left() > 0 {
            let (tag, payload) = reader.section()?;
            match tag {
                VERTICES_TAG => vertices = Some(read_vertices(payload, layout, count)?),
                INDICES_TAG => indices = Some(read_indices(payload, width)?),
                SUBMESHES_TAG => submeshes = Some(read_submeshes(payload)?),
                LEVELS_TAG => levels = Some(payload),
                // a section this reader does not need: skipped
                _ => {}
            }
        }
        let submeshes: Vec<String> = submeshes.ok_or(CookedError::MissingSection("submeshes"))?;
        let levels = read_levels(
            levels.ok_or(CookedError::MissingSection("levels"))?,
            submeshes.len(),
        )?;
        let mesh = Self {
            vertices: vertices.ok_or(CookedError::MissingSection("vertices"))?,
            indices: indices.ok_or(CookedError::MissingSection("indices"))?,
            submeshes,
            levels,
            source,
        };
        if width == 2 && mesh.vertices.len() > 1 << 16 {
            return Err(invalid(
                "the index width",
                format!(
                    "16-bit indices cannot reach {} vertices",
                    mesh.vertices.len()
                ),
            ));
        }
        mesh.check()?;
        Ok(mesh)
    }
}

fn read_vertices(
    payload: &[u8],
    layout: VertexLayout,
    count: usize,
) -> Result<Vec<MeshVertex>, CookedError> {
    let expected = count * layout.bytes();
    if payload.len() != expected {
        return Err(CookedError::SectionSize {
            section: "vertices",
            expected,
            found: payload.len(),
        });
    }
    Ok(payload
        .as_chunks::<32>()
        .0
        .iter()
        .map(|vertex| {
            let value = |k: usize| {
                f32::from_le_bytes([
                    vertex[k * 4],
                    vertex[k * 4 + 1],
                    vertex[k * 4 + 2],
                    vertex[k * 4 + 3],
                ])
            };
            MeshVertex {
                position: [value(0), value(1), value(2)],
                normal: [value(3), value(4), value(5)],
                uv: [value(6), value(7)],
            }
        })
        .collect())
}

fn read_indices(payload: &[u8], width: u32) -> Result<Vec<u32>, CookedError> {
    if !payload.len().is_multiple_of(width as usize) {
        return Err(invalid(
            "the indices",
            format!(
                "{} bytes is not a whole number of {width}-byte indices",
                payload.len()
            ),
        ));
    }
    Ok(if width == 2 {
        payload
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| u32::from(u16::from_le_bytes(pair)))
            .collect()
    } else {
        payload
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&quad| u32::from_le_bytes(quad))
            .collect()
    })
}

fn read_submeshes(payload: &[u8]) -> Result<Vec<String>, CookedError> {
    let mut reader = Reader::new(payload);
    let count = reader.u32("the submesh count")?;
    let submeshes = (0..count)
        .map(|_| reader.text("a submesh's material key"))
        .collect::<Result<_, _>>()?;
    reader.end("submeshes")?;
    Ok(submeshes)
}

fn read_levels(payload: &[u8], submeshes: usize) -> Result<Vec<MeshLevel>, CookedError> {
    let mut reader = Reader::new(payload);
    let count = reader.u32("the level count")?;
    let mut levels = Vec::new();
    for _ in 0..count {
        let error = reader.f32("a level's error")?;
        let mut ranges = Vec::with_capacity(submeshes);
        for _ in 0..submeshes {
            let first = reader.u32("a level's first index")?;
            let length = reader.u32("a level's index count")?;
            let end = first
                .checked_add(length)
                .ok_or_else(|| invalid("a level's ranges", "a range past 2^32 indices"))?;
            ranges.push(first..end);
        }
        levels.push(MeshLevel { error, ranges });
    }
    reader.end("levels")?;
    Ok(levels)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A square of two triangles (level 0) and one triangle (level 1), two submeshes.
    fn mesh() -> CookedMesh {
        let vertex = |x: f32, z: f32| MeshVertex {
            position: [x, 0.0, z],
            normal: [0.0, 1.0, 0.0],
            uv: [x, z],
        };
        CookedMesh {
            vertices: vec![
                vertex(0.0, 0.0),
                vertex(1.0, 0.0),
                vertex(1.0, 1.0),
                vertex(0.0, 1.0),
            ],
            indices: vec![0, 2, 1, 0, 3, 2, 0, 3, 1],
            submeshes: vec![
                "props/a/bark.material".into(),
                "props/a/leaves é.material".into(),
            ],
            levels: vec![
                MeshLevel {
                    error: 0.0,
                    ranges: vec![0..3, 3..6],
                },
                MeshLevel {
                    error: 0.25,
                    ranges: vec![6..9, 9..9],
                },
            ],
            source: 0xABCD,
        }
    }

    #[test]
    fn a_mesh_round_trips_with_its_version() {
        let mesh = mesh();
        let bytes = mesh.encode();
        assert_eq!(&bytes[..8], MESH_MAGIC);
        assert_eq!(bytes[8..12], MESH_FORMAT_VERSION.to_le_bytes());
        assert_eq!(bytes[16..20], 2_u32.to_le_bytes(), "16-bit indices");
        assert_eq!(CookedMesh::decode(&bytes), Ok(mesh.clone()));
        assert_eq!(mesh.bounds(), Some(([0.0; 3], [1.0, 0.0, 1.0])));
    }

    /// More vertices than 16 bits can index: the file stores 32-bit indices.
    #[test]
    fn a_large_mesh_round_trips_with_32_bit_indices() {
        let mut mesh = mesh();
        let extra = mesh.vertices[0];
        mesh.vertices.resize((1 << 16) + 2, extra);
        let last = mesh.vertices.len() as u32 - 1;
        mesh.indices.extend_from_slice(&[0, last, 1]);
        mesh.levels[0].ranges[1] = 3..6;
        mesh.levels.push(MeshLevel {
            error: 1.0,
            ranges: vec![9..12, 0..0],
        });
        let bytes = mesh.encode();
        assert_eq!(bytes[16..20], 4_u32.to_le_bytes());
        assert_eq!(CookedMesh::decode(&bytes), Ok(mesh));
    }

    #[test]
    fn bad_mesh_bytes_are_refused_with_descriptive_errors() {
        let good = mesh().encode();
        let refused = |bytes: &[u8], text: &str| {
            let message = CookedMesh::decode(bytes).expect_err(text).to_string();
            assert!(message.contains(text), "{message} should mention {text:?}");
        };
        refused(b"ROLCELL\0\x01\x00\x00\x00", "not a cooked mesh");
        let mut version = good.clone();
        version[8] = 7;
        refused(&version, "version 7");
        refused(&good[..20], "truncated");
        let mut layout = good.clone();
        layout[12] = 9;
        refused(&layout, "9 is not a known layout");
        let mut width = good.clone();
        width[16] = 3;
        refused(&width, "2 or 4");
        let mut count = good.clone();
        count[20] = 5;
        refused(
            &count,
            "the vertices section has 128 bytes, its contents need 160",
        );
        refused(&good[..good.len() - 3], "only");
        // an index past the vertices: the first index's low byte, after the 32-byte header,
        // the vertices' tag and length (8) and their 128 bytes, and the indices' tag and length
        let mut past = good.clone();
        past[32 + 8 + 128 + 8] = 4;
        refused(&past, "index 4 is past the 4 vertices");
        // a level range outside the index list, and a negative error
        let mut outside = mesh().levels;
        outside[1].ranges[1] = 9..12;
        refused(&with_levels(&outside), "not whole triangles");
        let mut negative = mesh().levels;
        negative[1].error = -1.0;
        refused(&with_levels(&negative), "level 1's error is -1 m");
        // a missing section, and an unknown one skipped
        let levels_at = good.len() - (8 + 4 + 2 * (4 + 2 * 8));
        refused(&good[..levels_at], "no levels section");
        let mut unknown = good.clone();
        write_section(&mut unknown, *b"TANG", b"a future section");
        assert_eq!(CookedMesh::decode(&unknown), Ok(mesh()));
    }

    /// The test mesh's file with another levels section (the last one), to make bad files
    /// the encoder would refuse.
    fn with_levels(levels: &[MeshLevel]) -> Vec<u8> {
        let good = mesh();
        let bytes = good.encode();
        let levels_at = bytes.len() - (8 + 4 + good.levels.len() * (4 + good.submeshes.len() * 8));
        let mut out = bytes[..levels_at].to_vec();
        let mut payload = (levels.len() as u32).to_le_bytes().to_vec();
        for level in levels {
            payload.extend_from_slice(&level.error.to_le_bytes());
            for range in &level.ranges {
                payload.extend_from_slice(&range.start.to_le_bytes());
                payload.extend_from_slice(&(range.end - range.start).to_le_bytes());
            }
        }
        write_section(&mut out, LEVELS_TAG, &payload);
        out
    }
}
