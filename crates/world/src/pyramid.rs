//! A **min/max pyramid** of heights (milestone 8): the lowest and highest height of every
//! block of a grid of samples, at several block sizes. The terrain's level of detail needs
//! a box around every piece of terrain it may draw, to leave out the pieces outside the
//! view (frustum culling) and to choose each piece's level by its distance; a cell's own
//! height range (its header's) covers the whole cell, too loose for the pieces inside it.
//!
//! Level 0 holds the smallest blocks (the leaves), `leaf` squares per side; each next level
//! merges 2 x 2 blocks of the level below, until one block covers the whole grid. Blocks
//! share their edge samples with their neighbors, as cells do, so a block's range covers
//! every sample a piece of terrain over it can touch. A grid whose side is not a power of
//! two times the leaf has narrower blocks on its far edges.

/// One level of a pyramid: its blocks along x and z, and their (lowest, highest) heights,
/// row by row.
#[derive(Debug, Clone, PartialEq)]
struct Level {
    blocks_x: u32,
    blocks_z: u32,
    ranges: Vec<(f32, f32)>,
}

/// The lowest and highest heights of a grid's blocks, at every level.
#[derive(Debug, Clone, PartialEq)]
pub struct RangePyramid {
    levels: Vec<Level>,
}

impl RangePyramid {
    /// The pyramid of `samples_x` x `samples_z` heights (row by row) with leaves of `leaf`
    /// squares per side.
    pub fn new(samples_x: u32, samples_z: u32, heights: &[f32], leaf: u32) -> Self {
        assert!(
            samples_x >= 2 && samples_z >= 2 && leaf >= 1,
            "a grid of squares"
        );
        assert_eq!(
            heights.len(),
            samples_x as usize * samples_z as usize,
            "one height per sample"
        );
        let (blocks_x, blocks_z) = (
            (samples_x - 1).div_ceil(leaf),
            (samples_z - 1).div_ceil(leaf),
        );
        let leaves: Vec<(f32, f32)> = (0..blocks_z)
            .flat_map(|bz| (0..blocks_x).map(move |bx| (bx, bz)))
            .map(|(bx, bz)| {
                let rows = bz * leaf..=((bz + 1) * leaf).min(samples_z - 1);
                let columns = bx * leaf..=((bx + 1) * leaf).min(samples_x - 1);
                rows.flat_map(|j| {
                    columns
                        .clone()
                        .map(move |i| heights[(j * samples_x + i) as usize])
                })
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), h| {
                    (low.min(h), high.max(h))
                })
            })
            .collect();
        let mut levels = vec![Level {
            blocks_x,
            blocks_z,
            ranges: leaves,
        }];
        while let Some(&Level {
            blocks_x: x,
            blocks_z: z,
            ranges: ref below,
        }) = levels.last()
            && (x > 1 || z > 1)
        {
            let (next_x, next_z) = (x.div_ceil(2), z.div_ceil(2));
            let merged: Vec<(f32, f32)> = (0..next_z)
                .flat_map(|bz| (0..next_x).map(move |bx| (bx, bz)))
                .map(|(bx, bz)| {
                    let children = [(0, 0), (1, 0), (0, 1), (1, 1)];
                    children
                        .iter()
                        .map(|&(dx, dz)| (2 * bx + dx, 2 * bz + dz))
                        .filter(|&(cx, cz)| cx < x && cz < z)
                        .map(|(cx, cz)| below[(cz * x + cx) as usize])
                        .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), (a, b)| {
                            (low.min(a), high.max(b))
                        })
                })
                .collect();
            levels.push(Level {
                blocks_x: next_x,
                blocks_z: next_z,
                ranges: merged,
            });
        }
        Self { levels }
    }

    /// Levels, from the leaves (0) to the single block covering everything.
    pub fn level_count(&self) -> usize {
        self.levels.len()
    }

    /// Blocks along x and z at `level`.
    pub fn blocks(&self, level: usize) -> (u32, u32) {
        let level = &self.levels[level];
        (level.blocks_x, level.blocks_z)
    }

    /// The (lowest, highest) height of block `(x, z)` at `level`, or `None` outside.
    pub fn range(&self, level: usize, x: u32, z: u32) -> Option<(f32, f32)> {
        let level = self.levels.get(level)?;
        (x < level.blocks_x && z < level.blocks_z)
            .then(|| level.ranges[(z * level.blocks_x + x) as usize])
    }

    /// The whole grid's (lowest, highest) height.
    pub fn whole(&self) -> (f32, f32) {
        self.levels.last().expect("at least one level").ranges[0]
    }

    /// The ranges stored: what the pyramid costs, in ranges.
    pub fn len(&self) -> usize {
        self.levels.iter().map(|level| level.ranges.len()).sum()
    }

    /// Never empty: a grid has at least one square.
    pub fn is_empty(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Heights varied enough that any wrong block shows.
    fn grid(samples_x: u32, samples_z: u32) -> Vec<f32> {
        (0..samples_x * samples_z)
            .map(|index| {
                let (i, j) = ((index % samples_x) as f32, (index / samples_x) as f32);
                (i * 0.37).sin() * 20.0 + (j * 0.21).cos() * 13.0 + i * 0.1 - j * 0.05
            })
            .collect()
    }

    /// The range of the samples a block covers, counted directly.
    fn direct(
        heights: &[f32],
        samples_x: u32,
        samples_z: u32,
        size: u32,
        x: u32,
        z: u32,
    ) -> (f32, f32) {
        let mut range = (f32::INFINITY, f32::NEG_INFINITY);
        for j in z * size..=((z + 1) * size).min(samples_z - 1) {
            for i in x * size..=((x + 1) * size).min(samples_x - 1) {
                let h = heights[(j * samples_x + i) as usize];
                range = (range.0.min(h), range.1.max(h));
            }
        }
        range
    }

    /// A cell's pyramid: 257 x 257 samples, 32 m leaves: 8 x 8 + 4 x 4 + 2 x 2 + 1 = 85
    /// ranges, each exactly its block's.
    #[test]
    fn a_cells_pyramid_has_85_exact_ranges() {
        let heights = grid(257, 257);
        let pyramid = RangePyramid::new(257, 257, &heights, 32);
        assert_eq!(pyramid.level_count(), 4);
        assert_eq!(pyramid.len(), 85);
        for level in 0..4 {
            let size = 32 << level;
            let (blocks_x, blocks_z) = pyramid.blocks(level);
            assert_eq!((blocks_x, blocks_z), (8 >> level, 8 >> level));
            for z in 0..blocks_z {
                for x in 0..blocks_x {
                    assert_eq!(
                        pyramid.range(level, x, z),
                        Some(direct(&heights, 257, 257, size, x, z)),
                        "level {level}, block ({x}, {z})"
                    );
                }
            }
        }
        assert_eq!(pyramid.whole(), direct(&heights, 257, 257, 256, 0, 0));
        assert_eq!(pyramid.range(0, 8, 0), None);
    }

    /// A grid that is not a power of two times the leaf: narrower blocks on the far edges,
    /// each still exactly its samples' range.
    #[test]
    fn a_grid_of_any_size_gets_exact_ranges() {
        let (samples_x, samples_z) = (3 * 32 + 1, 5 * 32 + 1);
        let heights = grid(samples_x, samples_z);
        let pyramid = RangePyramid::new(samples_x, samples_z, &heights, 32);
        assert_eq!(pyramid.blocks(0), (3, 5));
        assert_eq!(pyramid.blocks(1), (2, 3));
        assert_eq!(pyramid.blocks(2), (1, 2));
        assert_eq!(pyramid.blocks(3), (1, 1));
        for level in 0..pyramid.level_count() {
            let size = 32 << level;
            let (blocks_x, blocks_z) = pyramid.blocks(level);
            for z in 0..blocks_z {
                for x in 0..blocks_x {
                    assert_eq!(
                        pyramid.range(level, x, z),
                        Some(direct(&heights, samples_x, samples_z, size, x, z)),
                        "level {level}, block ({x}, {z})"
                    );
                }
            }
        }
    }
}
