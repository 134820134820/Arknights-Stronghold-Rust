use super::helpers::set_float;
use super::*;
use simcore_engine::engine::StatusEvent;

#[derive(Clone, Debug)]
pub(super) struct Params {
    down: f64,
    speed: f64,
    speed_duration: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        down: input.talent_or("Stun.duration", 0.),
        speed: input.talent_or("M0SpeedUp.move_speed", 1.),
        speed_duration: input.talent_or("M0SpeedUp.duration", 0.),
    }
}

#[derive(Debug, Default)]
struct Parrot {
    ran: bool,
    down: bool,
    chill: bool,
}

fn ground(battle: &mut Battle, i: usize, duration: f64) {
    let actor = battle.actor_mut(i);
    let state = actor.content_mut().get_or_default::<Parrot>();
    if state.down {
        return;
    }
    state.down = true;
    set_float(actor, false);
    actor.remove("ab:parrotRun");
    let mut buff = Buff::new("ab:parrotDown", Value::Null);
    buff.flags = json!({"unblockable": true});
    buff.persist = true;
    actor.put(buff);
    if duration > 0. {
        battle.apply_status(None, i, StatusEvent::new(Status::Stun, duration));
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, _| set_float(battle.actor_mut(i), true)),
    taken: Some(|battle, i, ability, _, _| {
        let actor = battle.actor_mut(i);
        let state = actor.content_mut().get_or_default::<Parrot>();
        if state.ran || state.down {
            return;
        }
        state.ran = true;
        let p = ability.config::<Params>().unwrap();
        let mut buff = Buff::new("ab:parrotRun", json!({"moveMul": p.speed}));
        buff.left = p.speed_duration;
        actor.put(buff);
    }),
    status_applied: Some(|battle, i, ability, status| match status.key() {
        "freeze" => {
            battle
                .actor_mut(i)
                .content_mut()
                .get_or_default::<Parrot>()
                .chill = true
        }
        "stun" | "sleep" | "groundbind" => {
            ground(battle, i, ability.config::<Params>().unwrap().down)
        }
        _ => (),
    }),
    tick_hidden: true,
    tick: Some(|battle, i, _| {
        let actor = &battle.actors()[i];
        let state = actor.content().get::<Parrot>();
        if state.is_some_and(|s| s.chill) && !actor.flag(Flag::Freeze) {
            battle
                .actor_mut(i)
                .content_mut()
                .get_or_default::<Parrot>()
                .chill = false;
            battle.apply_status(None, i, StatusEvent::new(Status::Stun, 0.05));
        }
        let actor = battle.actor_mut(i);
        let down = actor.content().get::<Parrot>().is_some_and(|s| s.down);
        if down
            && !actor.flag(Flag::Stun)
            && !actor.flag(Flag::Sleep)
            && !actor.flag(Flag::Groundbind)
        {
            actor.content_mut().get_or_default::<Parrot>().down = false;
            actor.remove("ab:parrotDown");
            actor.remove("ab:parrotRun");
            set_float(actor, true);
        }
    }),
    ..Hooks::EMPTY
};
