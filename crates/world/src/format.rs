//! The cell format and the region manifest (milestone 7, D3 and D12): our own versioned,
//! uncompressed binary files, encoded and decoded here by pure functions (this crate
//! interprets bytes and never opens files). The client, the cooker (milestone 9) and the
//! server (milestone 13) share this one reader.
//!
//! Both files start with a **magic tag** (8 bytes saying what the file is) and a **format
//! version**; every number is **little-endian** (least significant byte first). A reader
//! refuses another version instead of misreading it.
//!
//! **A cell file** (one per cell), version 1:
//!
//! | bytes | what |
//! |---|---|
//! | 8 | magic `ROLCELL\0` |
//! | 4 | format version (`u32`) |
//! | 4 + 4 | the cell's coordinate, x then z (`i32`) |
//! | 4 | samples per side of the cell (`u32`, 257) |
//! | 4 | the height step's exponent (`i32`): step = 2^exponent meters |
//! | 4 | the cell's base, in steps (`i32`): height = (base + sample) x step |
//! | 4 + 4 | the cell's lowest and highest height, in steps (`i32`), over its own samples |
//! | 8 | the source's stamp (`u64`): which generator (or editor) made it |
//!
//! then **tagged sections** until the end: a 4-byte tag, a length (`u32`) and the payload.
//! A reader skips a section it does not know or need, so later versions add sections
//! (props, navmesh) without moving the others:
//!
//! - `HGTS`, the heights: `(side + 2)^2` samples (`u16`), row by row, the cell's own with
//!   **one ring of its neighbors' samples** around them (D4), so edge normals are central
//!   differences identical in both cells;
//! - `SPLT`, the splat map: `side^2` RGBA texels, one weight per terrain layer;
//! - `PROP`, the cell's props (milestone 9, D9 (a)): a count (`u32`), then each prop's kind
//!   (`u16`, an index into the manifest's prop table), its position relative to the cell's
//!   corner (three `f32`; y is its height, written, not recomputed from the ground, so an
//!   editor or a burying depth can change it), its rotation about +y (`f32`, radians) and
//!   its uniform scale (`f32`): 22 bytes each. A prop belongs to the cell whose half-open
//!   square holds its position. Version 1 still: a reader that does not know the section
//!   skips it (the server, which needs no props before milestone 15).
//!
//! Heights use **one global step** (a power of two, 1/256 m for the test region) and an
//! **integer base per cell**: two neighbors decode their shared edge samples to exactly the
//! same heights. A (min, max) range per cell would not, and would open cracks. With 16 bits
//! a cell spans at most 65 535 steps (256 m at 1/256 m): the encoder refuses a taller one.
//!
//! **The region manifest** (one per region), version 2 (milestone 9, D9 and D17): magic
//! `ROLREGN\0`, the version, the region's extent in cells (min x and z as `i32`, width and
//! depth as `u32`), samples per side (`u32`), the spacing between samples in meters
//! (`f32`), the height step's exponent (`i32`) and the source's stamp (`u64`), then tagged
//! sections like a cell's (a reader skips the ones it does not know):
//!
//! - `LAYR`, the terrain's layers in splat channel order: a count (`u32`), then each one's
//!   key (a length `u16` and UTF-8 bytes) and its repeat length in meters (`f32`);
//! - `HRZN`, the horizon map's stride (`u32`): it takes every n-th sample of the cells;
//! - `PRPS`, the prop table (milestone 9, D9 (a)): a count (`u32`), then each prop kind's
//!   name (a length `u16` and UTF-8 bytes: its cooked files are `props/<name>.mesh`...) and
//!   its draw distance in meters (`f32`, D11 (2)); since version 3 (milestone 10) its far
//!   distance (`f32`, 0 for none); since version 4 (milestone 11) its **impostor distance**
//!   (`f32`, 0 for none): from there its props are drawn as the kind's impostor. A cell's
//!   props name kinds by their index here. Absent: no props.
//!
//! The cooker owns the region's description and writes it here; the client reads it instead
//! of keeping constants of its own. Every cell's header is checked against the manifest.

use std::fmt;

use glam::Vec2;

use super::grid::{CellCoord, CellRect, RegionGrid};
use super::heightmap::{Heightmap, HeightmapError};

/// The cell format's version this crate reads and writes.
pub const CELL_FORMAT_VERSION: u32 = 1;
/// The region manifest's version this crate reads and writes.
pub const MANIFEST_FORMAT_VERSION: u32 = 4;

const CELL_MAGIC: &[u8; 8] = b"ROLCELL\0";
const MANIFEST_MAGIC: &[u8; 8] = b"ROLREGN\0";
const HEIGHTS_TAG: [u8; 4] = *b"HGTS";
const SPLAT_TAG: [u8; 4] = *b"SPLT";
const LAYERS_TAG: [u8; 4] = *b"LAYR";
const HORIZON_TAG: [u8; 4] = *b"HRZN";
const PROPS_TAG: [u8; 4] = *b"PROP";
const PROP_KINDS_TAG: [u8; 4] = *b"PRPS";
/// A prop in the `PROP` section: kind (2), position (12), rotation (4), scale (4).
const PROP_BYTES: usize = 22;
/// RGBA: one weight per terrain layer.
pub const SPLAT_CHANNELS: usize = 4;

/// The size of the cell header, in bytes: what a reader needs to check a cell without
/// reading its sections.
pub const CELL_HEADER_SIZE: usize = 48;

/// The height step, a power of two meters: `2^exponent`. Built from its exponent, so
/// every height `(base + sample) * step` is exact in `f32` by construction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeightStep(i32);

impl HeightStep {
    /// The exponents allowed: from about a micrometer to 64 m.
    pub const EXPONENTS: std::ops::RangeInclusive<i32> = -20..=6;

    /// `2^exponent` meters, or `None` outside [`Self::EXPONENTS`].
    pub fn new(exponent: i32) -> Option<Self> {
        Self::EXPONENTS
            .contains(&exponent)
            .then_some(Self(exponent))
    }

    pub fn exponent(self) -> i32 {
        self.0
    }

    /// The step in meters: the float whose exponent bits are this one's and whose
    /// mantissa is 0, exactly a power of two.
    pub fn meters(self) -> f32 {
        f32::from_bits(((127 + self.0) as u32) << 23)
    }

    /// A height given in steps, in meters: exact while `|steps| < 2^24`.
    pub fn height(self, steps: i32) -> f32 {
        steps as f32 * self.meters()
    }
}

