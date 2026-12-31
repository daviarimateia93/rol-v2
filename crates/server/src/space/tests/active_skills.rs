use super::*;
use crate::{CastTarget, SkillEffect};

const MEND: Skill = Skill {
    id: 7,
    reach: 8.0,
    cast_ticks: 8,
    cooldown_ticks: 50,
    mana_cost: 6,
    effect: SkillEffect::Heal { health: 16 },
};
pub(super) const WIND: Skill = Skill {
    id: 8,
    reach: 0.0,
    cast_ticks: 4,
    cooldown_ticks: 90,
    mana_cost: 5,
    effect: SkillEffect::Haste {
        percent: 10,
        duration: 60,
    },
};
const THORN: Skill = Skill {
    id: 9,
    reach: 8.0,
    cast_ticks: 8,
    cooldown_ticks: 45,
    mana_cost: 8,
    effect: SkillEffect::Binding {
        damage: 9,
        slow_percent: 20,
        slow_duration: 60,
        poison_damage: 2,
        poison_duration: 70,
        pulse_interval: 20,
    },
};

fn through(space: &mut Space<Heightmap>, until: u64) {
    while space.tick().number() < until {
        space.step();
    }
}

fn actor(id: u64) -> CastTarget {
    CastTarget::Actor(ActorId::new(id))
}

#[test]
fn healing_pays_at_resolution_and_the_shared_deadline_has_an_inclusive_ready_tick() {
    let mut space = space(3).with_skills([MEND, WIND, THORN]);
    let healer = space.enter("healer").unwrap();
    let ally = space.enter("ally").unwrap();
    let monster = space
        .spawn_monster(test_monster(), SPAWN + 8.0 * Vec2::Y)
        .unwrap();
    assert_eq!(
        space.cast_skill(healer, MEND.id, actor(monster.number())),
        Err(CastDenial::InvalidTarget)
    );
    assert_eq!(
        space.cast_skill(healer, THORN.id, CastTarget::SelfTarget),
        Err(CastDenial::InvalidTarget)
    );
    // Entry is at tick 1, so its first 2 mana recovery is due at tick 21.
    through(&mut space, 12);
    let execution = space
        .cast_skill(healer, MEND.id, actor(ally.number()))
        .unwrap();
    assert_eq!(space.player(healer).unwrap().mana(), 24);
    through(&mut space, 20);
    assert_eq!(
        space.cast_skill(healer, WIND.id, CastTarget::SelfTarget),
        Err(CastDenial::AlreadyCasting)
    );
    assert_eq!(space.player(healer).unwrap().mana(), 24);
    space.step();
    let caster = space.player(healer).unwrap();
    assert_eq!(caster.mana(), 20);
    assert_eq!(caster.cooldown_until(MEND.id), Some(Tick::new(71)));
    assert_eq!(caster.global_cooldown(), Tick::new(26));
    assert!(space.take_events().contains(&DomainEvent::SkillHeal {
        execution,
        caster: healer,
        target: ally,
        applied: 0,
        health: 100,
        tick: Tick::new(21),
    }));
    through(&mut space, 24);
    assert_eq!(
        space.cast_skill(healer, WIND.id, CastTarget::SelfTarget),
        Err(CastDenial::GlobalCooldown)
    );
    space.step();
    assert!(
        space
            .cast_skill(healer, WIND.id, CastTarget::SelfTarget)
            .is_ok()
    );
}

#[test]
fn insufficient_mana_refuses_a_ready_skill_without_mutating_the_caster() {
    let mend = Skill {
        mana_cost: 24,
        ..MEND
    };
    let mut space = space(1).with_skills([mend, WIND]);
    let caster = space.enter("caster").unwrap();
    space
        .cast_skill(caster, mend.id, CastTarget::SelfTarget)
        .unwrap();
    through(&mut space, 13);
    space.take_events();

    let player = space.player(caster).unwrap();
    assert_eq!(player.mana(), 0);
    assert_eq!(player.global_cooldown(), Tick::new(14));
    assert_eq!(
        space.cast_skill(caster, WIND.id, CastTarget::SelfTarget),
        Err(CastDenial::InsufficientMana),
    );
    let player = space.player(caster).unwrap();
    assert_eq!(player.mana(), 0);
    assert_eq!(player.global_cooldown(), Tick::new(14));
    assert_eq!(player.cooldown_until(WIND.id), None);
    assert!(space.take_events().is_empty());
}

