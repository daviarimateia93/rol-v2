//! The **horizon map** (milestone 8, D2, D3 and D14; glossary: horizon map): the whole
//! region's heights and splat map at a low resolution, always loaded, drawn where the
//! full-resolution cells are not (beyond the streaming ring, or while a cell loads).
//!
//! - **Heights decimated, never averaged**: a horizon sample is exactly the cells' sample at
//!   every `stride`-th position (8 for the test region: one sample every 8 m). A coarse
//!   vertex then sits exactly on the full-resolution surface, so where the terrain's levels
//!   of detail hand over from the cells to the horizon map both read identical heights and
//!   meet without cracks. Averaging would move the coarse vertices off the fine surface.
//! - **Heights as `i32` steps** (D14 (b)): a horizon sample is its cell's base plus its
//!   16-bit sample, the same integer number of the region's global step. A single 16-bit
//!   base for the whole map would limit the whole region to 256 m of relief, where the cells
//!   limit only each cell (each has its own base).
//! - **The splat map averaged** (D3 (a)): colors, unlike heights, are filtered. A horizon
//!   texel is the average of the cells' texels over the `stride` x `stride` square centered
//!   on it, a texel on the square's edge counting for the part of it inside (half, or a
//!   quarter in a corner): the square's area, as the cells' texels cover it. At the region's
//!   edge only the texels inside the region count.
//!
//! The map is built from the cells one at a time ([`HorizonLayout::contribution`] on any
//! thread, [`HorizonBuilder::add`] on one), so a generator or a cooker never holds every
//! cell at once.
//!
//! **The file**, version 1 (little-endian, as the cells'):
//!
//! | bytes | what |
//! |---|---|
//! | 8 | magic `ROLHRZN\0` |
//! | 4 | format version (`u32`) |
//! | 4 + 4 | the region's first cell, x then z (`i32`) |
//! | 4 + 4 | the region's width and depth in cells (`u32`) |
//! | 4 | the horizon map's squares along a cell's side (`u32`, 32) |
//! | 4 | the stride: the cells' samples from one horizon sample to the next (`u32`, 8) |
//! | 4 | the height step's exponent (`i32`), the cells' |
//! | 4 + 4 | the lowest and highest height, in steps (`i32`) |
//! | 8 | the source's stamp (`u64`), the cells' |
//!
//! then tagged sections, as in a cell file: `HI32`, the heights as `i32` steps (the tag
//! names the encoding), and `SPLT`, the splat map's RGBA texels, one per sample; both row
//! by row along +x, then +z.

use std::fmt;

use super::format::{
    Cell, EXACT_STEPS, FormatError, HeightStep, Reader, RegionManifest, SPLAT_CHANNELS,
    write_section,
};
use super::grid::{CellCoord, CellRect, RegionGrid};
use super::heightmap::Heightmap;
use super::pyramid::RangePyramid;
use super::region::LoadedCells;

/// The horizon map's format version this crate reads and writes.
pub const HORIZON_FORMAT_VERSION: u32 = 1;
/// The size of the horizon map's header, in bytes.
pub const HORIZON_HEADER_SIZE: usize = 56;
/// The most cells along a side of a horizon map.
pub const MAX_CELLS_PER_SIDE: u32 = 4096;
/// The most squares along a cell's side in a horizon map.
pub const MAX_SQUARES_PER_CELL: u32 = 1 << 14;

const HORIZON_MAGIC: &[u8; 8] = b"ROLHRZN\0";
/// Heights as `i32` steps.
const STEPS_TAG: [u8; 4] = *b"HI32";
const SPLAT_TAG: [u8; 4] = *b"SPLT";

/// The shape of a region's horizon map: which cells it covers and how it samples them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HorizonLayout {
    /// The region's cells.
    pub extent: CellRect,
    /// The horizon map's squares along a cell's side.
    pub squares_per_cell: u32,
    /// The cells' samples from one horizon sample to the next.
    pub stride: u32,
}

impl HorizonLayout {
    /// The layout of `manifest`'s region taking every `stride`-th sample of its cells, or
    /// `None` when `stride` is 0 or does not divide a cell's squares.
    pub fn for_region(manifest: &RegionManifest, stride: u32) -> Option<Self> {
        let squares = manifest.samples_per_side - 1;
        (stride > 0 && squares.is_multiple_of(stride)).then(|| Self {
            extent: manifest.extent,
            squares_per_cell: squares / stride,
            stride,
        })
    }

    /// The cells' squares along a cell's side.
    pub fn cell_squares(&self) -> u32 {
        self.squares_per_cell * self.stride
    }

    /// Samples along x: the region's squares plus one (the far edge is closed).
    pub fn samples_x(&self) -> u32 {
        self.extent.width() * self.squares_per_cell + 1
    }

    /// Samples along z.
    pub fn samples_z(&self) -> u32 {
        self.extent.depth() * self.squares_per_cell + 1
    }

    pub fn sample_count(&self) -> usize {
        self.samples_x() as usize * self.samples_z() as usize
    }

    /// Meters between horizon samples, for cells `cell_spacing` meters between samples.
    pub fn spacing(&self, cell_spacing: f32) -> f32 {
        self.stride as f32 * cell_spacing
    }

    /// The horizon sample index of the first sample of `cell` (its corner), along x and z.
    fn first_sample(&self, cell: CellCoord) -> (u32, u32) {
        (
            (cell.x - self.extent.min.x) as u32 * self.squares_per_cell,
            (cell.z - self.extent.min.z) as u32 * self.squares_per_cell,
        )
    }