/// Why bytes are not a valid cell or manifest, or a cell does not belong to its region.
#[derive(Debug, Clone, PartialEq)]
pub enum FormatError {
    /// The file does not start with the expected magic tag.
    BadMagic {
        expected: &'static str,
        found: Vec<u8>,
    },
    UnsupportedVersion {
        what: &'static str,
        found: u32,
        supported: u32,
    },
    /// The bytes end before `what` does.
    Truncated {
        what: &'static str,
        needed: usize,
        available: usize,
    },
    /// A section says it is longer than what is left of the file.
    SectionPastEnd {
        tag: [u8; 4],
        length: usize,
        available: usize,
    },
    /// A section's payload has the wrong size for the cell's samples.
    SectionSize {
        section: &'static str,
        expected: usize,
        found: usize,
    },
    MissingSection(&'static str),
    /// The file holds another cell than the one asked for.
    WrongCell {
        expected: CellCoord,
        found: CellCoord,
    },
    BadSamplesPerSide(u32),
    BadStep(i32),
    BadSpacing(f32),
    /// The header's lowest and highest heights are not its samples' (in steps).
    HeightRange {
        header: (i32, i32),
        samples: (i32, i32),
    },
    /// A decoded height is too large to be exact in `f32`.
    HeightOutOfRange {
        steps: i64,
    },
    BadLayerKey {
        index: usize,
    },
    /// A terrain layer's repeat length is not a positive number of meters.
    BadRepeatLength {
        index: usize,
        meters: f32,
    },
    /// A section ends before its contents do, or holds more than they need.
    SectionLength {
        section: &'static str,
    },
    /// A cell's prop that cannot be: a bad value, a kind past the region's prop table, a
    /// position outside the cell.
    BadProp {
        index: usize,
        reason: String,
    },
    /// A prop kind of the manifest's table that cannot be.
    BadPropKind {
        index: usize,
        reason: String,
    },
    /// A cell's header disagrees with its region's manifest.
    Disagrees {
        field: &'static str,
        cell: String,
        manifest: String,
    },
    OutsideRegion {
        cell: CellCoord,
        extent: CellRect,
    },
    /// A horizon map's header describes no grid, or one too large to hold.
    BadHorizonGrid {
        width: u32,
        depth: u32,
        squares_per_cell: u32,
    },
    /// A horizon map's stride (the cells' samples between two of its samples) is 0.
    BadStride(u32),
    /// A horizon map's header disagrees with its region's manifest.
    HorizonDisagrees {
        field: &'static str,
        horizon: String,
        manifest: String,
    },
}

fn tag_text(tag: [u8; 4]) -> String {
    tag.iter()
        .map(|&byte| {
            if byte.is_ascii_graphic() {
                char::from(byte).to_string()
            } else {
                format!("\\x{byte:02x}")
            }
        })
        .collect()
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadMagic { expected, found } => write!(
                f,
                "not a {expected} file: it starts with {:?}",
                String::from_utf8_lossy(found)
            ),
            Self::UnsupportedVersion {
                what,
                found,
                supported,
            } => write!(
                f,
                "{what} format version {found} is not supported (this reader knows version \
                 {supported})"
            ),
            Self::Truncated {
                what,
                needed,
                available,
            } => write!(
                f,
                "the file is truncated: {what} needs {needed} bytes, only {available} are left"
            ),
            Self::SectionPastEnd {
                tag,
                length,
                available,
            } => write!(
                f,
                "section {} says it has {length} bytes, only {available} are left in the file",
                tag_text(*tag)
            ),
            Self::SectionSize {
                section,
                expected,
                found,
            } => write!(
                f,
                "the {section} section has {found} bytes, its samples need {expected}"
            ),
            Self::MissingSection(section) => write!(f, "the file has no {section} section"),
            Self::WrongCell { expected, found } => write!(
                f,
                "the file holds cell {found}, cell {expected} was asked for"
            ),
            Self::BadSamplesPerSide(side) => write!(
                f,
                "a cell has at least 2 samples per side, the header says {side}"
            ),
            Self::BadStep(exponent) => write!(
                f,
                "the height step 2^{exponent} m is outside the allowed exponents {:?}",
                HeightStep::EXPONENTS
            ),
            Self::BadSpacing(spacing) => write!(
                f,
                "the spacing between samples must be a positive number of meters, got {spacing}"
            ),
            Self::HeightRange { header, samples } => write!(
                f,
                "the header's height range {header:?} (in steps) does not match its heights, \
                 {samples:?}"
            ),
            Self::HeightOutOfRange { steps } => write!(
                f,
                "a height of {steps} steps is too large to be exact in a 32-bit float"
            ),
            Self::BadLayerKey { index } => write!(f, "layer key {index} is not valid UTF-8"),
            Self::BadRepeatLength { index, meters } => write!(
                f,
                "layer {index} repeats every {meters} m: a repeat length is a positive number \
                 of meters"
            ),
            Self::SectionLength { section } => {
                write!(
                    f,
                    "the {section} section's length does not match its contents"
                )
            }
            Self::BadProp { index, reason } => write!(f, "prop {index}: {reason}"),
            Self::BadPropKind { index, reason } => write!(f, "prop kind {index}: {reason}"),
            Self::Disagrees {
                field,
                cell,
                manifest,
            } => write!(
                f,
                "the cell's {field} is {cell}, its region's manifest says {manifest}"
            ),
            Self::OutsideRegion { cell, extent } => write!(
                f,
                "cell {cell} is outside its region, cells {} to {} (excluded)",
                extent.min, extent.max
            ),
            Self::BadHorizonGrid {
                width,
                depth,
                squares_per_cell,
            } => write!(
                f,
                "a horizon map covers 1 to {} cells per side with 1 to {} squares per cell, \
                 the header says {width} x {depth} cells of {squares_per_cell} squares",
                crate::horizon::MAX_CELLS_PER_SIDE,
                crate::horizon::MAX_SQUARES_PER_CELL
            ),
            Self::BadStride(stride) => write!(
                f,
                "a horizon map takes every n-th sample of the cells, n at least 1; the header \
                 says {stride}"
            ),
            Self::HorizonDisagrees {
                field,
                horizon,
                manifest,
            } => write!(
                f,
                "the horizon map's {field} is {horizon}, its region's manifest says {manifest}"
            ),
        }
    }
}

impl std::error::Error for FormatError {}

/// Why a cell cannot be encoded.
#[derive(Debug, Clone, PartialEq)]
pub enum CellEncodeError {
    /// Its heights span more than 16 bits of steps.
    TooTall {
        span_meters: f32,
        limit_meters: f32,
    },
    /// Its heights are too far from 0 to be exact in `f32`.
    TooHigh {
        steps: i32,
    },
    SampleCount {
        expected: usize,
        found: usize,
    },
    SplatSize {
        expected: usize,
        found: usize,
    },
    BadSamplesPerSide(u32),
    /// A prop with a value that is not finite or a scale that is not positive.
    BadProp {
        index: usize,
    },
}

impl fmt::Display for CellEncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooTall {
                span_meters,
                limit_meters,
            } => write!(
                f,
                "the cell's heights span {span_meters} m, more than the {limit_meters} m 16-bit \
                 samples hold at this step"
            ),
            Self::TooHigh { steps } => write!(
                f,
                "a height of {steps} steps is too far from 0 to be exact in a 32-bit float"
            ),
            Self::SampleCount { expected, found } => write!(
                f,
                "the cell needs {expected} heights with its border, {found} were given"
            ),
            Self::SplatSize { expected, found } => write!(
                f,
                "the cell's splat map needs {expected} bytes, {found} were given"
            ),
            Self::BadSamplesPerSide(side) => {
                write!(f, "a cell has at least 2 samples per side, got {side}")
            }
            Self::BadProp { index } => write!(
                f,
                "prop {index} has a value that is not finite or a scale that is not positive"
            ),
        }
    }
}

impl std::error::Error for CellEncodeError {}

/// Heights in steps must stay within this of 0 so `steps as f32` is exact.
pub(crate) const EXACT_STEPS: i64 = 1 << 24;

