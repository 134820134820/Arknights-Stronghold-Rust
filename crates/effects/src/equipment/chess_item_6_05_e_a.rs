use super::*;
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

/// act3autochess_equip_acarm145_buff[enemy] ON_OTHER_BUFF_START: CheckBuffAbnormalFlags on the new buff for
/// STUNNED, FEARED, ATTRACTED, COLD, FROZEN, PALSY, GROUND_BOUND, then one branch per flag that sets
/// target_ab_flag. Every branch copies its own flag except FROZEN, which copies COLD. Other statuses
/// (sleep, silence, levitate, bind, 战栗 ...) are not passed on.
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

/// CreateBuffInCircleRange _rangeRadius 1 (no blackboard range_radius on this ability), side ALLY of the
/// enemy, _excludeTarget, one RANDOM target.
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
                // CheckEntityEquals MAINBUFF_SOURCE == BUFF_SOURCE: only a status this carrier applied.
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
                // The source of this CreateBuffInCircleRange is the enemy itself (targetSide ALLY): only ALLY_TARGET_FREE would
                // exclude a receiver (no engine flag), so untargetable, sleeping or hidden-from-attack enemies still receive.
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
                    b.status(unit, target, passed, duration);
                    b.effects_mut().state.get_or_default::<Copying>().0 = false;
                }
            }
        });
}