    /// What one cell gives the horizon map: its samples at every `stride`-th position, and
    /// its part of the splat averages of the horizon texels around it. Pure, so any thread
    /// may compute it.
    pub fn contribution(&self, cell: &Cell) -> Result<HorizonContribution, HorizonBuildError> {
        let header = cell.header();
        let coord = header.coord;
        if !self.extent.contains(coord) {
            return Err(HorizonBuildError::OutsideRegion {
                cell: coord,
                extent: self.extent,
            });
        }
        if header.samples_per_side != self.cell_squares() + 1 {
            return Err(HorizonBuildError::WrongCellSize {
                cell: coord,
                samples_per_side: header.samples_per_side,
                expected: self.cell_squares() + 1,
            });
        }
        let splat = cell.splat().ok_or(HorizonBuildError::MissingSplat(coord))?;
        let side = header.samples_per_side as usize;
        let outer = side + 2;
        let (stride, squares) = (self.stride as usize, self.squares_per_cell as usize);
        let per_side = squares + 1;

        let samples = cell.samples();
        let steps = (0..per_side * per_side)
            .map(|index| {
                let (a, b) = (index % per_side, index / per_side);
                // the core sample (a * stride, b * stride), past the border's ring
                let at = (b * stride + 1) * outer + a * stride + 1;
                header.base + i32::from(samples[at])
            })
            .collect();

        // the texels this cell owns (0 to side - 1, one per sample), half-open as the cells'
        // squares, the region's far edges closed: a texel on a shared edge is counted once
        let last = |far: bool| if far { side - 1 } else { side - 2 };
        let owned_x = last(coord.x == self.extent.max.x - 1);
        let owned_z = last(coord.z == self.extent.max.z - 1);
        let mut sums = vec![[0_u32; SPLAT_CHANNELS + 1]; per_side * per_side];
        for b in 0..per_side {
            let rows = window(b * stride, stride, owned_z);
            for a in 0..per_side {
                let columns = window(a * stride, stride, owned_x);
                let sum = &mut sums[b * per_side + a];
                for &(p, weight_z) in &rows {
                    for &(q, weight_x) in &columns {
                        let weight = weight_x * weight_z;
                        let texel = &splat[(p * side + q) * SPLAT_CHANNELS..][..SPLAT_CHANNELS];
                        for (channel, &value) in texel.iter().enumerate() {
                            sum[channel] += weight * u32::from(value);
                        }
                        sum[SPLAT_CHANNELS] += weight;
                    }
                }
            }
        }
        Ok(HorizonContribution {
            coord,
            steps,
            splat: sums,
        })
    }
}

/// The texels a horizon texel centered on texel `center` averages along one axis, with
/// their weights in half texels: the part of each texel's unit square inside the square of
/// `stride` texels centered on `center`, doubled (2 inside, 1 on its edge when `stride` is
/// even). Only texels `0..=last` count. At most `stride + 1` of them.
fn window(center: usize, stride: usize, last: usize) -> Vec<(usize, u32)> {
    let reach = stride / 2;
    (center.saturating_sub(reach)..=(center + reach).min(last))
        .filter_map(|p| {
            let distance = p.abs_diff(center);
            // 2 x the overlap of [p - 1/2, p + 1/2] with [center - stride/2, center + stride/2]
            let weight = (stride + 1).saturating_sub(2 * distance).min(2) as u32;
            (weight > 0).then_some((p, weight))
        })
        .collect()
}

/// One cell's part of the horizon map (see [`HorizonLayout::contribution`]).
#[derive(Debug, Clone, PartialEq)]
pub struct HorizonContribution {
    coord: CellCoord,
    /// `(squares_per_cell + 1)^2` heights in steps, row by row.
    steps: Vec<i32>,
    /// For the same samples: the weighted sums of each splat channel, then the weights'.
    splat: Vec<[u32; SPLAT_CHANNELS + 1]>,
}

impl HorizonContribution {
    pub fn coord(&self) -> CellCoord {
        self.coord
    }
}

/// Builds a horizon map from every cell's contribution, in any order.
#[derive(Debug, Clone)]
pub struct HorizonBuilder {
    layout: HorizonLayout,
    step: HeightStep,
    source: u64,
    steps: Vec<Option<i32>>,
    splat: Vec<[u32; SPLAT_CHANNELS + 1]>,
}

impl HorizonBuilder {
    pub fn new(layout: HorizonLayout, step: HeightStep, source: u64) -> Self {
        let count = layout.sample_count();
        Self {
            layout,
            step,
            source,
            steps: vec![None; count],
            splat: vec![[0; SPLAT_CHANNELS + 1]; count],
        }
    }

    /// Adds a cell's contribution. Refuses one from outside the region, or one whose
    /// samples on a shared edge differ from a neighbor's (the cells would crack).
    pub fn add(&mut self, contribution: &HorizonContribution) -> Result<(), HorizonBuildError> {
        if !self.layout.extent.contains(contribution.coord) {
            return Err(HorizonBuildError::OutsideRegion {
                cell: contribution.coord,
                extent: self.layout.extent,
            });
        }
        let per_side = self.layout.squares_per_cell as usize + 1;
        let (first_x, first_z) = self.layout.first_sample(contribution.coord);
        let samples_x = self.layout.samples_x() as usize;
        for b in 0..per_side {
            for a in 0..per_side {
                let (x, z) = (first_x as usize + a, first_z as usize + b);
                let at = z * samples_x + x;
                let local = b * per_side + a;
                let steps = contribution.steps[local];
                match self.steps[at] {
                    Some(earlier) if earlier != steps => {
                        return Err(HorizonBuildError::CellsDisagree {
                            sample: (x as u32, z as u32),
                            first: earlier,
                            second: steps,
                        });
                    }
                    _ => self.steps[at] = Some(steps),
                }
                for (total, part) in self.splat[at].iter_mut().zip(contribution.splat[local]) {
                    *total += part;
                }
            }
        }
        Ok(())
    }

