use super::*;

pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    input.talent_or("atkSpeedDown.attack_speed", -0.8)
}

pub(super) const HOOKS: Hooks = Hooks {
    supports_child: true,
    spawn: Some(|battle, i, ability| {
        let v = *ability.config::<f64>().unwrap();
        if v < 0. && v > -1. {
            // an attack speed multiplier, ranked by its signed value
            let slower = -v / (1. + v);
            battle.hold_block_aura_on(i, Watch::ANYONE, move |b| {
                let e = &b.actors()[i];
                let blocker = e.blocker().filter(|&j| e.is_alive() && b.actors()[j].is_alive());
                b.lease_on(blocker.as_slice(), "reg:tumor", i, Grant::ranked(slower, v), || json!({"batPct": slower}));
            });
        }
    }),
    ..Hooks::EMPTY
};
