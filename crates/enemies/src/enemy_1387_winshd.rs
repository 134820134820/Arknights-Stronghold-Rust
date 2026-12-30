//! 访问团持盾者: every `interval` it gains a layer of DEF and resistance, up to `layers`.
use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct Params {
    def: f64,
    res: f64,
    interval: f64,
    layers: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        def: input.talent_or("ColdShield.def", 0.1),
        res: input.talent_or("ColdShield.magic_resistance", 5.),
        interval: input.talent_or("ColdShield.interval", 3.),
        layers: input.talent_or("ColdShield.max_stack_cnt", 10.),
    }
}

/// The shield at its most.
pub(super) fn full(input: &AbilityInput<'_>) -> traits::Trait {
    let p = read(AbilityInput { ..*input });
    traits::words::armor_up(0., p.def * p.layers, p.res * p.layers)
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, ability| {
        let &Params { def, res, interval, layers } = ability.config().unwrap();
        let mut held = 0.;
        battle.schedule_periodic(Cadence::delayed(interval), Some(i), move |battle| {
            held += 1.;
            let mut shield = Buff::new("ab:coldShield", json!({"defPct": def * held, "resFlat": res * held}));
            shield.persist = true;
            battle.actor_mut(i).put(shield);
            held < layers
        });
    }),
    ..Hooks::EMPTY
};