/// Reads little-endian numbers from bytes, naming what is missing when they end.
pub(crate) struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    pub(crate) fn left(&self) -> usize {
        self.bytes.len() - self.at
    }

    pub(crate) fn take(
        &mut self,
        count: usize,
        what: &'static str,
    ) -> Result<&'a [u8], FormatError> {
        if self.left() < count {
            return Err(FormatError::Truncated {
                what,
                needed: count,
                available: self.left(),
            });
        }
        let taken = &self.bytes[self.at..self.at + count];
        self.at += count;
        Ok(taken)
    }

    pub(crate) fn array<const N: usize>(
        &mut self,
        what: &'static str,
    ) -> Result<[u8; N], FormatError> {
        let mut array = [0; N];
        array.copy_from_slice(self.take(N, what)?);
        Ok(array)
    }

    fn u16(&mut self, what: &'static str) -> Result<u16, FormatError> {
        Ok(u16::from_le_bytes(self.array(what)?))
    }

    pub(crate) fn u32(&mut self, what: &'static str) -> Result<u32, FormatError> {
        Ok(u32::from_le_bytes(self.array(what)?))
    }

    pub(crate) fn i32(&mut self, what: &'static str) -> Result<i32, FormatError> {
        Ok(i32::from_le_bytes(self.array(what)?))
    }

    pub(crate) fn u64(&mut self, what: &'static str) -> Result<u64, FormatError> {
        Ok(u64::from_le_bytes(self.array(what)?))
    }

    fn f32(&mut self, what: &'static str) -> Result<f32, FormatError> {
        Ok(f32::from_le_bytes(self.array(what)?))
    }

    /// The next tagged section: its tag and its payload, refused if it runs past the end.
    pub(crate) fn section(&mut self) -> Result<([u8; 4], &'a [u8]), FormatError> {
        let tag = self.array::<4>("a section's tag")?;
        let length = self.u32("a section's length")? as usize;
        if length > self.left() {
            return Err(FormatError::SectionPastEnd {
                tag,
                length,
                available: self.left(),
            });
        }
        Ok((tag, self.take(length, "a section")?))
    }

    /// Refuses bytes left over after a section's contents.
    pub(crate) fn end(&self, section: &'static str) -> Result<(), FormatError> {
        if self.left() == 0 {
            Ok(())
        } else {
            Err(FormatError::SectionLength { section })
        }
    }

    /// The magic tag and the version, checked.
    pub(crate) fn preamble(
        &mut self,
        magic: &'static [u8; 8],
        what: &'static str,
        supported: u32,
    ) -> Result<(), FormatError> {
        let found = self.take(magic.len().min(self.left()), "the magic tag")?;
        if found != magic {
            return Err(FormatError::BadMagic {
                expected: what,
                found: found.to_vec(),
            });
        }
        let version = self.u32("the format version")?;
        if version != supported {
            return Err(FormatError::UnsupportedVersion {
                what,
                found: version,
                supported,
            });
        }
        Ok(())
    }
}

/// A cell's header: what a reader checks before using the cell's sections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellHeader {
    pub coord: CellCoord,
    /// Samples per side of the cell itself (257), without the border.
    pub samples_per_side: u32,
    pub step: HeightStep,
    /// The height of sample 0, in steps.
    pub base: i32,
    /// The lowest and highest heights of the cell's own samples, in steps: the cell's box
    /// without reading its heights.
    pub min_height: i32,
    pub max_height: i32,
    /// Which source made the cell (a generator's version and seed today).
    pub source: u64,
}

impl CellHeader {
    /// The lowest and highest heights, in meters.
    pub fn height_range(&self) -> (f32, f32) {
        (
            self.step.height(self.min_height),
            self.step.height(self.max_height),
        )
    }

    /// Reads only the header of a cell file (its first [`CELL_HEADER_SIZE`] bytes).
    pub fn decode(bytes: &[u8]) -> Result<Self, FormatError> {
        let mut reader = Reader::new(bytes);
        Self::read(&mut reader)
    }

    fn read(reader: &mut Reader<'_>) -> Result<Self, FormatError> {
        reader.preamble(CELL_MAGIC, "cell", CELL_FORMAT_VERSION)?;
        let coord = CellCoord::new(reader.i32("the cell's x")?, reader.i32("the cell's z")?);
        let samples_per_side = reader.u32("samples per side")?;
        if !(2..=1 << 14).contains(&samples_per_side) {
            return Err(FormatError::BadSamplesPerSide(samples_per_side));
        }
        let exponent = reader.i32("the height step")?;
        let step = HeightStep::new(exponent).ok_or(FormatError::BadStep(exponent))?;
        Ok(Self {
            coord,
            samples_per_side,
            step,
            base: reader.i32("the cell's base")?,
            min_height: reader.i32("the lowest height")?,
            max_height: reader.i32("the highest height")?,
            source: reader.u64("the source's stamp")?,
        })
    }

    fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(CELL_MAGIC);
        out.extend_from_slice(&CELL_FORMAT_VERSION.to_le_bytes());
        for value in [
            self.coord.x,
            self.coord.z,
            self.samples_per_side as i32,
            self.step.exponent(),
            self.base,
            self.min_height,
            self.max_height,
        ] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(&self.source.to_le_bytes());
    }
}

/// One prop placed in a cell (milestone 9, D9 (a)): its kind (an index into the region's
/// prop table), its position relative to the cell's corner (y is its height), its rotation
/// about +y in radians and its uniform scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Prop {
    pub kind: u16,
    pub position: [f32; 3],
    pub yaw: f32,
    pub scale: f32,
}

/// Which of a cell file's optional sections a reader wants (the heights it always reads):
/// the client draws the splat map and the props; the server needs neither before milestone
/// 15.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sections {
    pub splat: bool,
    pub props: bool,
}

impl Sections {
    pub const ALL: Self = Self {
        splat: true,
        props: true,
    };
    /// The heights only.
    pub const GROUND: Self = Self {
        splat: false,
        props: false,
    };
}

/// One cell of a region as its file stores it: its header, its 16-bit heights with the
/// border, its splat map and its props (a reader may leave them out).
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    header: CellHeader,
    /// `(side + 2)^2` samples, row by row, the border included.
    samples: Vec<u16>,
    /// `side^2` RGBA texels, if present.
    splat: Option<Vec<u8>>,
    /// The props placed in the cell, if the file has them and the reader wanted them.
    props: Option<Vec<Prop>>,
}

impl Cell {
    /// A cell from its heights given **in steps** (`(side + 2)^2` of them, the one-sample
    /// border included, row by row), with the base chosen as the lowest of them. Refuses
    /// heights spanning more than 16 bits of steps, and a splat map of the wrong size.
    pub fn from_steps(
        coord: CellCoord,
        samples_per_side: u32,
        step: HeightStep,
        source: u64,
        steps: &[i32],
        splat: Option<Vec<u8>>,
    ) -> Result<Self, CellEncodeError> {
        if samples_per_side < 2 {
            return Err(CellEncodeError::BadSamplesPerSide(samples_per_side));
        }
        let side = samples_per_side as usize;
        let outer = side + 2;
        if steps.len() != outer * outer {
            return Err(CellEncodeError::SampleCount {
                expected: outer * outer,
                found: steps.len(),
            });
        }
        if let Some(splat) = &splat
            && splat.len() != side * side * SPLAT_CHANNELS
        {
            return Err(CellEncodeError::SplatSize {
                expected: side * side * SPLAT_CHANNELS,
                found: splat.len(),
            });
        }
        if let Some(&far) = steps.iter().find(|&&s| i64::from(s).abs() >= EXACT_STEPS) {
            return Err(CellEncodeError::TooHigh { steps: far });
        }
        let low = steps.iter().copied().min().unwrap_or(0);
        let high = steps.iter().copied().max().unwrap_or(0);
        if i64::from(high) - i64::from(low) > i64::from(u16::MAX) {
            return Err(CellEncodeError::TooTall {
                span_meters: step.height(high - low),
                limit_meters: step.height(i32::from(u16::MAX)),
            });
        }
        let samples = steps.iter().map(|&s| (s - low) as u16).collect();
        let core = (1..=side).flat_map(|j| steps[j * outer + 1..j * outer + 1 + side].iter());
        let (min_height, max_height) =
            core.fold((i32::MAX, i32::MIN), |(a, b), &s| (a.min(s), b.max(s)));
        Ok(Self {
            header: CellHeader {
                coord,
                samples_per_side,
                step,
                base: low,
                min_height,
                max_height,
                source,
            },
            samples,
            splat,
            props: None,
        })
    }

