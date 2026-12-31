//! Present a shared cast once on the appropriate actor clock. Keep terminal phases long
//! enough to suppress a repeated start or completion after the caster comes into view.

use std::collections::BTreeMap;

use rol_protocol::{CastPhase, CastState, Position};
use rol_sim::TICKS_PER_SECOND;

const CUE_WINDOW_TICKS: f64 = 2.0 * TICKS_PER_SECOND as f64;
const CAST_FOLLOW_THROUGH_TICKS: f64 = 8.0;

#[derive(Clone, Copy)]
pub enum CastVisual {
    Windup { cast: CastState, age: f64 },
    Resolve { cast: CastState, age: f64 },
    Stop(u64),
}

struct Playback {
    cast: CastState,
    terminal: Option<(CastPhase, u64, Position)>,
    windup: bool,
    stopped: bool,
    resolved: bool,
}

#[derive(Default)]
pub struct CastTimeline {
    executions: BTreeMap<u64, Playback>,
    active: Vec<CastState>,
    poses: Vec<CastState>,
    visuals: Vec<CastVisual>,
}

impl CastTimeline {
    pub fn receive(&mut self, cast: CastState, phase: CastPhase, tick: u64) {
        let entry = self.executions.entry(cast.execution).or_insert(Playback {
            cast,
            terminal: None,
            windup: false,
            stopped: false,
            resolved: false,
        });
        if phase != CastPhase::Started && entry.terminal.is_none() {
            entry.terminal = Some((phase, tick, cast.epicenter));
        }
    }

    pub fn advance(&mut self, owner: u64, own_tick: f64, remote_tick: f64) {
        self.active.clear();
        self.poses.clear();
        self.visuals.clear();
        self.executions.retain(|&execution, entry| {
            let cast = entry.cast;
            let now = if cast.caster == owner {
                own_tick
            } else {
                remote_tick
            };
            let terminal = entry.terminal.filter(|(_, tick, _)| *tick as f64 <= now);
            let winding_up =
                terminal.is_none() && (cast.start as f64..cast.due as f64).contains(&now);
            if winding_up {
                self.active.push(cast);
                self.poses.push(cast);
                if !entry.windup && cast.caster != owner {
                    entry.windup = true;
                    let age = (now - cast.start as f64) / f64::from(TICKS_PER_SECOND);
                    self.visuals.push(CastVisual::Windup { cast, age });
                }
            }
            if !entry.stopped && (terminal.is_some() || now >= cast.due as f64) {
                entry.stopped = true;
                self.visuals.push(CastVisual::Stop(execution));
            }
            if let Some((CastPhase::Completed, tick, epicenter)) = terminal {
                let age_ticks = now - tick as f64;
                if age_ticks <= CAST_FOLLOW_THROUGH_TICKS {
                    self.poses.push(cast);
                }
                if !entry.resolved && age_ticks < CUE_WINDOW_TICKS {
                    entry.resolved = true;
                    self.visuals.push(CastVisual::Resolve {
                        cast: CastState { epicenter, ..cast },
                        age: age_ticks / f64::from(TICKS_PER_SECOND),
                    });
                }
            }
            now - (cast.due as f64) <= CUE_WINDOW_TICKS
        });
        self.active
            .sort_by_key(|cast| (cast.caster, cast.execution));
        self.poses.sort_by_key(|cast| (cast.caster, cast.execution));
    }

    pub fn active(&self, actor: u64) -> Option<CastState> {
        last_cast(&self.active, actor)
    }

    pub fn pose(&self, actor: u64) -> Option<CastState> {
        last_cast(&self.poses, actor)
    }

    pub fn visuals(&self) -> &[CastVisual] {
        &self.visuals
    }
}

fn last_cast(casts: &[CastState], actor: u64) -> Option<CastState> {
    let index = casts.partition_point(|cast| cast.caster <= actor);
    casts[..index]
        .last()
        .copied()
        .filter(|cast| cast.caster == actor)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cast(execution: u64) -> CastState {
        CastState {
            execution,
            caster: 2,
            skill: 1,
            epicenter: rol_protocol::Position {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            },
            start: 20,
            due: 32,
        }
    }

    #[test]
    fn the_completed_cue_uses_the_resolved_position_without_moving_the_windup() {
        let mut timeline = CastTimeline::default();
        let first = cast(9);
        let resolved = CastState {
            epicenter: Position {
                x: 5.0,
                ..first.epicenter
            },
            ..first
        };
        timeline.receive(first, CastPhase::Started, first.start);
        timeline.receive(resolved, CastPhase::Completed, first.due);
        timeline.advance(1, 31.0, 31.0);
        assert!(matches!(timeline.visuals(), [CastVisual::Windup { cast, .. }] if *cast == first));
        timeline.advance(1, 32.0, 32.0);
        assert!(
            matches!(timeline.visuals(), [CastVisual::Stop(9), CastVisual::Resolve { cast, .. }] if *cast == resolved)
        );
    }

    #[test]
    fn a_late_or_resumed_cast_plays_once_and_expired_cues_stay_hidden() {
        let mut timeline = CastTimeline::default();
        let first = cast(9);
        timeline.receive(first, CastPhase::Started, 20);
        timeline.advance(1, 29.0, 26.0);
        assert_eq!(timeline.active(2), Some(first));
        assert!(matches!(timeline.visuals(), [CastVisual::Windup { age, .. }] if *age == 0.3));

        timeline.receive(first, CastPhase::Started, 20);
        timeline.advance(1, 30.0, 27.0);
        assert!(timeline.visuals().is_empty());
        timeline.receive(first, CastPhase::Cancelled, 28);
        timeline.advance(1, 31.0, 28.0);
        assert!(matches!(timeline.visuals(), [CastVisual::Stop(9)]));
        assert_eq!(timeline.pose(2), None);

        let second = cast(10);
        timeline.receive(second, CastPhase::Completed, 32);
        timeline.advance(1, 36.0, 33.0);
        assert!(
            matches!(timeline.visuals(), [CastVisual::Stop(10), CastVisual::Resolve { age, .. }] if *age == 0.05)
        );
        timeline.receive(second, CastPhase::Completed, 32);
        timeline.receive(second, CastPhase::Started, 20);
        timeline.advance(1, 37.0, 34.0);
        assert!(timeline.visuals().is_empty());
        timeline.advance(1, 120.0, 100.0);
        timeline.receive(second, CastPhase::Completed, 32);
        timeline.advance(1, 121.0, 101.0);
        assert!(
            !timeline
                .visuals()
                .iter()
                .any(|cue| matches!(cue, CastVisual::Resolve { .. }))
        );
    }
}
