use super::helpers::{elem, front_guard};
use super::*;

#[derive(Clone, Debug)]
pub(super) struct Params {
    neural: f64,
    cut: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        neural: input.talent_or("block.ep_damage_ratio", 0.),
        cut: input.talent_or("weakness.damage_resistance", 0.),
    }
}

#[derive(Debug)]
struct Facing {
    direction: f64,
    x: f64,
    elapsed: f64,
}

// It faces its blocker, or the way it walks. A blocker in the same column keeps the previous facing.
fn face(actor: &mut Actor, blocker_x: Option<f64>) {
    let (x, _) = actor.position();
    let Some(state) = actor.content_mut().get_mut::<Facing>() else {
        return;
    };
    let delta = blocker_x.map_or(x - state.x, |blocker| blocker - x);
    if delta.abs() > 1e-6 {
        state.direction = delta.signum();
    }
    state.x = x;
    let right = state.direction > 0.;
    actor.set_horizontal_facing(right);
}

pub(super) const HOOKS: Hooks = Hooks {
    // It starts facing left.
    spawn: Some(|battle, source, _| {
        let actor = battle.actor_mut(source);
        let (x, _) = actor.position();
        actor.content_mut().insert(Facing {
            direction: -1.,
            x,
            elapsed: 0.,
        });
    }),
    tick_hidden: true,
    // The neural pulse on the blocker, once per second, comes before the frame's facing update.
    tick: Some(|battle, source, ability| {
        let dt = battle.dt();
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        let actor = battle.actor_mut(source);
        let Some(state) = actor.content_mut().get_mut::<Facing>() else {
            return;
        };
        state.elapsed += dt;
        if state.elapsed >= 1. - 1e-9 {
            state.elapsed -= 1.;
            if let Some(target) = actor.blocker() {
                let amount = actor.attack() * p.neural;
                elem(battle, source, target, amount, "neural");
            }
        }
        let blocker_x = battle.actors()[source]
            .blocker()
            .map(|i| &battle.actors()[i])
            .filter(|actor| actor.is_alive())
            .map(|actor| actor.position().0);
        face(battle.actor_mut(source), blocker_x);
    }),
    // Physical and Arts damage from the front is reduced.
    incoming: Some(|battle, source, ability, event| {
        if let (Some(p), Some(state)) = (
            ability.config::<Params>(),
            battle.actors()[source].content().get::<Facing>(),
        ) {
            front_guard(battle, source, event, state.direction, p.cut);
        }
    }),
    ..Hooks::EMPTY
};