#[test]
fn actor_cast_rechecks_range_and_resolves_healing_at_the_target_position() {
    let mut space = space(2).with_skills([MEND]);
    let healer = space.enter("healer").unwrap();
    let ally = space.enter("ally").unwrap();
    space
        .players
        .get_mut(&ally)
        .unwrap()
        .take_damage(10, Tick::ZERO);
    let execution = space
        .cast_skill(healer, MEND.id, actor(ally.number()))
        .unwrap();
    space.teleport(ally, SPAWN + Vec2::X * 9.0).unwrap();
    through(&mut space, 9);
    let events = space.take_events();
    assert!(events.contains(&DomainEvent::CastRevalidationFailed {
        caster: healer,
        execution,
        reason: CastDenial::OutOfReach,
        tick: Tick::new(9),
    }));
    assert_eq!(
        events
            .iter()
            .filter(|event| {
                matches!(
                    event,
                    DomainEvent::CastChanged {
                        phase: CastPhase::Cancelled,
                        ..
                    }
                )
            })
            .count(),
        1
    );
    assert_eq!(space.player(healer).unwrap().mana(), 24);
    assert_eq!(space.player(healer).unwrap().cooldown_until(MEND.id), None);
    assert_eq!(space.player(ally).unwrap().health(), 90);

    space.teleport(ally, SPAWN + Vec2::X * 2.0).unwrap();
    let execution = space
        .cast_skill(healer, MEND.id, actor(ally.number()))
        .unwrap();
    space.walk_to(ally, SPAWN + Vec2::X * 5.0).unwrap();
    through(&mut space, 18);
    let ally_at = space.player(ally).unwrap().position();
    let events = space.take_events();
    assert!(events.contains(&DomainEvent::SkillHeal {
        execution,
        caster: healer,
        target: ally,
        applied: 10,
        health: 100,
        tick: Tick::new(18),
    }));
    assert!(events.iter().any(|event| matches!(event, DomainEvent::CastChanged {
        cast, phase: CastPhase::Completed, ..
    } if cast.execution == execution && cast.epicenter == ally_at && horizontal(ally_at).x > SPAWN.x + 2.0)));
}

#[test]
fn timed_speed_is_announced_on_the_first_step_and_expires_on_its_deadline() {
    let mut space = space(2).with_skills([WIND]);
    let runner = space.enter("runner").unwrap();
    space
        .cast_skill(runner, WIND.id, CastTarget::SelfTarget)
        .unwrap();
    through(&mut space, 5);
    assert!(
        space
            .player(runner)
            .unwrap()
            .active_effects()
            .any(|effect| effect.expiry == Tick::new(65))
    );
    space.teleport(runner, SPAWN + Vec2::X).unwrap();
    space.walk_to(runner, SPAWN + Vec2::X * 22.0).unwrap();
    space.take_events();
    space.step();
    let player = space.player(runner).unwrap();
    assert!((player.position().x - (SPAWN.x + 1.275)).abs() < 0.001);
    assert!(
        space
            .take_events()
            .iter()
            .any(|event| matches!(event, DomainEvent::WalkChanged {
        player, walk
    } if *player == runner && walk.start == Tick::new(6) && walk.speed == 5.5))
    );
    through(&mut space, 64);
    let before = space.player(runner).unwrap().position();
    space.take_events();
    space.prepare_tick();
    assert!(
        space
            .player(runner)
            .unwrap()
            .active_effects()
            .next()
            .is_none()
    );
    space.step();
    assert!((space.player(runner).unwrap().position().x - before.x - 0.25).abs() < 0.001);
    assert!(
        space
            .take_events()
            .iter()
            .any(|event| matches!(event, DomainEvent::WalkChanged {
        player, walk
    } if *player == runner && walk.start == Tick::new(65) && walk.speed == 5.0))
    );
}

