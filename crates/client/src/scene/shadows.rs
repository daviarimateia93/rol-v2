//! The shadows' presentation rules (milestone 12): how far shadows reach, and which casters
//! cast. The math of the cascades is `render::shadow`; this is what the world chooses.
//!
//! **The reach** (D1 (b) with (y), and the owner's addition): shadows end where the trees
//! become impostors, which neither cast nor receive, so nothing is shadowed on one side of the
//! switch and not on the other. The reach is the smallest impostor distance of a kind with an
//! impostor; the scene or the command line may ask for less, never for more: a larger reach is
//! clamped to it, and the kind is named in the log.

/// Where shadows end, and the warning to log when the reach asked for was clamped.
#[derive(Debug, Clone, PartialEq)]
pub struct Reach {
    pub meters: f32,
    pub clamped: Option<String>,
}

/// The reach: `asked` (the smallest of the scene's own and the command line's, if any), within
/// `impostor` (the smallest impostor distance of a kind with an impostor, and that kind's name);
/// with no kind having an impostor, `asked` or `without_impostors`.
pub fn shadow_reach(
    asked: Option<f32>,
    impostor: Option<(f32, &str)>,
    without_impostors: f32,
) -> Reach {
    match (asked, impostor) {
        (Some(asked), Some((distance, kind))) if asked > distance => Reach {
            meters: distance,
            clamped: Some(format!(
                "a shadow reach of {asked} m was asked for, beyond the impostor distance of prop \
                 kind {kind:?} ({distance} m): the reach is {distance} m, so no impostor stands \
                 shadowless next to shadowed meshes"
            )),
        },
        (Some(asked), _) => Reach {
            meters: asked,
            clamped: None,
        },
        (None, Some((distance, _))) => Reach {
            meters: distance,
            clamped: None,
        },
        (None, None) => Reach {
            meters: without_impostors,
            clamped: None,
        },
    }
}

/// The smaller of two optional limits.
pub fn smallest(a: Option<f32>, b: Option<f32>) -> Option<f32> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `[check: shadow reach tests]` (D1 (y), the owner's addition): by default the reach is the
    /// smallest impostor distance; a smaller one asked for is kept; a larger one is clamped and
    /// the kind named; without impostors, the asked reach or the scene's fallback.
    #[test]
    fn the_reach_follows_the_impostor_distance() {
        let tree = Some((200.0, "tree"));
        assert_eq!(shadow_reach(None, tree, 150.0).meters, 200.0);
        assert_eq!(shadow_reach(None, tree, 150.0).clamped, None);
        let kept = shadow_reach(Some(120.0), tree, 150.0);
        assert_eq!((kept.meters, kept.clamped), (120.0, None));
        let clamped = shadow_reach(Some(300.0), tree, 150.0);
        assert_eq!(clamped.meters, 200.0);
        let warning = clamped.clamped.expect("a warning");
        assert!(
            warning.contains("\"tree\"") && warning.contains("300"),
            "{warning}"
        );
        // the impostor distance moved closer: the reach moves with it
        assert_eq!(
            shadow_reach(None, Some((150.0, "tree")), 150.0).meters,
            150.0
        );
        assert_eq!(
            shadow_reach(Some(180.0), Some((150.0, "tree")), 150.0).meters,
            150.0
        );
        // no kind has an impostor
        assert_eq!(shadow_reach(None, None, 175.0).meters, 175.0);
        assert_eq!(shadow_reach(Some(90.0), None, 175.0).meters, 90.0);
        assert_eq!(smallest(Some(3.0), Some(2.0)), Some(2.0));
        assert_eq!(smallest(None, Some(2.0)), Some(2.0));
        assert_eq!(smallest(None, None), None);
    }
}