    /// The horizon map, once every cell was added.
    pub fn finish(self) -> Result<HorizonMap, HorizonBuildError> {
        let missing = self.steps.iter().filter(|steps| steps.is_none()).count();
        if missing > 0 {
            let first = self
                .steps
                .iter()
                .position(Option::is_none)
                .expect("a missing sample");
            let samples_x = self.layout.samples_x() as usize;
            return Err(HorizonBuildError::MissingSamples {
                count: missing,
                first: ((first % samples_x) as u32, (first / samples_x) as u32),
            });
        }
        let steps = self.steps.into_iter().flatten().collect();
        let splat = self
            .splat
            .iter()
            .flat_map(|sums| {
                let weight = sums[SPLAT_CHANNELS].max(1);
                // rounded to the nearest byte
                std::array::from_fn::<u8, SPLAT_CHANNELS, _>(|channel| {
                    ((sums[channel] + weight / 2) / weight) as u8
                })
            })
            .collect();
        HorizonMap::new(self.layout, self.step, self.source, steps, splat)
    }
}

/// Why a horizon map cannot be built or encoded.
#[derive(Debug, Clone, PartialEq)]
pub enum HorizonBuildError {
    OutsideRegion {
        cell: CellCoord,
        extent: CellRect,
    },
    WrongCellSize {
        cell: CellCoord,
        samples_per_side: u32,
        expected: u32,
    },
    MissingSplat(CellCoord),
    /// Two cells give a shared sample different heights.
    CellsDisagree {
        sample: (u32, u32),
        first: i32,
        second: i32,
    },
    /// Some samples were never given: a cell is missing.
    MissingSamples {
        count: usize,
        first: (u32, u32),
    },
    SampleCount {
        expected: usize,
        found: usize,
    },
    SplatSize {
        expected: usize,
        found: usize,
    },
    /// A height too far from 0 to be exact in `f32`.
    TooHigh {
        steps: i32,
    },
}

impl fmt::Display for HorizonBuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutsideRegion { cell, extent } => write!(
                f,
                "cell {cell} is outside the horizon map's region, cells {} to {} (excluded)",
                extent.min, extent.max
            ),
            Self::WrongCellSize {
                cell,
                samples_per_side,
                expected,
            } => write!(
                f,
                "cell {cell} has {samples_per_side} samples per side, the horizon map's layout \
                 needs {expected}"
            ),
            Self::MissingSplat(cell) => write!(
                f,
                "cell {cell} has no splat map, which the horizon map averages"
            ),
            Self::CellsDisagree {
                sample,
                first,
                second,
            } => write!(
                f,
                "two cells give horizon sample {sample:?} different heights, {first} and \
                 {second} steps"
            ),
            Self::MissingSamples { count, first } => write!(
                f,
                "{count} horizon samples were never given, the first at {first:?}: a cell is \
                 missing"
            ),
            Self::SampleCount { expected, found } => write!(
                f,
                "the horizon map needs {expected} heights, {found} were given"
            ),
            Self::SplatSize { expected, found } => write!(
                f,
                "the horizon map's splat map needs {expected} bytes, {found} were given"
            ),
            Self::TooHigh { steps } => write!(
                f,
                "a height of {steps} steps is too far from 0 to be exact in a 32-bit float"
            ),
        }
    }
}

impl std::error::Error for HorizonBuildError {}

/// A horizon map's header: its layout, step, height range and source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HorizonHeader {
    pub layout: HorizonLayout,
    pub step: HeightStep,
    /// The lowest and highest heights, in steps.
    pub min_height: i32,
    pub max_height: i32,
    pub source: u64,
}

impl HorizonHeader {
    /// The lowest and highest heights, in meters.
    pub fn height_range(&self) -> (f32, f32) {
        (
            self.step.height(self.min_height),
            self.step.height(self.max_height),
        )
    }

    /// Reads only the header of a horizon map's file (its first [`HORIZON_HEADER_SIZE`]
    /// bytes).
    pub fn decode(bytes: &[u8]) -> Result<Self, FormatError> {
        Self::read(&mut Reader::new(bytes))
    }

