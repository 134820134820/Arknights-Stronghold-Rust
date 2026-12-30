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
    press: Option<Press>,
}

impl Facing {
    fn press(actor: &Actor) -> Option<Press> {
        actor.content().get::<Self>()?.press
    }
}

const PULSE: f64 = 1.;

#[derive(Clone, Copy, Debug)]
struct Press {
    on: (usize, u32),
    since: f64,
    elapsed: Beat,
}

/// Only the first effect on a blocker advances its clock. The others wait their turn.
fn press(battle: &mut Battle, source: usize, p: &Params) {
    let now = battle.time();
    let dt = battle.dt();
    let on = battle.actors()[source]
        .blocker()
        .filter(|&j| battle.actors()[j].is_alive())
        .map(|j| (j, battle.actors()[j].deployment()));
    let hold = |battle: &mut Battle, press| {
        battle.actor_mut(source).content_mut().get_mut::<Facing>().unwrap().press = press;
    };
    let held = Facing::press(&battle.actors()[source]);
    let Some(on) = on else {
        hold(battle, None);
        return;
    };
    let Some(mut press) = held.filter(|press| press.on == on) else {
        hold(battle, Some(Press { on, since: now, elapsed: Beat::default() }));
        return;
    };
    let first = battle.actors().iter().enumerate().all(|(k, other)| {
        k == source
            || !other.is_alive()
            || other.blocker() != Some(on.0)
            || Facing::press(other).is_none_or(|q| q.on != on || (q.since, k) > (press.since, source))
    });
    if !first {
        return;
    }
    let due = press.elapsed.advance(dt, Cadence::delayed(PULSE));
    hold(battle, Some(press));
    if due {
        let amount = battle.actors()[source].attack() * p.neural;
        elem(battle, source, on.0, amount, "neural");
    }
}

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
            press: None,
        });
    }),
    tick_hidden: true,
    // The neural pulse on the blocker, once per second, comes before the frame's facing update.
    tick: Some(|battle, source, ability| {
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        press(battle, source, p);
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
