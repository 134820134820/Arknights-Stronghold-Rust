use super::helpers::unblockable;
use super::*;

pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    input.talent_or("run.attack@move_speed", 0.)
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, _| unblockable(battle.actor_mut(i))),
    taken: Some(|battle, i, ability, _, _| {
        let speed = *ability.config::<f64>().unwrap();
        let actor = battle.actor_mut(i);
        if speed > 0. && !actor.buffs().iter().any(|buff| buff.key == "ab:duckRun") {
            let mut buff = Buff::new("ab:duckRun", json!({"movePct": speed}));
            buff.persist = true;
            actor.put(buff);
        }
    }),
    ..Hooks::EMPTY
};