#[test]
fn poison_refresh_preserves_a_due_pulse_and_transfers_only_future_credit() {
    let mut space = space(3).with_skills([THORN]);
    let first = space.enter("first").unwrap();
    let next = space.enter("next").unwrap();
    let target = space
        .spawn_monster(test_monster(), SPAWN + Vec2::X * 5.0)
        .unwrap();
    space
        .cast_skill(first, THORN.id, actor(target.number()))
        .unwrap();
    through(&mut space, 9);
    assert_eq!(space.monster(target).unwrap().health(), 54);
    space.step();
    assert!(space.take_events().iter().any(
        |event| matches!(event, DomainEvent::MonsterWalkChanged {
        monster, walk
    } if *monster == target && walk.start == Tick::new(10) && (walk.speed - 3.6).abs() < 0.001)
    ));
    through(&mut space, 20);
    space
        .cast_skill(next, THORN.id, actor(target.number()))
        .unwrap();
    through(&mut space, 29);
    let events = space.take_events();
    let pulse = events
        .iter()
        .position(|event| {
            matches!(event, DomainEvent::PoisonPulse {
        source, target: victim, damage: 2, tick, ..
    } if *source == first && *victim == target && *tick == Tick::new(29))
        })
        .unwrap();
    let refresh = events
        .iter()
        .position(|event| {
            matches!(event, DomainEvent::EffectChanged {
        effect, active: true, tick, ..
    } if effect.kind == EffectKind::Poison && effect.source == next && *tick == Tick::new(29))
        })
        .unwrap();
    assert!(pulse < refresh);

    through(&mut space, 49);
    assert!(
        space
            .take_events()
            .iter()
            .any(|event| matches!(event, DomainEvent::PoisonPulse {
        source, target: victim, damage: 2, tick, ..
    } if *source == next && *victim == target && *tick == Tick::new(49)))
    );
    space.leave(next).unwrap();
    assert!(
        space
            .monster(target)
            .unwrap()
            .active_effects()
            .all(|effect| effect.kind != EffectKind::Poison)
    );
    assert!(
        space
            .take_events()
            .iter()
            .any(|event| matches!(event, DomainEvent::EffectChanged {
        effect, active: false, tick, ..
    } if effect.kind == EffectKind::Poison && *tick == Tick::new(50)))
    );
    through(&mut space, 69);
    assert!(
        !space
            .take_events()
            .iter()
            .any(|event| matches!(event, DomainEvent::PoisonPulse { .. }))
    );
}

#[test]
fn a_lethal_poison_pulse_cancels_a_due_cast_once_and_resolves_rewards() {
    let mut space = space(3).with_skills([THORN]);
    let first = space.enter("first").unwrap();
    let next = space.enter("next").unwrap();
    let target = space
        .spawn_monster(
            MonsterFactory {
                magical_resistance: 1,
                combat: combat(9),
                ..test_monster()
            },
            SPAWN + Vec2::X * 4.0,
        )
        .unwrap();
    space
        .cast_skill(first, THORN.id, actor(target.number()))
        .unwrap();
    through(&mut space, 9);
    assert_eq!(space.monster(target).unwrap().health(), 1);
    through(&mut space, 20);
    let due = space
        .cast_skill(next, THORN.id, actor(target.number()))
        .unwrap();
    through(&mut space, 29);
    let events = space.take_events();
    assert!(events.contains(&DomainEvent::PoisonPulse {
        source: first,
        target,
        damage: 1,
        health: 0,
        tick: Tick::new(29),
    }));
    assert!(events.contains(&DomainEvent::CastRevalidationFailed {
        caster: next,
        execution: due,
        reason: CastDenial::TargetDead,
        tick: Tick::new(29),
    }));
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event, DomainEvent::Death { .. }))
            .count(),
        1
    );
    assert_eq!(
        events
            .iter()
            .filter(
                |event| matches!(event, DomainEvent::DropCreated { drop } if drop.owner == first)
            )
            .count(),
        1
    );
    assert_eq!(space.player(next).unwrap().mana(), 24);
    assert!(
        space
            .monster(target)
            .unwrap()
            .active_effects()
            .next()
            .is_none()
    );
}