    fn read(reader: &mut Reader<'_>) -> Result<Self, FormatError> {
        reader.preamble(HORIZON_MAGIC, "horizon map", HORIZON_FORMAT_VERSION)?;
        let min = CellCoord::new(reader.i32("the extent's x")?, reader.i32("the extent's z")?);
        let width = reader.u32("the extent's width")?;
        let depth = reader.u32("the extent's depth")?;
        let squares_per_cell = reader.u32("squares per cell")?;
        let sizes = 1..=MAX_CELLS_PER_SIDE;
        let reaches = |start: i32, count: u32| start.checked_add(count as i32).is_some();
        if !sizes.contains(&width)
            || !sizes.contains(&depth)
            || !(1..=MAX_SQUARES_PER_CELL).contains(&squares_per_cell)
            || !reaches(min.x, width)
            || !reaches(min.z, depth)
        {
            return Err(FormatError::BadHorizonGrid {
                width,
                depth,
                squares_per_cell,
            });
        }
        let stride = reader.u32("the stride")?;
        if stride == 0 {
            return Err(FormatError::BadStride(stride));
        }
        let exponent = reader.i32("the height step")?;
        let step = HeightStep::new(exponent).ok_or(FormatError::BadStep(exponent))?;
        Ok(Self {
            layout: HorizonLayout {
                extent: CellRect::new(min, width, depth),
                squares_per_cell,
                stride,
            },
            step,
            min_height: reader.i32("the lowest height")?,
            max_height: reader.i32("the highest height")?,
            source: reader.u64("the source's stamp")?,
        })
    }

    fn write(&self, out: &mut Vec<u8>) {
        let extent = self.layout.extent;
        out.extend_from_slice(HORIZON_MAGIC);
        out.extend_from_slice(&HORIZON_FORMAT_VERSION.to_le_bytes());
        out.extend_from_slice(&extent.min.x.to_le_bytes());
        out.extend_from_slice(&extent.min.z.to_le_bytes());
        for value in [
            extent.width(),
            extent.depth(),
            self.layout.squares_per_cell,
            self.layout.stride,
        ] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        for value in [self.step.exponent(), self.min_height, self.max_height] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(&self.source.to_le_bytes());
    }
}

/// The horizon map (see the module's documentation): its header, its heights in steps and
/// its splat map, one texel per sample.
#[derive(Debug, Clone, PartialEq)]
pub struct HorizonMap {
    header: HorizonHeader,
    /// `samples_x * samples_z` heights in steps, row by row.
    steps: Vec<i32>,
    /// As many RGBA texels.
    splat: Vec<u8>,
}

impl HorizonMap {
    /// A horizon map from its heights in steps and its splat map, the height range computed.
    pub fn new(
        layout: HorizonLayout,
        step: HeightStep,
        source: u64,
        steps: Vec<i32>,
        splat: Vec<u8>,
    ) -> Result<Self, HorizonBuildError> {
        let count = layout.sample_count();
        if steps.len() != count {
            return Err(HorizonBuildError::SampleCount {
                expected: count,
                found: steps.len(),
            });
        }
        if splat.len() != count * SPLAT_CHANNELS {
            return Err(HorizonBuildError::SplatSize {
                expected: count * SPLAT_CHANNELS,
                found: splat.len(),
            });
        }
        if let Some(&far) = steps.iter().find(|&&s| i64::from(s).abs() >= EXACT_STEPS) {
            return Err(HorizonBuildError::TooHigh { steps: far });
        }
        let (min_height, max_height) = range(&steps);
        Ok(Self {
            header: HorizonHeader {
                layout,
                step,
                min_height,
                max_height,
                source,
            },
            steps,
            splat,
        })
    }

    pub fn header(&self) -> &HorizonHeader {
        &self.header
    }

    pub fn layout(&self) -> HorizonLayout {
        self.header.layout
    }

    /// The heights in steps, row by row (`samples_x` per row).
    pub fn steps(&self) -> &[i32] {
        &self.steps
    }

    /// The splat map's RGBA texels, one per sample, row by row.
    pub fn splat(&self) -> &[u8] {
        &self.splat
    }

    /// Every height in meters, row by row: `steps x step`, exact.
    pub fn heights(&self) -> Vec<f32> {
        self.steps
            .iter()
            .map(|&steps| self.header.step.height(steps))
            .collect()
    }

    /// The height of horizon sample `(x, z)`, extended in a straight line past the
    /// region's edge (through the edge sample and the one inside it).
    fn extended_height(&self, heights: &[f32], x: i64, z: i64) -> f32 {
        let layout = self.layout();
        let (last_x, last_z) = (
            i64::from(layout.samples_x()) - 1,
            i64::from(layout.samples_z()) - 1,
        );
        let line = |edge: f32, inside: f32| 2.0 * edge - inside;
        if x < 0 {
            line(
                self.extended_height(heights, 0, z),
                self.extended_height(heights, 1, z),
            )
        } else if x > last_x {
            line(
                self.extended_height(heights, last_x, z),
                self.extended_height(heights, last_x - 1, z),
            )
        } else if z < 0 {
            line(
                self.extended_height(heights, x, 0),
                self.extended_height(heights, x, 1),
            )
        } else if z > last_z {
            line(
                self.extended_height(heights, x, last_z),
                self.extended_height(heights, x, last_z - 1),
            )
        } else {
            heights[(z * (last_x + 1) + x) as usize]
        }
    }

