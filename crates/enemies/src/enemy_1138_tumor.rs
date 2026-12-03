use super::*;

pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    input.talent_or("atkSpeedDown.attack_speed", -0.8)
}

pub(super) const HOOKS: Hooks = Hooks {
    supports_child: true,
    tick_hidden: true,
    tick: Some(|battle, source, ability| {
        let v = *ability.config::<f64>().unwrap();
        let Some(blocker) = battle.actors()[source].blocker() else {
            return;
        };
        if v < 0. && v > -1. && battle.actors()[blocker].is_alive() {
            let mut buff = Buff::new("reg:tumor", json!({"batPct": -v / (1. + v)}));
            buff.left = 0.25 + 0.1;
            battle.actor_mut(blocker).put(buff);
        }
    }),
    ..Hooks::EMPTY
};