#[test]
fn a_dead_poison_source_keeps_pulse_and_loot_credit_without_receiving_experience() {
    use crate::space::fight::HitKind;
    let mut space = super::progression::advancing_space().with_skills([THORN]);
    let poisoner = space.enter("poisoner").unwrap();
    let ally = space.enter("ally").unwrap();
    space.teleport(ally, SPAWN + Vec2::X * 3.0).unwrap();
    let target = space
        .spawn_monster(
            MonsterFactory {
                magical_resistance: 1,
                combat: combat(16),
                experience: 15,
                ..test_monster()
            },
            SPAWN + Vec2::X * 5.0,
        )
        .unwrap();
    space.hit_monster(
        ally,
        target,
        1,
        HitKind::Melee { critical: false },
        Tick::new(1),
    );
    space
        .cast_skill(poisoner, THORN.id, actor(target.number()))
        .unwrap();
    through(&mut space, 9);
    space
        .players
        .get_mut(&poisoner)
        .unwrap()
        .take_damage(99, Tick::new(9));
    space
        .spawn_monster(
            MonsterFactory {
                notice_distance: Some(1.5),
                ..test_monster()
            },
            SPAWN + Vec2::Y * 0.5,
        )
        .unwrap();
    through(&mut space, 28);
    assert_eq!(space.player(poisoner).unwrap().health(), 0);
    assert_eq!(
        space
            .players
            .get_mut(&poisoner)
            .unwrap()
            .receive_healing(16),
        Err(crate::HealDenial::Dead),
    );
    space.hit_monster(
        ally,
        target,
        1,
        HitKind::Melee { critical: false },
        Tick::new(28),
    );
    through(&mut space, 69);
    let events = space.take_events();
    let pulses: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            DomainEvent::PoisonPulse {
                source,
                target: victim,
                health,
                tick,
                ..
            } if *victim == target => Some((*source, *health, tick.number())),
            _ => None,
        })
        .collect();
    assert_eq!(
        pulses,
        [(poisoner, 4, 29), (poisoner, 2, 49), (poisoner, 0, 69)]
    );
    assert_eq!(
        space.progression_view(poisoner).unwrap().state.experience,
        0
    );
    assert_eq!(space.progression_view(ally).unwrap().state.experience, 15);
    assert!(events.iter().any(|event| matches!(event, DomainEvent::DropCreated { drop } if drop.source == target && drop.owner == poisoner)));
}

#[test]
fn slow_changes_the_first_idle_wander_step_after_application() {
    use crate::{EffectKind, TimedEffect};

    let mut space = space(4);
    space.populate_monsters([(test_monster(), 1)], 11).unwrap();
    let source = space.enter("source").unwrap();
    let monster = MonsterId::new(1);
    let before = (0..300)
        .find_map(|_| {
            space.step();
            let actor = space.monster(monster).unwrap();
            let at = horizontal(actor.position());
            let goal = actor.walk(space.tick()).move_goal?;
            (goal.distance(at) > 0.2).then_some(at)
        })
        .expect("the idle monster starts wandering");

    let now = space.tick();
    space
        .monsters
        .get_mut(&monster)
        .unwrap()
        .apply_effect(TimedEffect::speed(EffectKind::Slow, source, now, 60, -20));
    space.take_events();
    space.step();
    let after = horizontal(space.monster(monster).unwrap().position());
    assert!((after.distance(before) - 1.6 / 20.0).abs() < 1.0e-5);
    assert!(space.take_events().iter().any(|event| matches!(
        event, DomainEvent::MonsterWalkChanged { monster: actor, walk }
        if *actor == monster && walk.start == now.next() && (walk.speed - 1.6).abs() < 1.0e-5
    )));
}

#[test]
fn evade_removes_hostile_effects_before_the_monsters_first_return_step() {
    let mut space = space(3).with_skills([THORN]);
    let caster = space.enter("caster").unwrap();
    let home = SPAWN + Vec2::X * 5.0;
    let victim = space.spawn_monster(test_monster(), home).unwrap();
    space
        .cast_skill(caster, THORN.id, actor(victim.number()))
        .unwrap();
    through(&mut space, 10);
    let slowed = space.monster(victim).unwrap().position();
    assert!(slowed.x < home.x);

    space.teleport(caster, Vec2::new(50.0, 13.0)).unwrap();
    space.take_events();
    space.step();
    assert!(
        space
            .monster(victim)
            .unwrap()
            .active_effects()
            .next()
            .is_none()
    );
    let returned = space.monster(victim).unwrap().position();
    assert!((returned.x - slowed.x - 0.1).abs() < 0.001);
    let events = space.take_events();
    assert!(
        events
            .iter()
            .any(|event| matches!(event, DomainEvent::MonsterWalkChanged {
        monster, walk
    } if *monster == victim && walk.start == Tick::new(11) && walk.speed == 2.0))
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event, DomainEvent::EffectChanged {
        actor, active: false, tick, ..
    } if actor.number() == victim.number() && *tick == Tick::new(11)))
            .count(),
        2
    );
}