    /// The same cell with its props (each refused if it is not finite or its scale is not
    /// positive).
    pub fn with_props(mut self, props: Vec<Prop>) -> Result<Self, CellEncodeError> {
        if let Some(index) = props.iter().position(|prop| !prop_is_valid(prop)) {
            return Err(CellEncodeError::BadProp { index });
        }
        self.props = Some(props);
        Ok(self)
    }

    /// The props placed in the cell, if it has them.
    pub fn props(&self) -> Option<&[Prop]> {
        self.props.as_deref()
    }

    /// Takes the props out of the cell.
    pub fn take_props(&mut self) -> Option<Vec<Prop>> {
        self.props.take()
    }

    pub fn header(&self) -> &CellHeader {
        &self.header
    }

    /// The 16-bit samples with the border, row by row (`side + 2` per row).
    pub fn samples(&self) -> &[u16] {
        &self.samples
    }

    /// The splat map's RGBA texels, `side` per row, if the cell has one.
    pub fn splat(&self) -> Option<&[u8]> {
        self.splat.as_deref()
    }

    /// Takes the splat map out of the cell.
    pub fn take_splat(&mut self) -> Option<Vec<u8>> {
        self.splat.take()
    }

    /// Every height with the border, in meters, row by row: `(base + sample) * step`.
    pub fn bordered_heights(&self) -> Vec<f32> {
        let step = self.header.step;
        self.samples
            .iter()
            .map(|&sample| step.height(self.header.base + i32::from(sample)))
            .collect()
    }

    /// The cell's ground as a heightmap with its border, `spacing` meters between samples,
    /// its first sample at `corner`.
    pub fn heightmap(&self, spacing: f32, corner: Vec2) -> Result<Heightmap, HeightmapError> {
        Heightmap::with_border(
            self.header.samples_per_side,
            spacing,
            corner,
            self.bordered_heights(),
        )
    }

    /// The cell's ground **without its border**: only the `side` x `side` core heights, as the
    /// server keeps them (milestone 13, D4 (a)). The border serves only the edge samples' vertex
    /// normals (lighting, [`Heightmap::sample_normal`]); `height`, `gradient` and the raycast
    /// read the core, so they answer bit for bit as [`Cell::heightmap`]'s, in half the memory
    /// (about 258 KiB a cell instead of 520).
    pub fn core_heightmap(&self, spacing: f32, corner: Vec2) -> Result<Heightmap, HeightmapError> {
        let side = self.header.samples_per_side as usize;
        let outer = side + 2;
        let step = self.header.step;
        let core = (1..=side)
            .flat_map(|j| self.samples[j * outer + 1..j * outer + 1 + side].iter())
            .map(|&sample| step.height(self.header.base + i32::from(sample)))
            .collect();
        Heightmap::new(
            self.header.samples_per_side,
            self.header.samples_per_side,
            spacing,
            corner,
            core,
        )
    }

    /// The cell's file.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(
            CELL_HEADER_SIZE
                + 8
                + self.samples.len() * 2
                + self.splat.as_ref().map_or(0, |splat| 8 + splat.len()),
        );
        self.header.write(&mut out);
        let heights: Vec<u8> = self.samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        write_section(&mut out, HEIGHTS_TAG, &heights);
        if let Some(splat) = &self.splat {
            write_section(&mut out, SPLAT_TAG, splat);
        }
        if let Some(props) = &self.props {
            let mut payload = Vec::with_capacity(4 + props.len() * PROP_BYTES);
            let count = u32::try_from(props.len()).expect("fewer than 2^32 props");
            payload.extend_from_slice(&count.to_le_bytes());
            for prop in props {
                payload.extend_from_slice(&prop.kind.to_le_bytes());
                for value in prop.position.iter().chain([&prop.yaw, &prop.scale]) {
                    payload.extend_from_slice(&value.to_le_bytes());
                }
            }
            write_section(&mut out, PROPS_TAG, &payload);
        }
        out
    }

    /// Reads a cell file that should hold cell `expected`, with the optional sections
    /// `sections` asks for (the others are skipped). Bad bytes are an error naming what is
    /// wrong.
    pub fn decode(
        bytes: &[u8],
        expected: CellCoord,
        sections: Sections,
    ) -> Result<Self, FormatError> {
        let mut reader = Reader::new(bytes);
        let header = CellHeader::read(&mut reader)?;
        if header.coord != expected {
            return Err(FormatError::WrongCell {
                expected,
                found: header.coord,
            });
        }
        let side = header.samples_per_side as usize;
        let outer = side + 2;
        let (mut samples, mut splat, mut props) = (None, None, None);
        while reader.left() > 0 {
            let tag = reader.array::<4>("a section's tag")?;
            let length = reader.u32("a section's length")? as usize;
            if length > reader.left() {
                return Err(FormatError::SectionPastEnd {
                    tag,
                    length,
                    available: reader.left(),
                });
            }
            let payload = reader.take(length, "a section")?;
            match tag {
                HEIGHTS_TAG => {
                    let expected = outer * outer * 2;
                    if payload.len() != expected {
                        return Err(FormatError::SectionSize {
                            section: "heights",
                            expected,
                            found: payload.len(),
                        });
                    }
                    samples = Some(
                        payload
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|&pair| u16::from_le_bytes(pair))
                            .collect::<Vec<u16>>(),
                    );
                }
                PROPS_TAG if sections.props => props = Some(read_props(payload)?),
                SPLAT_TAG if sections.splat => {
                    let expected = side * side * SPLAT_CHANNELS;
                    if payload.len() != expected {
                        return Err(FormatError::SectionSize {
                            section: "splat map",
                            expected,
                            found: payload.len(),
                        });
                    }
                    splat = Some(payload.to_vec());
                }
                // a section this reader does not need: skipped
                _ => {}
            }
        }
        let samples = samples.ok_or(FormatError::MissingSection("heights"))?;
        // the decoded heights stay exact, and the header's range is the samples'
        // in i64: the base comes from the file, and a sum in i32 could overflow
        for steps in [
            i64::from(header.base),
            i64::from(header.base) + i64::from(u16::MAX),
        ] {
            if steps.abs() >= EXACT_STEPS {
                return Err(FormatError::HeightOutOfRange { steps });
            }
        }
        let core = (1..=side).flat_map(|j| samples[j * outer + 1..j * outer + 1 + side].iter());
        let (low, high) = core.fold((u16::MAX, 0), |(a, b), &s| (a.min(s), b.max(s)));
        let range = (header.base + i32::from(low), header.base + i32::from(high));
        if range != (header.min_height, header.max_height) {
            return Err(FormatError::HeightRange {
                header: (header.min_height, header.max_height),
                samples: range,
            });
        }
        Ok(Self {
            header,
            samples,
            splat,
            props,
        })
    }
}

fn prop_is_valid(prop: &Prop) -> bool {
    prop.position
        .iter()
        .chain([&prop.yaw, &prop.scale])
        .all(|v| v.is_finite())
        && prop.scale > 0.0
}

/// The props of a `PROP` section.
fn read_props(payload: &[u8]) -> Result<Vec<Prop>, FormatError> {
    let mut reader = Reader::new(payload);
    let count = reader.u32("the prop count")? as usize;
    let expected = 4 + count * PROP_BYTES;
    if payload.len() != expected {
        return Err(FormatError::SectionSize {
            section: "props",
            expected,
            found: payload.len(),
        });
    }
    let mut props = Vec::with_capacity(count);
    for index in 0..count {
        let prop = Prop {
            kind: reader.u16("a prop's kind")?,
            position: [
                reader.f32("a prop's position")?,
                reader.f32("a prop's position")?,
                reader.f32("a prop's position")?,
            ],
            yaw: reader.f32("a prop's rotation")?,
            scale: reader.f32("a prop's scale")?,
        };
        if !prop_is_valid(&prop) {
            return Err(FormatError::BadProp {
                index,
                reason: "a value is not finite, or its scale is not positive".to_owned(),
            });
        }
        props.push(prop);
    }
    Ok(props)
}