    /// The horizon map's ground, for cells `cell_spacing` meters between samples: one
    /// heightmap per cell of the region (`squares_per_cell + 1` samples per side,
    /// `stride x cell_spacing` meters apart), each with a one-sample border, its neighbors'
    /// samples or, on the region's edge, the line through the edge sample and the one
    /// inside extended (the central difference there is then the one-sided one). It
    /// answers the ground queries and the raycast at the horizon map's resolution, and its
    /// sample normals are identical on both sides of a cell's edge, as the cells' are.
    pub fn ground(&self, cell_spacing: f32) -> LoadedCells {
        let layout = self.layout();
        let spacing = layout.spacing(cell_spacing);
        let grid = RegionGrid {
            extent: layout.extent,
            cell_size: layout.squares_per_cell as f32 * spacing,
        };
        let heights = self.heights();
        let side = layout.squares_per_cell + 1;
        let mut ground = LoadedCells::new(grid);
        for cell in layout.extent.cells() {
            let (first_x, first_z) = layout.first_sample(cell);
            let bordered = (-1..=i64::from(side))
                .flat_map(|j| (-1..=i64::from(side)).map(move |i| (i, j)))
                .map(|(i, j)| {
                    self.extended_height(
                        heights.as_slice(),
                        i64::from(first_x) + i,
                        i64::from(first_z) + j,
                    )
                })
                .collect();
            let map = Heightmap::with_border(side, spacing, grid.corner(cell), bordered)
                .expect("a horizon map's heights are finite");
            ground
                .insert(cell, map)
                .expect("each cell's heightmap is placed at its corner");
        }
        ground
    }

    /// The min/max pyramid of the horizon map's heights, a cell per leaf: the boxes of the
    /// terrain drawn from it (its levels from 3 up, a cell and larger).
    pub fn pyramid(&self) -> RangePyramid {
        let layout = self.layout();
        RangePyramid::new(
            layout.samples_x(),
            layout.samples_z(),
            &self.heights(),
            layout.squares_per_cell,
        )
    }

    /// The horizon map's file.
    pub fn encode(&self) -> Vec<u8> {
        let mut out =
            Vec::with_capacity(HORIZON_HEADER_SIZE + 16 + self.steps.len() * 4 + self.splat.len());
        self.header.write(&mut out);
        let steps: Vec<u8> = self.steps.iter().flat_map(|s| s.to_le_bytes()).collect();
        write_section(&mut out, STEPS_TAG, &steps);
        write_section(&mut out, SPLAT_TAG, &self.splat);
        out
    }

    /// Reads a horizon map's file. Bad bytes are an error naming what is wrong.
    pub fn decode(bytes: &[u8]) -> Result<Self, FormatError> {
        let mut reader = Reader::new(bytes);
        let header = HorizonHeader::read(&mut reader)?;
        let count = header.layout.sample_count();
        let (mut steps, mut splat) = (None, None);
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
            let sized = |section, expected: usize| {
                if payload.len() == expected {
                    Ok(payload)
                } else {
                    Err(FormatError::SectionSize {
                        section,
                        expected,
                        found: payload.len(),
                    })
                }
            };
            match tag {
                STEPS_TAG => {
                    let payload = sized("heights", count * 4)?;
                    steps = Some(
                        payload
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .map(|&bytes| i32::from_le_bytes(bytes))
                            .collect::<Vec<i32>>(),
                    );
                }
                SPLAT_TAG => splat = Some(sized("splat map", count * SPLAT_CHANNELS)?.to_vec()),
                // a section this reader does not know: skipped
                _ => {}
            }
        }
        let steps = steps.ok_or(FormatError::MissingSection("heights"))?;
        let splat = splat.ok_or(FormatError::MissingSection("splat map"))?;
        if let Some(&far) = steps.iter().find(|&&s| i64::from(s).abs() >= EXACT_STEPS) {
            return Err(FormatError::HeightOutOfRange {
                steps: i64::from(far),
            });
        }
        let samples = range(&steps);
        if samples != (header.min_height, header.max_height) {
            return Err(FormatError::HeightRange {
                header: (header.min_height, header.max_height),
                samples,
            });
        }
        Ok(Self {
            header,
            steps,
            splat,
        })
    }
}

/// The lowest and highest of some heights in steps.
fn range(steps: &[i32]) -> (i32, i32) {
    steps.iter().fold((i32::MAX, i32::MIN), |(low, high), &s| {
        (low.min(s), high.max(s))
    })
}

