// The bread drops a bomb at its own position
// every 2.5 s while unblocked. The first
// drop waits one full interval. Silence and
// stun do not suppress the passive. The bomb
// lands after 0.5 s and hits every opposing
// ground unit within one tile for physical
// damage equal to twice ATK at launch. A
// falling bomb lands even if its source dies
// in flight.
use super::*;

const FLIGHT: f64 = 0.5; // Delay between dropping the bomb and impact.

#[derive(Clone, Debug)]
pub(super) struct Params {
    interval: f64,
    radius: f64,
    scale: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        interval: input.talent_or("Passive.interval", 2.5).max(CLIP_FRAME),
        radius: input.talent_or("Passive.range_radius", 1.),
        scale: input.talent_or("Passive.atk_scale", 2.),
    }
}

#[derive(Debug, Default)]
struct Clock(Beat);

fn bomb(battle: &mut Battle, shot: simcore_engine::engine::Payload, at: (f64, f64), radius: f64, scale: f64) {
    let targets: Vec<usize> = helpers::area_allies(battle, shot.source(battle), at.0, at.1, radius)
        .filter(|&j| !battle.actors()[j].is_flying())
        .collect();
    for j in targets {
        helpers::bomb(battle, shot, j, scale, "nsbomb");
    }
}

fn tick(battle: &mut Battle, source: usize, ability: &EnemyAbility) {
    let dt = battle.dt();
    let Some(p) = ability.config::<Params>() else {
        return;
    };
    let actor = battle.actor_mut(source);
    let clock = &mut actor.content_mut().get_or_default::<Clock>().0;
    if !clock.advance(dt, Cadence::delayed(p.interval)) {
        return;
    }
    if actor.blocker().is_some() || actor.is_hidden() || actor.is_born() {
        return;
    }
    let at = actor.position();
    let shot = battle.payload(source);
    let (radius, scale) = (p.radius, p.scale);
    battle.after_effect(FLIGHT, true, move |b| bomb(b, shot, at, radius, scale));
}

pub(super) const HOOKS: Hooks = Hooks {
    tick: Some(tick),
    tick_hidden: true,
    ..Hooks::EMPTY
};