pub(crate) fn write_section(out: &mut Vec<u8>, tag: [u8; 4], payload: &[u8]) {
    out.extend_from_slice(&tag);
    let length = u32::try_from(payload.len()).expect("a section is smaller than 4 GiB");
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(payload);
}

/// A region's manifest (D12): what every cell of the region shares, and which cells exist.
#[derive(Debug, Clone, PartialEq)]
pub struct RegionManifest {
    pub extent: CellRect,
    /// Samples per side of a cell (257).
    pub samples_per_side: u32,
    /// Meters between samples (1).
    pub spacing: f32,
    /// The global height step.
    pub step: HeightStep,
    /// Which source made the cells: a cell with another stamp is out of date.
    pub source: u64,
    /// The terrain's layers, in splat channel order.
    pub layers: Vec<TerrainLayer>,
    /// The horizon map takes every n-th sample of the cells.
    pub horizon_stride: u32,
    /// The prop kinds the cells' props name by index (milestone 9).
    pub prop_kinds: Vec<PropKind>,
}

/// One prop kind of a region's table (milestone 9): its name (its cooked files are
/// `props/<name>.mesh` and its materials) and how far from the eye its props are drawn from
/// their cells (the near path); since milestone 10 (manifest version 3), whether it has a
/// **far representation** and how far it reaches: its props are drawn from the region's far
/// props beyond (`None`: they end at the draw distance); since milestone 11 (manifest version
/// 4), whether it has an **impostor** and from how far its props are drawn as it (`None`:
/// always as its mesh).
#[derive(Debug, Clone, PartialEq)]
pub struct PropKind {
    pub name: String,
    pub draw_distance: f32,
    pub far_distance: Option<f32>,
    pub impostor_distance: Option<f32>,
}

/// One terrain layer as the manifest describes it: its color texture's asset key and how
/// many meters its texture covers before it repeats (a cell's side is a multiple of it, so
/// the tiling continues across cells).
#[derive(Debug, Clone, PartialEq)]
pub struct TerrainLayer {
    pub key: String,
    pub repeat_length: f32,
}

impl RegionManifest {
    /// The side of a cell, in meters.
    pub fn cell_size(&self) -> f32 {
        (self.samples_per_side - 1) as f32 * self.spacing
    }

    pub fn grid(&self) -> RegionGrid {
        RegionGrid {
            extent: self.extent,
            cell_size: self.cell_size(),
        }
    }

    /// Whether a cell's header belongs to this region: inside it, with its samples, step
    /// and source.
    pub fn check(&self, header: &CellHeader) -> Result<(), FormatError> {
        if !self.extent.contains(header.coord) {
            return Err(FormatError::OutsideRegion {
                cell: header.coord,
                extent: self.extent,
            });
        }
        let disagrees = |field, cell: String, manifest: String| {
            Err(FormatError::Disagrees {
                field,
                cell,
                manifest,
            })
        };
        if header.samples_per_side != self.samples_per_side {
            return disagrees(
                "samples per side",
                header.samples_per_side.to_string(),
                self.samples_per_side.to_string(),
            );
        }
        if header.step != self.step {
            return disagrees(
                "height step",
                format!("2^{} m", header.step.exponent()),
                format!("2^{} m", self.step.exponent()),
            );
        }
        if header.source != self.source {
            return disagrees(
                "source stamp",
                format!("{:#x}", header.source),
                format!("{:#x}", self.source),
            );
        }
        Ok(())
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(MANIFEST_MAGIC);
        out.extend_from_slice(&MANIFEST_FORMAT_VERSION.to_le_bytes());
        out.extend_from_slice(&self.extent.min.x.to_le_bytes());
        out.extend_from_slice(&self.extent.min.z.to_le_bytes());
        out.extend_from_slice(&self.extent.width().to_le_bytes());
        out.extend_from_slice(&self.extent.depth().to_le_bytes());
        out.extend_from_slice(&self.samples_per_side.to_le_bytes());
        out.extend_from_slice(&self.spacing.to_le_bytes());
        out.extend_from_slice(&self.step.exponent().to_le_bytes());
        out.extend_from_slice(&self.source.to_le_bytes());
        let mut layers = Vec::new();
        let count = u32::try_from(self.layers.len()).expect("fewer than 2^32 layers");
        layers.extend_from_slice(&count.to_le_bytes());
        for layer in &self.layers {
            let length =
                u16::try_from(layer.key.len()).expect("a layer key is shorter than 64 KiB");
            layers.extend_from_slice(&length.to_le_bytes());
            layers.extend_from_slice(layer.key.as_bytes());
            layers.extend_from_slice(&layer.repeat_length.to_le_bytes());
        }
        write_section(&mut out, LAYERS_TAG, &layers);
        write_section(&mut out, HORIZON_TAG, &self.horizon_stride.to_le_bytes());
        if !self.prop_kinds.is_empty() {
            let count = u32::try_from(self.prop_kinds.len()).expect("fewer than 2^32 kinds");
            let mut kinds = count.to_le_bytes().to_vec();
            for kind in &self.prop_kinds {
                let length = u16::try_from(kind.name.len()).expect("a kind's name is short");
                kinds.extend_from_slice(&length.to_le_bytes());
                kinds.extend_from_slice(kind.name.as_bytes());
                kinds.extend_from_slice(&kind.draw_distance.to_le_bytes());
                // 0: no far representation, no impostor
                kinds.extend_from_slice(&kind.far_distance.unwrap_or(0.0).to_le_bytes());
                kinds.extend_from_slice(&kind.impostor_distance.unwrap_or(0.0).to_le_bytes());
            }
            write_section(&mut out, PROP_KINDS_TAG, &kinds);
        }
        out
    }

