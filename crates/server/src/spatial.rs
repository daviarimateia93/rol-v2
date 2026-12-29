//! Where players stand, for questions of distance (milestone 14, D2 (x)): "who stands within d of
//! this point". The **area of interest** asks it for every connection after every tick (who each
//! client is told about), and milestone 15's rules will (who a monster notices, whom an area
//! skill reaches), so it lives in the domain. A rule context: the second layer of the domain,
//! above the ids it names, below the aggregates; it owns no entity, only where each one stands.
//!
//! **A uniform grid of buckets** of [`BUCKET`] meters, aligned with the 256 m cells: each player
//! is kept in the bucket under it, and a question looks only at the buckets the circle touches,
//! so a tick costs about players times their neighbors, never players squared. Buckets are a
//! `BTreeMap` and answers sorted by id, so every walk over them has one order
//! (docs/CONVENTIONS.md, section 6).

use std::collections::{BTreeMap, BTreeSet};

use glam::Vec2;

use crate::id::PlayerId;

/// A bucket's side, in meters: a divisor of the 256 m cell (data, provisional).
pub const BUCKET: f32 = 64.0;

/// A bucket's integer coordinates.
type Bucket = (i32, i32);

fn bucket_of(at: Vec2) -> Bucket {
    (
        (at.x / BUCKET).floor() as i32,
        (at.y / BUCKET).floor() as i32,
    )
}

/// Every player's position seen from above, in buckets.
#[derive(Debug, Clone, PartialEq)]
pub struct SpatialIndex<Id = PlayerId> {
    buckets: BTreeMap<Bucket, BTreeSet<Id>>,
    positions: BTreeMap<Id, Vec2>,
}

impl<Id> Default for SpatialIndex<Id> {
    fn default() -> Self {
        Self {
            buckets: BTreeMap::new(),
            positions: BTreeMap::new(),
        }
    }
}

impl<Id: Copy + Ord> SpatialIndex<Id> {
    pub fn new() -> Self {
        Self::default()
    }

    /// `player` stands at `at` (x, z): placed, or moved to its new bucket.
    pub fn place(&mut self, player: Id, at: Vec2) {
        if let Some(before) = self.positions.insert(player, at) {
            let (old, new) = (bucket_of(before), bucket_of(at));
            if old == new {
                return;
            }
            self.forget_in(old, player);
        }
        self.buckets
            .entry(bucket_of(at))
            .or_default()
            .insert(player);
    }

    /// `player` is gone.
    pub fn remove(&mut self, player: Id) {
        if let Some(at) = self.positions.remove(&player) {
            self.forget_in(bucket_of(at), player);
        }
    }

    fn forget_in(&mut self, bucket: Bucket, player: Id) {
        if let Some(players) = self.buckets.get_mut(&bucket) {
            players.remove(&player);
            if players.is_empty() {
                self.buckets.remove(&bucket);
            }
        }
    }

    /// Where `player` stands, if it is known.
    pub fn position(&self, player: Id) -> Option<Vec2> {
        self.positions.get(&player).copied()
    }

    /// Every player within `distance` of `center` (edges included), with its distance, by id.
    pub fn within(&self, center: Vec2, distance: f32) -> Vec<(Id, f32)> {
        let (low, high) = (
            bucket_of(center - Vec2::splat(distance)),
            bucket_of(center + Vec2::splat(distance)),
        );
        let mut found: Vec<(Id, f32)> = self
            .buckets
            .range((low.0, i32::MIN)..=(high.0, i32::MAX))
            .filter(|((_, z), _)| (low.1..=high.1).contains(z))
            .flat_map(|(_, players)| players)
            .filter_map(|&player| {
                let gap = self.positions[&player].distance(center);
                (gap <= distance).then_some((player, gap))
            })
            .collect();
        found.sort_by_key(|&(player, _)| player);
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn players_are_found_by_distance_across_buckets() {
        let mut index = SpatialIndex::new();
        let (a, b, c) = (PlayerId::new(1), PlayerId::new(2), PlayerId::new(3));
        index.place(a, Vec2::new(10.0, 10.0));
        index.place(b, Vec2::new(-50.0, 70.0));
        index.place(c, Vec2::new(500.0, 10.0));
        let near: Vec<PlayerId> = index
            .within(Vec2::new(0.0, 0.0), 100.0)
            .into_iter()
            .map(|(player, _)| player)
            .collect();
        assert_eq!(near, [a, b]);
        // the edge is in
        assert_eq!(index.within(Vec2::new(10.0, 0.0), 10.0), [(a, 10.0)]);
        index.place(c, Vec2::new(20.0, -30.0));
        assert_eq!(index.within(Vec2::new(0.0, 0.0), 100.0).len(), 3);
        index.remove(b);
        assert_eq!(index.within(Vec2::new(0.0, 0.0), 100.0).len(), 2);
        assert_eq!(index.position(b), None);
        assert_eq!(index.position(c), Some(Vec2::new(20.0, -30.0)));
    }
}
