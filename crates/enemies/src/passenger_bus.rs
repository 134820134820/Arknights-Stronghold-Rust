// An enemy that carries other enemies and unloads them when it dies or leaks.
use super::helpers::unblockable;
use super::*;
use simcore_engine::engine::hooks::Subscription;
use simcore_model::{combat::DeathReason, math::hypot};

const BOARD_RADIUS: f64 = 0.5;
const UNLOAD_HALF: f64 = 0.2; // Passengers land at a random offset within this distance on each axis.
const CAMEL_SPEED_FLOOR: f64 = 0.1;

#[derive(Clone, Copy, Debug)]
pub(super) struct Params {
    camel: bool,
    seats: usize,
    speed_per_passenger: f64,
}

#[derive(Debug)]
struct Manifest {
    passengers: Vec<usize>,
    departure: Subscription,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let camel = input.key == "enemy_10159_mntrjn";
    let seats = if camel {
        input
            .talent("bus.max_cnt")
            .or_else(|| input.talent("Bus.max_cnt"))
            .unwrap_or(5.)
    } else {
        input
            .talent("Bus.max_cnt")
            .or_else(|| input.talent("bus.max_cnt"))
            .unwrap_or(4.)
    };
    Params {
        camel,
        seats: seats.ceil() as usize,
        speed_per_passenger: input.talent_or("bus.move_speed", -0.2),
    }
}

fn unload(battle: &mut Battle, carrier: usize) {
    let actor = &battle.actors()[carrier];
    let Some(config) = actor
        .enemy_ability()
        .and_then(|a| a.config::<Params>())
        .copied()
    else {
        return;
    };
    let (x, y) = actor.position();
    let Some(state) = battle
        .actor_mut(carrier)
        .content_mut()
        .get_mut::<Manifest>()
    else {
        return;
    };
    state.departure.remove();
    for passenger in std::mem::take(&mut state.passengers) {
        let (position, route) = if config.camel {
            let position = if battle.actors()[passenger].is_alive() {
                // Draw x before y, in boarding order, to keep the random sequence stable.
                let dx = -UNLOAD_HALF + 2. * UNLOAD_HALF * battle.rng_draw();
                let dy = -UNLOAD_HALF + 2. * UNLOAD_HALF * battle.rng_draw();
                (x + dx, y + dy)
            } else {
                (x, y)
            };
            (position, carrier)
        } else {
            (((x + 0.5).floor(), (y + 0.5).floor()), passenger)
        };
        battle.unload_enemy(passenger, position, route);
    }
}

fn cannot_disappear(actor: &Actor, now: f64) -> bool {
    [Flag::Stun, Flag::Freeze, Flag::Sleep, Flag::Levitate].into_iter().any(|flag| actor.flag(flag))
        || actor.palsying_until() > now
}

fn tick(battle: &mut Battle, carrier: usize, config: Params) {
    let actor = battle.actor_mut(carrier);
    let Some(state) = actor.content_mut().get_mut::<Manifest>() else {
        return;
    };
    let mut passengers = std::mem::take(&mut state.passengers);
    let previous = passengers.len();
    passengers.retain(|&passenger| battle.carry_enemy(carrier, passenger));
    let actor = &battle.actors()[carrier];
    let (x, y) = actor.position();
    let can_pick_up = actor.can_cast_enemy_skill(battle.time(), false)
        && !actor.flag(Flag::Freeze)
        && !actor.flag(Flag::Sleep)
        && !actor.flag(Flag::Levitate);
    if can_pick_up {
        let now = battle.time();
        let mut candidates: Vec<usize> = (0..battle.actors().len()).filter(|&i| battle.actors()[i].is_enemy()).collect();
        if config.camel {
            candidates.sort_by(|&p, &q| super::helpers::by_hatred(battle, p, q));
        }
        for i in candidates {
            if passengers.len() >= config.seats {
                break;
            }
            let candidate = &battle.actors()[i];
            let Some(definition) = candidate.enemy_definition() else {
                continue;
            };
            let (px, py) = candidate.position();
            if !candidate.is_alive()
                || candidate.is_hidden()
                || cannot_disappear(candidate, now)
                || candidate.is_boss()
                || definition.rank == "BOSS"
                || definition.flying
                || definition.tags.iter().any(|tag| tag == "machine")
                || hypot(px - x, py - y) > BOARD_RADIUS + 1e-9
            {
                continue;
            }
            if battle.carry_enemy(carrier, i) {
                passengers.push(i);
            }
        }
    }
    let count = passengers.len();
    let actor = battle.actor_mut(carrier);
    if let Some(state) = actor.content_mut().get_mut::<Manifest>() {
        state.passengers = passengers;
    }
    if config.camel && count != previous {
        let mut speed = Buff::new(
            "ab:busSpeed",
            json!({
                "movePct": config.speed_per_passenger * count as f64
            }),
        );
        speed.persist = true;
        actor.put(speed);
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|b, i, a| {
        let Some(config) = a.config::<Params>() else {
            return;
        };
        if config.camel {
            let actor = b.actor_mut(i);
            unblockable(actor);
            actor.set_movement_speed_floor(CAMEL_SPEED_FLOOR);
        }
        // Passengers get off when the carrier is killed or leaks, but not when the round times out.
        let departure =
            b.hooks_mut()
                .on_death_context
                .on_owned(i, 50, false, |b, unit, reason, _, _| {
                    if b.hook_owner() == Some(unit)
                        && matches!(reason, DeathReason::Killed | DeathReason::Leak)
                    {
                        unload(b, unit);
                    }
                });
        b.actor_mut(i).content_mut().insert(Manifest {
            passengers: Vec::new(),
            departure,
        });
    }),
    tick_hidden: true,
    tick: Some(|b, i, a| {
        if let Some(config) = a.config::<Params>().copied() {
            tick(b, i, config);
        }
    }),
    ..Hooks::EMPTY
};