    /// Whether a cell's props belong to this region: every kind in its prop table, every
    /// position inside the cell (relative to its corner, the half-open square).
    pub fn check_props(&self, props: &[Prop]) -> Result<(), FormatError> {
        let side = self.cell_size();
        for (index, prop) in props.iter().enumerate() {
            if usize::from(prop.kind) >= self.prop_kinds.len() {
                return Err(FormatError::BadProp {
                    index,
                    reason: format!(
                        "its kind {} is past the region's {} prop kinds",
                        prop.kind,
                        self.prop_kinds.len()
                    ),
                });
            }
            let [x, _, z] = prop.position;
            if !((0.0..side).contains(&x) && (0.0..side).contains(&z)) {
                return Err(FormatError::BadProp {
                    index,
                    reason: format!("its position ({x}, {z}) is outside the cell's {side} m"),
                });
            }
        }
        Ok(())
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, FormatError> {
        let mut reader = Reader::new(bytes);
        reader.preamble(MANIFEST_MAGIC, "region manifest", MANIFEST_FORMAT_VERSION)?;
        let min = CellCoord::new(reader.i32("the extent's x")?, reader.i32("the extent's z")?);
        let (width, depth) = (
            reader.u32("the extent's width")?,
            reader.u32("the extent's depth")?,
        );
        let samples_per_side = reader.u32("samples per side")?;
        if !(2..=1 << 14).contains(&samples_per_side) {
            return Err(FormatError::BadSamplesPerSide(samples_per_side));
        }
        let spacing = reader.f32("the spacing")?;
        if !(spacing.is_finite() && spacing > 0.0) {
            return Err(FormatError::BadSpacing(spacing));
        }
        let exponent = reader.i32("the height step")?;
        let step = HeightStep::new(exponent).ok_or(FormatError::BadStep(exponent))?;
        let source = reader.u64("the source's stamp")?;
        let (mut layers, mut horizon_stride, mut prop_kinds) = (None, None, Vec::new());
        while reader.left() > 0 {
            let (tag, payload) = reader.section()?;
            let mut section = Reader::new(payload);
            match tag {
                LAYERS_TAG => {
                    layers = Some(read_layers(&mut section)?);
                    section.end("layers")?;
                }
                HORIZON_TAG => {
                    let stride = section.u32("the horizon map's stride")?;
                    if stride == 0 {
                        return Err(FormatError::BadStride(stride));
                    }
                    section.end("horizon")?;
                    horizon_stride = Some(stride);
                }
                PROP_KINDS_TAG => {
                    prop_kinds = read_prop_kinds(&mut section)?;
                    section.end("prop kinds")?;
                }
                // a section this reader does not need: skipped
                _ => {}
            }
        }
        let width = i32::try_from(width).unwrap_or(i32::MAX);
        let depth = i32::try_from(depth).unwrap_or(i32::MAX);
        Ok(Self {
            extent: CellRect {
                min,
                max: CellCoord::new(min.x.saturating_add(width), min.z.saturating_add(depth)),
            },
            samples_per_side,
            spacing,
            step,
            source,
            layers: layers.ok_or(FormatError::MissingSection("layers"))?,
            horizon_stride: horizon_stride.ok_or(FormatError::MissingSection("horizon"))?,
            prop_kinds,
        })
    }
}

/// The prop kinds of a manifest's `PRPS` section.
fn read_prop_kinds(reader: &mut Reader<'_>) -> Result<Vec<PropKind>, FormatError> {
    let count = reader.u32("the prop kind count")? as usize;
    let mut kinds = Vec::new();
    for index in 0..count {
        let length = usize::from(reader.u16("a prop kind's name length")?);
        let name = std::str::from_utf8(reader.take(length, "a prop kind's name")?)
            .map_err(|_| FormatError::BadPropKind {
                index,
                reason: "its name is not valid UTF-8".to_owned(),
            })?
            .to_owned();
        let draw_distance = reader.f32("a prop kind's draw distance")?;
        if draw_distance.is_nan() || draw_distance <= 0.0 {
            return Err(FormatError::BadPropKind {
                index,
                reason: format!("its draw distance {draw_distance} m is not positive"),
            });
        }
        let far = reader.f32("a prop kind's far distance")?;
        let far_distance = if far == 0.0 {
            None
        } else if far.is_finite() && far >= draw_distance {
            Some(far)
        } else {
            return Err(FormatError::BadPropKind {
                index,
                reason: format!(
                    "its far distance {far} m is not 0 (none) nor at least its draw distance \
                     {draw_distance} m"
                ),
            });
        };
        let impostor = reader.f32("a prop kind's impostor distance")?;
        let impostor_distance = if impostor == 0.0 {
            None
        } else if impostor.is_finite() && impostor > 0.0 && impostor <= draw_distance {
            // within the near (draw) distance: the near path cross-fades from the mesh, and
            // every far cell lies beyond it (milestone 11, scope item 7)
            Some(impostor)
        } else {
            return Err(FormatError::BadPropKind {
                index,
                reason: format!(
                    "its impostor distance {impostor} m is not 0 (none) nor between 0 and its \
                     draw distance, {draw_distance} m"
                ),
            });
        };
        kinds.push(PropKind {
            name,
            draw_distance,
            far_distance,
            impostor_distance,
        });
    }
    Ok(kinds)
}

/// The terrain layers of a manifest's `LAYR` section.
fn read_layers(reader: &mut Reader<'_>) -> Result<Vec<TerrainLayer>, FormatError> {
    let count = reader.u32("the layer count")? as usize;
    let mut layers = Vec::new();
    for index in 0..count {
        let length = usize::from(reader.u16("a layer key's length")?);
        let key = reader.take(length, "a layer key")?;
        let key = std::str::from_utf8(key).map_err(|_| FormatError::BadLayerKey { index })?;
        let repeat_length = reader.f32("a layer's repeat length")?;
        if !(repeat_length.is_finite() && repeat_length > 0.0) {
            return Err(FormatError::BadRepeatLength {
                index,
                meters: repeat_length,
            });
        }
        layers.push(TerrainLayer {
            key: key.to_owned(),
            repeat_length,
        });
    }
    Ok(layers)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: i32 = -8;

    fn step() -> HeightStep {
        HeightStep::new(STEP).expect("valid")
    }

    /// A small cell (3 samples per side, 5 x 5 with its border) with known heights.
    fn small(coord: CellCoord) -> Cell {
        let steps: Vec<i32> = (0..25).map(|index| index * 300 - 2_000).collect();
        let splat: Vec<u8> = (0..36).collect();
        Cell::from_steps(coord, 3, step(), 0xABCD, &steps, Some(splat)).expect("valid")
    }

    #[test]
    fn the_step_is_an_exact_power_of_two() {
        assert_eq!(step().meters(), 1.0 / 256.0);
        assert_eq!(HeightStep::new(0).expect("valid").meters(), 1.0);
        assert_eq!(HeightStep::new(3).expect("valid").meters(), 8.0);
        assert_eq!(
            HeightStep::new(-20).expect("valid").meters(),
            2f32.powi(-20)
        );
        assert_eq!(HeightStep::new(7), None);
        // the test region's step decodes height 0 exactly
        assert_eq!(step().height(0), 0.0);
        assert_eq!(step().height(-16_384), -64.0);
    }

    #[test]
    fn a_small_cell_round_trips() {
        let cell = small(CellCoord::new(-2, 5));
        let bytes = cell.encode();
        let decoded = Cell::decode(&bytes, CellCoord::new(-2, 5), Sections::ALL).expect("decodes");
        assert_eq!(decoded, cell);
        assert_eq!(decoded.header().base, -2_000);
        // the header's range is the core's (the inner 3 x 3 of the 5 x 5)
        assert_eq!(
            (decoded.header().min_height, decoded.header().max_height),
            (6 * 300 - 2_000, 18 * 300 - 2_000)
        );
        // the header alone
        let header = CellHeader::decode(&bytes[..CELL_HEADER_SIZE]).expect("header");
        assert_eq!(&header, cell.header());
        // without the splat map
        let ground_only =
            Cell::decode(&bytes, CellCoord::new(-2, 5), Sections::GROUND).expect("decodes");
        assert_eq!(ground_only.splat(), None);
        assert_eq!(ground_only.samples(), cell.samples());
    }

    /// The server's ground (milestone 13, D4): the core heights alone answer the walking rule's
    /// queries (height, gradient) and the raycast bit for bit as the bordered heightmap does,
    /// everywhere in the cell, its edges included. Only the edge samples' vertex normals
    /// (lighting) read the border, which the server never draws.
    #[test]
    fn core_heights_answer_as_the_full_cell() {
        use glam::Vec3;
        let side = 33_u32;
        let outer = (side + 2) as usize;
        let steps: Vec<i32> = (0..outer * outer)
            .map(|index| ((index * 7919) % 6_000) as i32 - 3_000)
            .collect();
        let cell =
            Cell::from_steps(CellCoord::new(-1, 2), side, step(), 7, &steps, None).expect("valid");
        let corner = Vec2::new(-32.0, 64.0);
        let full = cell.heightmap(1.0, corner).expect("full");
        let core = cell.core_heightmap(1.0, corner).expect("core");
        assert!(full.has_border());
        assert!(!core.has_border());
        let mut checked = 0;
        for j in 0..=128 {
            for i in 0..=128 {
                // every quarter meter, the edges and a little beyond them included
                let x = corner.x - 0.5 + i as f32 * 0.265625;
                let z = corner.y - 0.5 + j as f32 * 0.265625;
                assert_eq!(core.height(x, z), full.height(x, z), "height at ({x}, {z})");
                assert_eq!(
                    core.gradient(x, z),
                    full.gradient(x, z),
                    "gradient at ({x}, {z})"
                );
                checked += usize::from(full.height(x, z).is_some());
            }
        }
        assert!(checked > 10_000);
        for k in 0..64 {
            let origin = Vec3::new(corner.x + k as f32 * 0.5, 40.0, corner.y - 3.0);
            let direction = Vec3::new(0.1 * k as f32 - 3.0, -1.0, 2.0).normalize();
            assert_eq!(
                core.raycast(origin, direction, 0.0, 200.0),
                full.raycast(origin, direction, 0.0, 200.0),
                "ray {k}"
            );
        }
    }

    /// A full cell: 259 x 259 heights with the border, 257 x 257 splat texels, every height
    /// back bit for bit.
    #[test]
    fn a_full_cell_round_trips_bit_for_bit() {
        let outer = 259;
        let steps: Vec<i32> = (0..outer * outer)
            .map(|index| ((index * 7919) % 60_000) as i32 - 30_000)
            .collect();
        let splat: Vec<u8> = (0..257 * 257 * 4)
            .map(|index| (index % 251) as u8)
            .collect();
        let cell = Cell::from_steps(CellCoord::new(3, -4), 257, step(), 7, &steps, Some(splat))
            .expect("valid");
        let decoded =
            Cell::decode(&cell.encode(), CellCoord::new(3, -4), Sections::ALL).expect("decodes");
        assert_eq!(decoded, cell);
        let heights = decoded.bordered_heights();
        for (height, &steps) in heights.iter().zip(&steps) {
            assert_eq!(
                height.to_bits(),
                ((f64::from(steps) / 256.0) as f32).to_bits()
            );
        }
        let map = decoded
            .heightmap(1.0, Vec2::new(768.0, -1024.0))
            .expect("valid");
        assert_eq!(map.side(), 257);
        assert!(map.has_border());
        assert_eq!(map.sample(0, 0), heights[outer + 1]);
        let (low, high) = decoded.header().height_range();
        assert_eq!(map.height_range(), (low, high));
    }

    #[test]
    fn a_cell_taller_than_16_bits_is_refused() {
        let mut steps = vec![0; 25];
        steps[3] = 65_535;
        assert!(Cell::from_steps(CellCoord::new(0, 0), 3, step(), 0, &steps, None).is_ok());
        steps[3] = 65_536;
        let error = Cell::from_steps(CellCoord::new(0, 0), 3, step(), 0, &steps, None)
            .expect_err("too tall");
        assert!(
            matches!(error, CellEncodeError::TooTall { .. }),
            "{error:?}"
        );
        assert!(error.to_string().contains("256 m"), "{error}");
        let error = Cell::from_steps(CellCoord::new(0, 0), 3, step(), 0, &[0; 9], None)
            .expect_err("no border");
        assert!(error.to_string().contains("25"), "{error}");
        let error = Cell::from_steps(
            CellCoord::new(0, 0),
            3,
            step(),
            0,
            &[0; 25],
            Some(vec![0; 3]),
        )
        .expect_err("splat");
        assert!(error.to_string().contains("36"), "{error}");
    }

    /// Every refusal names what is wrong.
    #[test]
    fn bad_cell_bytes_are_refused_with_descriptive_errors() {
        let coord = CellCoord::new(1, 1);
        let good = small(coord).encode();
        let refused = |bytes: &[u8], expected: CellCoord, text: &str| {
            let error = Cell::decode(bytes, expected, Sections::ALL).expect_err(text);
            let message = error.to_string();
            assert!(message.contains(text), "{message} should mention {text:?}");
            error
        };
        let mut magic = good.clone();
        magic[0] = b'X';
        refused(&magic, coord, "not a cell file");
        let mut version = good.clone();
        version[8] = 2;
        refused(&version, coord, "version 2");
        refused(&good[..20], coord, "truncated");
        refused(&good[..CELL_HEADER_SIZE + 6], coord, "truncated");
        refused(&good, CellCoord::new(1, 2), "(1, 1)");
        // a section longer than the file
        let mut past_end = good.clone();
        past_end[CELL_HEADER_SIZE + 4..CELL_HEADER_SIZE + 8]
            .copy_from_slice(&999_999u32.to_le_bytes());
        refused(&past_end, coord, "HGTS");
        // a heights section of the wrong size
        let mut short = good[..CELL_HEADER_SIZE].to_vec();
        write_section(&mut short, HEIGHTS_TAG, &[0; 48]);
        refused(&short, coord, "50");
        // no heights at all
        refused(&good[..CELL_HEADER_SIZE], coord, "no heights");
        // a header whose range lies
        let mut lying = good.clone();
        lying[36..40].copy_from_slice(&0i32.to_le_bytes());
        refused(&lying, coord, "height range");
        // samples per side and step out of range
        let mut side = good.clone();
        side[20..24].copy_from_slice(&1u32.to_le_bytes());
        refused(&side, coord, "at least 2");
        let mut exponent = good.clone();
        exponent[24..28].copy_from_slice(&40i32.to_le_bytes());
        refused(&exponent, coord, "2^40");
        // a base so large its highest height overflows a 32-bit sum (review of PR #16)
        for base in [i32::MAX - 10, i32::MIN + 10, 1 << 24] {
            let mut far = good.clone();
            far[28..32].copy_from_slice(&base.to_le_bytes());
            refused(&far, coord, "too large to be exact");
        }
    }

    #[test]
    fn an_unknown_section_is_skipped() {
        let cell = small(CellCoord::new(0, 0));
        let mut bytes = cell.encode();
        write_section(&mut bytes, *b"NAVM", b"a future section");
        assert_eq!(
            Cell::decode(&bytes, CellCoord::new(0, 0), Sections::ALL),
            Ok(cell)
        );
    }

    /// The props section (milestone 9, D9 (a)): round-trips, is skipped by a reader that does
    /// not want it, and its bad values are refused; the manifest checks the kinds and the
    /// positions.
    #[test]
    fn a_cells_props_round_trip_and_are_checked() {
        let props = vec![
            Prop {
                kind: 1,
                position: [10.5, -3.25, 255.75],
                yaw: 1.5,
                scale: 0.9,
            },
            Prop {
                kind: 0,
                position: [0.0, 12.0, 0.0],
                yaw: 0.0,
                scale: 1.2,
            },
        ];
        let cell = small(CellCoord::new(0, 0))
            .with_props(props.clone())
            .expect("valid");
        let bytes = cell.encode();
        let decoded = Cell::decode(&bytes, CellCoord::new(0, 0), Sections::ALL).expect("decodes");
        assert_eq!(decoded.props(), Some(props.as_slice()));
        let without = Sections {
            splat: true,
            props: false,
        };
        let skipped = Cell::decode(&bytes, CellCoord::new(0, 0), without).expect("decodes");
        assert_eq!(skipped.props(), None);
        assert_eq!(skipped.splat(), cell.splat());
        // the manifest's checks
        let manifest = manifest();
        assert_eq!(manifest.check_props(&props), Ok(()));
        let mut far_kind = props.clone();
        far_kind[0].kind = 2;
        let message = manifest
            .check_props(&far_kind)
            .expect_err("kind 2")
            .to_string();
        assert!(
            message.contains("past the region's 2 prop kinds"),
            "{message}"
        );
        let mut outside = props.clone();
        outside[1].position[0] = 256.0;
        let message = manifest.check_props(&outside).expect_err("256").to_string();
        assert!(message.contains("outside the cell"), "{message}");
        // bad values
        let mut bad = props.clone();
        bad[0].scale = 0.0;
        assert_eq!(
            small(CellCoord::new(0, 0)).with_props(bad),
            Err(CellEncodeError::BadProp { index: 0 })
        );
        let mut nan = bytes.clone();
        let last = nan.len() - 4;
        nan[last..].copy_from_slice(&f32::NAN.to_le_bytes());
        let message = Cell::decode(&nan, CellCoord::new(0, 0), Sections::ALL)
            .expect_err("NaN")
            .to_string();
        assert!(message.contains("prop 1"), "{message}");
        let mut short = cell.encode();
        short.truncate(short.len() - 22);
        let section_length_at = short.len() - (4 + 22) - 4;
        short[section_length_at..section_length_at + 4]
            .copy_from_slice(&(4 + 22_u32).to_le_bytes());
        let message = Cell::decode(&short, CellCoord::new(0, 0), Sections::ALL)
            .expect_err("one prop short")
            .to_string();
        assert!(message.contains("props section"), "{message}");
    }

    fn manifest() -> RegionManifest {
        RegionManifest {
            extent: CellRect::new(CellCoord::new(-4, -4), 8, 8),
            samples_per_side: 257,
            spacing: 1.0,
            step: step(),
            source: 0x1_0000_000B,
            layers: vec![
                TerrainLayer {
                    key: "textures/ground.png".into(),
                    repeat_length: 1.0,
                },
                TerrainLayer {
                    key: "textures/rock é.png".into(),
                    repeat_length: 4.0,
                },
            ],
            horizon_stride: 8,
            prop_kinds: vec![
                PropKind {
                    name: "rock".into(),
                    draw_distance: 500.0,
                    far_distance: Some(1500.0),
                    impostor_distance: Some(200.0),
                },
                PropKind {
                    name: "bush é".into(),
                    draw_distance: 150.0,
                    far_distance: None,
                    impostor_distance: None,
                },
            ],
        }
    }

    #[test]
    fn the_manifest_round_trips_and_has_a_version() {
        let manifest = manifest();
        let bytes = manifest.encode();
        assert_eq!(&bytes[..8], MANIFEST_MAGIC);
        assert_eq!(bytes[8..12], MANIFEST_FORMAT_VERSION.to_le_bytes());
        assert_eq!(RegionManifest::decode(&bytes), Ok(manifest.clone()));
        assert_eq!(manifest.cell_size(), 256.0);
        assert_eq!(
            manifest.grid().bounds(),
            (Vec2::splat(-1024.0), Vec2::splat(1024.0))
        );
    }

    #[test]
    fn bad_manifest_bytes_are_refused_with_descriptive_errors() {
        // without props, so the horizon section is last
        let bare = RegionManifest {
            prop_kinds: Vec::new(),
            ..manifest()
        };
        let good = bare.encode();
        let refused = |bytes: &[u8], text: &str| {
            let message = RegionManifest::decode(bytes).expect_err(text).to_string();
            assert!(message.contains(text), "{message} should mention {text:?}");
        };
        refused(
            &small(CellCoord::new(0, 0)).encode(),
            "not a region manifest",
        );
        let mut version = good.clone();
        version[8] = 9;
        refused(&version, "version 9");
        // milestone 10's version 3 (no impostor distances) is refused as older versions are
        version[8] = 3;
        refused(&version, "version 3");
        refused(&good[..30], "truncated");
        refused(&good[..good.len() - 3], "only 1 are left");
        let mut spacing = good.clone();
        spacing[32..36].copy_from_slice(&(-1.0f32).to_le_bytes());
        refused(&spacing, "spacing");
        // the layers section: 8 bytes of tag and length after the 48-byte fixed part, then
        // the count; the second key's last byte is 12 bytes before the horizon section
        let horizon = good.len() - 12;
        let mut utf8 = good.clone();
        utf8[horizon - 5] = 0xFF;
        refused(&utf8, "UTF-8");
        let mut repeat = good.clone();
        repeat[horizon - 4..horizon].copy_from_slice(&0.0f32.to_le_bytes());
        refused(&repeat, "repeat length");
        let mut stride = good.clone();
        let last = stride.len() - 4;
        stride[last..].copy_from_slice(&0_u32.to_le_bytes());
        refused(&stride, "n at least 1");
        // a section with bytes left over, a missing section, and an unknown one skipped
        let mut longer = good[..horizon].to_vec();
        write_section(&mut longer, HORIZON_TAG, &[8, 0, 0, 0, 0]);
        refused(&longer, "horizon section's length");
        refused(&good[..horizon], "no horizon section");
        let mut unknown = good.clone();
        write_section(&mut unknown, *b"NAVM", b"a future section");
        assert_eq!(RegionManifest::decode(&unknown), Ok(bare));
        // the prop table: a draw distance that is not positive, a far distance short of the
        // draw distance (milestone 10), a name cut short
        let with_props = manifest().encode();
        let mut distance = with_props.clone();
        let draw = distance.len() - 12;
        distance[draw..draw + 4].copy_from_slice(&(-1.0f32).to_le_bytes());
        refused(&distance, "prop kind 1: its draw distance -1 m");
        let mut far = with_props.clone();
        let at = far.len() - 8;
        far[at..at + 4].copy_from_slice(&100.0f32.to_le_bytes());
        refused(&far, "prop kind 1: its far distance 100 m");
        // milestone 11: an impostor distance beyond where the kind ends, or negative
        let mut impostor = with_props.clone();
        let last = impostor.len() - 4;
        impostor[last..].copy_from_slice(&151.0f32.to_le_bytes());
        refused(&impostor, "prop kind 1: its impostor distance 151 m");
        // beyond the draw distance, even within the far distance (review of PR #24)
        let mut beyond = with_props.clone();
        let rock_impostor = beyond.len() - (12 + "bush é".len() + 2) - 4;
        beyond[rock_impostor..rock_impostor + 4].copy_from_slice(&700.0f32.to_le_bytes());
        refused(&beyond, "prop kind 0: its impostor distance 700 m");
        impostor[last..].copy_from_slice(&(-3.0f32).to_le_bytes());
        refused(&impostor, "its impostor distance -3 m");
        let mut name = with_props.clone();
        // the second kind's name length, 2 + its name + 12 bytes (three distances) from the end
        let at = name.len() - (12 + "bush é".len() + 2);
        name[at] = 200;
        refused(&name, "a prop kind's name");
    }

    #[test]
    fn a_cell_disagreeing_with_its_manifest_is_refused() {
        let manifest = manifest();
        let steps = vec![0; 259 * 259];
        let cell = |coord, exponent, source| {
            let step = HeightStep::new(exponent).expect("valid");
            *Cell::from_steps(coord, 257, step, source, &steps, None)
                .expect("valid")
                .header()
        };
        assert_eq!(
            manifest.check(&cell(CellCoord::new(3, -4), STEP, manifest.source)),
            Ok(())
        );
        for (header, text) in [
            (
                cell(CellCoord::new(4, 0), STEP, manifest.source),
                "outside its region",
            ),
            (
                cell(CellCoord::new(0, 0), -7, manifest.source),
                "height step",
            ),
            (cell(CellCoord::new(0, 0), STEP, 12), "source stamp"),
        ] {
            let message = manifest.check(&header).expect_err(text).to_string();
            assert!(message.contains(text), "{message}");
        }
        let small = *small(CellCoord::new(0, 0)).header();
        let message = manifest.check(&small).expect_err("side").to_string();
        assert!(message.contains("samples per side"), "{message}");
    }
}
