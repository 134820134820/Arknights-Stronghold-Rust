use super::*;
use simcore_engine::engine::StatusEvent;
use simcore_model::combat::Status;

#[derive(Debug, Clone, Copy)]
struct Riot {
    unit: usize,
    probability: f64,
    duration: f64,
}

#[derive(Debug, Default)]
struct Copying(bool);

pub(super) fn apply(unit: usize, _: &str, key: &str, p: &Value, effects: &mut PlayerEffects) {
    if key != "act3autochess_equip_acarm145_ability" {
        return;
    }
    let probability = number(&p["prob"]).unwrap_or(0.);
    let duration = number(&p["ab_buff_duration"]).unwrap_or(3.);
    if probability > 0. && duration > 0. {
        effects.add_seat_hook(Riot {
            unit,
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

pub(super) fn install(hooks: &mut Hooks) {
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
            let carriers: Vec<_> = b
                .player_effect_rosters()
                .flat_map(|(effects, roster)| {
                    effects
                        .seat_hooks::<Riot>()
                        .iter()
                        .copied()
                        .map(move |mut riot| {
                            riot.unit += roster.start;
                            riot
                        })
                })
                .collect();
            for Riot {
                unit,
                probability,
                duration,
            } in carriers
            {
                let carrier = &b.actors()[unit];
                // Only a status inflicted by this carrier can spread.
                if source != Some(unit)
                    || !carrier.alive
                    || carrier.hidden
                    || !carrier.active
                    || !b.body_in_current_range(unit, victim)
                {
                    continue;
                }
                if probability < 1. && b.rng_draw() >= probability {
                    continue;
                }
                let (x, y) = b.actors()[victim].position();
                // The affected enemy spreads the status to its own side.
                // Even sleeping, untargetable or hidden enemies can receive it.
                let near: Vec<_> = b
                    .actors()
                    .iter()
                    .enumerate()
                    .filter(|&(j, a)| {
                        j != victim && crate::located_enemy(a) && a.body_near(x, y, RADIUS)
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