impl RegionManifest {
    /// Whether a horizon map's header belongs to this region: the same cells, step and
    /// source, and a layout that samples its cells.
    pub fn check_horizon(&self, header: &HorizonHeader) -> Result<(), FormatError> {
        let disagrees = |field, horizon: String, manifest: String| {
            Err(FormatError::HorizonDisagrees {
                field,
                horizon,
                manifest,
            })
        };
        let extent = header.layout.extent;
        if extent != self.extent {
            return disagrees(
                "extent",
                format!("cells {} to {}", extent.min, extent.max),
                format!("cells {} to {}", self.extent.min, self.extent.max),
            );
        }
        if header.layout.cell_squares() != self.samples_per_side - 1 {
            return disagrees(
                "squares per cell",
                format!(
                    "{} x {}",
                    header.layout.squares_per_cell, header.layout.stride
                ),
                (self.samples_per_side - 1).to_string(),
            );
        }
        if header.layout.stride != self.horizon_stride {
            return disagrees(
                "stride",
                header.layout.stride.to_string(),
                self.horizon_stride.to_string(),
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
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: i32 = -8;
    /// Small cells: 17 samples per side (16 squares), every 4th sample: 4 squares per cell.
    const SIDE: u32 = 17;
    const STRIDE: u32 = 4;
    const SOURCE: u64 = 0x5EED;

    fn step() -> HeightStep {
        HeightStep::new(STEP).expect("valid")
    }

    /// A region of 3 x 2 small cells, from cell (-1, -1).
    fn extent() -> CellRect {
        CellRect::new(CellCoord::new(-1, -1), 3, 2)
    }

    fn manifest() -> RegionManifest {
        RegionManifest {
            extent: extent(),
            samples_per_side: SIDE,
            spacing: 1.0,
            step: step(),
            source: SOURCE,
            layers: Vec::new(),
            horizon_stride: STRIDE,
            prop_kinds: Vec::new(),
        }
    }

    fn layout() -> HorizonLayout {
        HorizonLayout::for_region(&manifest(), STRIDE).expect("4 divides 16")
    }

    /// The height in steps at the world sample (x, z), varied enough that any wrong index
    /// shows.
    fn height(x: i64, z: i64) -> i32 {
        (x * 37 - z * 11 + (x * z).rem_euclid(7) * 5) as i32
    }

    /// The splat texel at the world sample (x, z).
    fn texel(x: i64, z: i64) -> [u8; 4] {
        [
            (x * 13 + z * 3).rem_euclid(256) as u8,
            (x * x + z).rem_euclid(256) as u8,
            (z * 29 - x).rem_euclid(256) as u8,
            (x ^ z).rem_euclid(256) as u8,
        ]
    }

    /// The world sample position of a cell's sample (i, j), `-1` and `SIDE` the border.
    fn world(cell: CellCoord, i: i64, j: i64) -> (i64, i64) {
        let squares = i64::from(SIDE - 1);
        (
            i64::from(cell.x) * squares + i,
            i64::from(cell.z) * squares + j,
        )
    }

    fn cell_with(coord: CellCoord, height: impl Fn(i64, i64) -> i32) -> Cell {
        let outer = i64::from(SIDE) + 2;
        let steps: Vec<i32> = (0..outer * outer)
            .map(|index| {
                let (x, z) = world(coord, index % outer - 1, index / outer - 1);
                height(x, z)
            })
            .collect();
        let side = i64::from(SIDE);
        let splat = (0..side * side)
            .flat_map(|index| {
                let (x, z) = world(coord, index % side, index / side);
                texel(x, z)
            })
            .collect();
        Cell::from_steps(coord, SIDE, step(), SOURCE, &steps, Some(splat)).expect("valid")
    }

    fn cell(coord: CellCoord) -> Cell {
        cell_with(coord, height)
    }

    /// Builds the horizon map from every cell, in the order given.
    fn build(cells: impl IntoIterator<Item = Cell>) -> Result<HorizonMap, HorizonBuildError> {
        let layout = layout();
        let mut builder = HorizonBuilder::new(layout, step(), SOURCE);
        for cell in cells {
            builder.add(&layout.contribution(&cell)?)?;
        }
        builder.finish()
    }

    fn region() -> HorizonMap {
        // in reverse order: the result does not depend on it
        let mut cells: Vec<Cell> = extent().cells().map(cell).collect();
        cells.reverse();
        build(cells).expect("builds")
    }

    /// The world sample position of horizon sample (x, z).
    fn horizon_world(x: u32, z: u32) -> (i64, i64) {
        let min = extent().min;
        let squares = i64::from(SIDE - 1);
        (
            i64::from(min.x) * squares + i64::from(x * STRIDE),
            i64::from(min.z) * squares + i64::from(z * STRIDE),
        )
    }

    #[test]
    fn the_layout_follows_the_region_and_the_stride() {
        let layout = layout();
        assert_eq!(layout.squares_per_cell, 4);
        assert_eq!(layout.cell_squares(), 16);
        assert_eq!((layout.samples_x(), layout.samples_z()), (13, 9));
        assert_eq!(layout.spacing(1.0), 4.0);
        assert_eq!(HorizonLayout::for_region(&manifest(), 3), None);
        assert_eq!(HorizonLayout::for_region(&manifest(), 0), None);
        // the test region's: 32 x 32 cells of 256 m, one sample every 8 m
        let mut test_region = manifest();
        test_region.extent = CellRect::new(CellCoord::new(-16, -16), 32, 32);
        test_region.samples_per_side = 257;
        let layout = HorizonLayout::for_region(&test_region, 8).expect("8 divides 256");
        assert_eq!((layout.samples_x(), layout.squares_per_cell), (1025, 32));
    }

    /// Every horizon sample is the cells' sample at its position, bit for bit, on the
    /// cells' borders and on the corners four cells share too.
    #[test]
    fn decimating_the_cells_gives_their_samples_bit_for_bit() {
        let map = region();
        let layout = map.layout();
        let heights = map.heights();
        for z in 0..layout.samples_z() {
            for x in 0..layout.samples_x() {
                let (wx, wz) = horizon_world(x, z);
                let at = (z * layout.samples_x() + x) as usize;
                assert_eq!(map.steps()[at], height(wx, wz), "sample ({x}, {z})");
                assert_eq!(
                    heights[at].to_bits(),
                    step().height(height(wx, wz)).to_bits()
                );
            }
        }
        // a corner shared by four cells: horizon sample (4, 4) is world sample (0, 0)
        assert_eq!(horizon_world(4, 4), (0, 0));
        assert_eq!(
            map.header().height_range(),
            (
                step().height(*map.steps().iter().min().expect("samples")),
                step().height(*map.steps().iter().max().expect("samples"))
            )
        );
    }

    /// The reference average: over the world texels of the stride x stride square centered
    /// on a horizon sample, inside the region, edge texels half, corners a quarter.
    fn reference_texel(x: u32, z: u32) -> [u8; 4] {
        let (cx, cz) = horizon_world(x, z);
        let squares = i64::from(SIDE - 1);
        let low = (
            i64::from(extent().min.x) * squares,
            i64::from(extent().min.z) * squares,
        );
        let high = (
            i64::from(extent().max.x) * squares,
            i64::from(extent().max.z) * squares,
        );
        let reach = i64::from(STRIDE / 2);
        let (mut sums, mut total) = ([0_f64; 4], 0.0);
        for wz in (cz - reach).max(low.1)..=(cz + reach).min(high.1) {
            for wx in (cx - reach).max(low.0)..=(cx + reach).min(high.0) {
                let edge = |d: i64| if d.abs() == reach { 0.5 } else { 1.0 };
                let weight = edge(wx - cx) * edge(wz - cz);
                for (sum, value) in sums.iter_mut().zip(texel(wx, wz)) {
                    *sum += weight * f64::from(value);
                }
                total += weight;
            }
        }
        sums.map(|sum| (sum / total).round() as u8)
    }

    #[test]
    fn the_splat_is_the_average_of_the_cells_texels_around_each_sample() {
        let map = region();
        let layout = map.layout();
        for z in 0..layout.samples_z() {
            for x in 0..layout.samples_x() {
                let at = (z * layout.samples_x() + x) as usize * 4;
                assert_eq!(
                    map.splat()[at..at + 4],
                    reference_texel(x, z),
                    "texel ({x}, {z})"
                );
            }
        }
    }

    #[test]
    fn the_window_weighs_texels_by_their_area_inside_the_square() {
        assert_eq!(
            window(8, 8, 256),
            [4, 5, 6, 7, 8, 9, 10, 11, 12].map(|p| { (p, if p == 4 || p == 12 { 1 } else { 2 }) })
        );
        // clipped at the cell's first texel and at its last owned one
        assert_eq!(window(0, 8, 256), [(0, 2), (1, 2), (2, 2), (3, 2), (4, 1)]);
        assert_eq!(
            window(256, 8, 255),
            [(252, 1), (253, 2), (254, 2), (255, 2)]
        );
        // an odd stride has no half texels
        assert_eq!(window(5, 3, 10), [(4, 2), (5, 2), (6, 2)]);
        assert_eq!(window(5, 1, 10), [(5, 2)]);
    }

    /// The horizon map keeps heights beyond one cell's 16 bits (D14 (b)): a ramp rising
    /// 10 m per meter, each cell under 256 m of relief, the region about 480 m, more than a
    /// single 16-bit base could hold.
    #[test]
    fn heights_beyond_one_cells_16_bits_are_kept() {
        let lifted = |x: i64, z: i64| height(x, z) + (x * 10 * 256) as i32;
        let map = build(extent().cells().map(|coord| cell_with(coord, lifted))).expect("builds");
        let (low, high) = map.header().height_range();
        assert!(high - low > 256.0, "{low} to {high}");
        let decoded = HorizonMap::decode(&map.encode()).expect("decodes");
        assert_eq!(decoded, map);
    }

    #[test]
    fn a_missing_cell_or_disagreeing_cells_are_refused() {
        let cells: Vec<Cell> = extent().cells().map(cell).collect();
        let error = build(cells[1..].iter().cloned()).expect_err("a cell is missing");
        assert!(
            matches!(error, HorizonBuildError::MissingSamples { count: 16, .. }),
            "{error:?}"
        );
        assert!(error.to_string().contains("missing"), "{error}");
        // a cell whose shared edge differs from its neighbor's
        let liar = cell_with(CellCoord::new(0, 0), |x, z| height(x, z) + 1);
        let error = build(cells[..4].iter().cloned().chain([liar])).expect_err("disagree");
        assert!(error.to_string().contains("different heights"), "{error}");
        let layout = layout();
        // a cell outside the region, of another size, without a splat map
        let outside = cell(CellCoord::new(2, 0));
        let message = layout
            .contribution(&outside)
            .expect_err("outside")
            .to_string();
        assert!(message.contains("outside"), "{message}");
        let small = Cell::from_steps(CellCoord::new(0, 0), 3, step(), SOURCE, &[0; 25], None)
            .expect("valid");
        let message = layout.contribution(&small).expect_err("size").to_string();
        assert!(message.contains("17"), "{message}");
        let bare = Cell::from_steps(
            CellCoord::new(0, 0),
            SIDE,
            step(),
            SOURCE,
            &vec![0; 19 * 19],
            None,
        )
        .expect("valid");
        let message = layout
            .contribution(&bare)
            .expect_err("no splat")
            .to_string();
        assert!(message.contains("no splat map"), "{message}");
    }

    /// The horizon map's ground answers on its samples, its edge normals are the same in
    /// both cells sharing an edge, and on the region's edge the normal is the one-sided
    /// difference's.
    #[test]
    fn the_horizon_maps_ground_answers_on_its_samples() {
        let map = region();
        let ground = map.ground(1.0);
        let layout = map.layout();
        assert_eq!(ground.len(), 6);
        assert_eq!(ground.grid().cell_size, 16.0);
        let heights = map.heights();
        for z in 0..layout.samples_z() {
            for x in 0..layout.samples_x() {
                let (wx, wz) = horizon_world(x, z);
                let found = ground.height(wx as f32, wz as f32);
                let at = (z * layout.samples_x() + x) as usize;
                assert_eq!(found, Some(heights[at]), "sample ({x}, {z})");
            }
        }
        // the edge between cells (-1, -1) and (0, -1): the same normal on both sides
        let left = ground.get(CellCoord::new(-1, -1)).expect("loaded");
        let right = ground.get(CellCoord::new(0, -1)).expect("loaded");
        for j in 0..5 {
            assert_eq!(
                left.sample_normal(4, j),
                right.sample_normal(0, j),
                "row {j}"
            );
        }
        // the region's -x edge: the one-sided difference
        let h = |x: u32, z: u32| heights[(z * layout.samples_x() + x) as usize];
        let one_sided = (h(1, 2) - h(0, 2)) / 4.0;
        let normal = left.sample_normal(0, 2);
        assert!(
            (-normal.x / normal.y - one_sided).abs() < 1e-4,
            "{normal} against a slope of {one_sided}"
        );
    }

    #[test]
    fn the_horizon_maps_pyramid_has_a_cell_per_leaf() {
        let map = region();
        let pyramid = map.pyramid();
        assert_eq!(pyramid.blocks(0), (3, 2));
        let cell = map
            .ground(1.0)
            .get(CellCoord::new(0, -1))
            .expect("loaded")
            .height_range();
        assert_eq!(pyramid.range(0, 1, 0), Some(cell));
    }

    #[test]
    fn the_horizon_map_round_trips_and_has_a_version() {
        let map = region();
        let bytes = map.encode();
        assert_eq!(&bytes[..8], HORIZON_MAGIC);
        assert_eq!(bytes[8..12], HORIZON_FORMAT_VERSION.to_le_bytes());
        assert_eq!(HorizonMap::decode(&bytes), Ok(map.clone()));
        let header = HorizonHeader::decode(&bytes[..HORIZON_HEADER_SIZE]).expect("header");
        assert_eq!(&header, map.header());
        assert_eq!(header.layout, layout());
    }

    #[test]
    fn an_unknown_section_is_skipped() {
        let map = region();
        let mut bytes = map.encode();
        write_section(&mut bytes, *b"NRML", b"a future section");
        assert_eq!(HorizonMap::decode(&bytes), Ok(map));
    }

    /// Every refusal names what is wrong.
    #[test]
    fn bad_horizon_bytes_are_refused_with_descriptive_errors() {
        let good = region().encode();
        let refused = |bytes: &[u8], text: &str| {
            let message = HorizonMap::decode(bytes).expect_err(text).to_string();
            assert!(message.contains(text), "{message} should mention {text:?}");
        };
        let header = HORIZON_HEADER_SIZE;
        let mut magic = good.clone();
        magic[0] = b'X';
        refused(&magic, "not a horizon map file");
        let mut version = good.clone();
        version[8] = 2;
        refused(&version, "version 2");
        refused(&good[..30], "truncated");
        refused(&good[..header + 6], "truncated");
        // an empty grid, a huge one, a stride of 0, a bad step
        for (at, value, text) in [
            (20, 0_u32, "0 x 2 cells"),
            (24, MAX_CELLS_PER_SIDE + 1, "x 4097 cells"),
            (28, 0, "of 0 squares"),
            (32, 0, "n at least 1"),
            (36, 40, "2^40"),
        ] {
            let mut bad = good.clone();
            bad[at..at + 4].copy_from_slice(&value.to_le_bytes());
            refused(&bad, text);
        }
        // a section longer than the file, sections of the wrong size, missing sections
        let mut past_end = good.clone();
        past_end[header + 4..header + 8].copy_from_slice(&999_999u32.to_le_bytes());
        refused(&past_end, "HI32");
        let mut short = good[..header].to_vec();
        write_section(&mut short, STEPS_TAG, &[0; 12]);
        refused(&short, "the heights section has 12 bytes");
        let mut no_splat = good[..header].to_vec();
        write_section(&mut no_splat, STEPS_TAG, &vec![0; 13 * 9 * 4]);
        refused(&no_splat, "no splat map");
        refused(&good[..header], "no heights");
        let mut short_splat = no_splat.clone();
        write_section(&mut short_splat, SPLAT_TAG, &[0; 5]);
        refused(&short_splat, "the splat map section has 5 bytes");
        // a header whose range lies
        let mut lying = good.clone();
        lying[40..44].copy_from_slice(&(-1_000_000i32).to_le_bytes());
        refused(&lying, "height range");
        // a height too large to be exact in f32
        let mut far = good.clone();
        far[header + 8..header + 12].copy_from_slice(&(1_i32 << 24).to_le_bytes());
        refused(&far, "too large to be exact");
    }

    #[test]
    fn a_horizon_map_disagreeing_with_its_manifest_is_refused() {
        let manifest = manifest();
        let header = *region().header();
        assert_eq!(manifest.check_horizon(&header), Ok(()));
        let mut extent = header;
        extent.layout.extent = CellRect::new(CellCoord::new(-1, -1), 3, 3);
        let mut squares = header;
        squares.layout.stride = 2;
        // the same squares per cell, sampled every 2nd sample instead of every 4th
        let mut strided = header;
        strided.layout.stride = STRIDE / 2;
        strided.layout.squares_per_cell *= 2;
        let mut stepped = header;
        stepped.step = HeightStep::new(-7).expect("valid");
        let mut stamped = header;
        stamped.source += 1;
        for (header, text) in [
            (extent, "extent"),
            (squares, "squares per cell"),
            (strided, "stride"),
            (stepped, "height step"),
            (stamped, "source stamp"),
        ] {
            let message = manifest.check_horizon(&header).expect_err(text).to_string();
            assert!(message.contains(text), "{message}");
        }
    }
}
