use super::*;
use simcore_engine::engine::{Grant, StatusEvent};
use simcore_model::combat::Status;

#[derive(Debug, Clone, Copy)]
struct Riot {
    unit: usize,
    triggered: bool,
    probability: f64,
    duration: f64,
}

#[derive(Debug, Default)]
struct Copying(bool);

const ABILITY: &str = "act3autochess_equip_acarm145_ability";
const ENEMY: &str = "act3autochess_equip_acarm145_buff[enemy]";

pub(super) fn apply(unit: usize, _: &str, key: &str, p: &Value, effects: &mut PlayerEffects) {
    if key != ABILITY {
        return;
    }
    let probability = number(&p["prob"]).unwrap_or(0.);
    let duration = number(&p["ab_buff_duration"]).unwrap_or(3.);
    if probability > 0. && duration > 0. {
        effects.add_seat_hook(Riot {
            unit,
            triggered: false,
            probability,
            duration,
        });
    }
}

/// When the carrier inflicts stun, fear, attraction, cold,
/// freeze, palsy or ground binding, one nearby enemy can receive
/// the same status. Freeze spreads as cold. Other statuses,
/// including sleep, silence and levitation, do not spread.
fn passed_as(status: Status) -> Option<Status> {
    Some(match status {
        Status::Stun => Status::Stun,
        Status::Fear => Status::Fear,
        Status::Attract => Status::Attract,
        Status::Cold | Status::Freeze => Status::Cold,
        Status::Palsy => Status::Palsy,
        Status::Groundbind => Status::Groundbind,
        _ => return None,
    })
}

/// Pick one random enemy within one tile of the
/// affected enemy, excluding that enemy itself.
const RADIUS: f64 = 1.;

/// The first carrier to start a skill spreads statuses until that skill ends.
fn refresh(b: &mut Battle, unit: usize) {
    let carrier = &b.actors()[unit];
    let active = carrier.alive && !carrier.hidden && crate::skill_running(carrier)
        && worn(b, unit).is_some();
    b.lease_strongest(
        0..b.actors().len(), ENEMY, unit, Grant::unranked(1.),
        |b, j| active && crate::located_enemy(&b.actors()[j]),
        |_, _| Value::Null,
    );
}

fn worn(b: &Battle, unit: usize) -> Option<Riot> {
    let (effects, local) = b.owner_effects(unit)?;
    effects.seat_hooks::<Riot>().iter().copied().find(|riot| riot.unit == local && riot.triggered)
}

fn skill_changed(b: &mut Battle, unit: usize) {
    let Some((effects, local)) = b.owner_effects(unit) else { return };
    if !effects.seat_hooks::<Riot>().iter().any(|riot| riot.unit == local) {
        return;
    }
    let running = crate::skill_running(&b.actors()[unit]);
    let seat = b.field_slot(unit);
    for riot in b.field_effects_mut(seat).seat_hooks_mut::<Riot>() {
        if riot.unit == local {
            riot.triggered = running;
        }
    }
    refresh(b, unit);
}

fn cover(b: &mut Battle, unit: usize, scope: &shadow::ItemScope) {
    scope.hold(b, unit, move |b, _| refresh(b, unit));
}

pub(super) fn start(b: &mut Battle, landing: Landing) {
    for (unit, _) in landing.items::<Riot>(b, |riot| riot.unit) {
        cover(b, unit, &shadow::ItemScope::default());
    }
}

pub(super) fn lend(b: &mut Battle, unit: usize, _: &str, _: &Value, scope: &shadow::ItemScope) {
    cover(b, unit, scope);
    scope.on_dispose(move |b| {
        if worn(b, unit).is_none() {
            for j in 0..b.actors().len() {
                b.withdraw_strongest(j, ENEMY, unit);
            }
        }
    });
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_effect_setup.on(0, true, |b| start(b, Landing::Opening));
    // The next status in the same frame uses the updated queue.
    hooks.on_skill_open.on(0, false, |b, unit, _| skill_changed(b, unit));
    hooks.on_skill_end.on(0, false, |b, unit, _| skill_changed(b, unit));
    hooks
        .on_status_applied
        .on(0, false, |b, source, victim, event, entered| {
            if b.effects()
                .state
                .get::<Copying>()
                .is_some_and(|state| state.0)
                || !entered
                || !b.actors()[victim].is_enemy()
            {
                return;
            }
            let Some(passed) = passed_as(event.status) else {
                return;
            };
            // Only a status inflicted by a carrier can spread, and only on an enemy whose buff is that carrier's.
            let Some(unit) = source.filter(|&unit| crate::skill_running(&b.actors()[unit])) else {
                return;
            };
            let carrier = &b.actors()[unit];
            if !carrier.alive
                || carrier.hidden
                || b.actors()[victim].buff(ENEMY).is_none_or(|buff| buff.source != Some(unit))
            {
                return;
            }
            if let Some(Riot { probability, duration, .. }) = worn(b, unit) {
                if probability < 1. && b.rng_draw() >= probability {
                    return;
                }
                let (x, y) = b.actors()[victim].position();
                // The affected enemy spreads the status to its own side.
                // Even sleeping, untargetable or hidden enemies can receive it.
                let near: Vec<_> = b
                    .actors()
                    .iter()
                    .enumerate()
                    .filter(|&(j, a)| {
                        j != victim && crate::located_enemy(a) && a.centre_in_circle(x, y, RADIUS)
                    })
                    .map(|(j, _)| j)
                    .collect();
                if !near.is_empty() {
                    let target = near[(b.rng_draw() * near.len() as f64) as usize];
                    b.effects_mut().state.get_or_default::<Copying>().0 = true;
                    let event = StatusEvent::abnormal_creator(passed, duration);
                    b.apply_status(Some(unit), target, event);
                    b.effects_mut().state.get_or_default::<Copying>().0 = false;
                }
            }
        });
}
