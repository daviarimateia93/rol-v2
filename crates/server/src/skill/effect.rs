//! Tick-based effects kept by their recipients. Refreshes keep the poison pulse schedule.

use rol_sim::Tick;

use super::after;
use crate::id::PlayerId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectKind {
    Haste,
    Slow,
    Poison,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimedEffect {
    pub kind: EffectKind,
    pub source: PlayerId,
    pub start: Tick,
    pub expiry: Tick,
    speed_percent: i16,
    pulse: Option<PulseSchedule>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PulseSchedule {
    next: Tick,
    interval: u64,
    damage: u32,
}

impl TimedEffect {
    pub(crate) fn speed(
        kind: EffectKind,
        source: PlayerId,
        now: Tick,
        duration: u64,
        speed_percent: i16,
    ) -> Self {
        Self {
            kind,
            source,
            start: now,
            expiry: after(now, duration),
            speed_percent,
            pulse: None,
        }
    }

    pub(crate) fn poison(
        source: PlayerId,
        now: Tick,
        duration: u64,
        interval: u64,
        damage: u32,
    ) -> Self {
        Self {
            kind: EffectKind::Poison,
            source,
            start: now,
            expiry: after(now, duration),
            speed_percent: 0,
            pulse: Some(PulseSchedule {
                next: after(now, interval),
                interval,
                damage,
            }),
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TimedEffects([Option<TimedEffect>; 3]);

impl TimedEffects {
    pub(crate) fn iter(self) -> impl Iterator<Item = TimedEffect> {
        self.0.into_iter().flatten()
    }

    pub(crate) fn contains(self, kind: EffectKind) -> bool {
        self.0[kind as usize].is_some()
    }

    pub(crate) fn apply(&mut self, mut effect: TimedEffect) -> TimedEffect {
        let slot = &mut self.0[effect.kind as usize];
        if let (Some(old), Some(pulse)) = (slot.and_then(|value| value.pulse), &mut effect.pulse) {
            pulse.next = old.next;
        }
        *slot = Some(effect);
        effect
    }

    pub(crate) fn retain(
        &mut self,
        keep: impl Fn(TimedEffect) -> bool,
    ) -> [Option<TimedEffect>; 3] {
        self.0.each_mut().map(|slot| {
            if slot.is_some_and(|effect| !keep(effect)) {
                slot.take()
            } else {
                None
            }
        })
    }

    pub(crate) fn due_poison(&mut self, tick: Tick) -> Option<(PlayerId, u32)> {
        let effect = self.0[EffectKind::Poison as usize].as_mut()?;
        let pulse = effect.pulse.as_mut()?;
        if tick < pulse.next || tick >= effect.expiry {
            return None;
        }
        pulse.next = after(pulse.next, pulse.interval);
        Some((effect.source, pulse.damage))
    }

    pub(crate) fn movement_speed(self, permanent: f32) -> f32 {
        let percent: i16 = self.iter().map(|effect| effect.speed_percent).sum();
        permanent * (1.0 + f32::from(percent) / 100.0)
    }
}
