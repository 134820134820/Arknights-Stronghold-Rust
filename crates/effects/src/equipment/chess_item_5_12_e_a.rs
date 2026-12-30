use super::*;
use simcore_engine::engine::hooks::{ON_CHANGE, Watch};

#[derive(Debug)]
struct Gas {
    unit: usize,
    extra: f64,
}

pub(super) fn apply(unit: usize, _: &str, _: &str, p: &Value, effects: &mut PlayerEffects) {
    let extra = number(&p["one_minus_status_resistance"]).unwrap_or(0.);
    if extra != 0. {
        effects.add_seat_hook(Gas { unit, extra });
    }
}

const AURA: &str = "acarm143";

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_tick.when(None, 0, Watch::ANYONE, |b, _| {
        let carriers: Vec<_> = b
            .player_effect_rosters()
            .flat_map(|(effects, roster)| effects.seat_hooks::<Gas>().iter().map(move |gas| roster.start + gas.unit))
            .collect();
        for i in carriers {
            let on = b.actors()[i].alive && !b.actors()[i].hidden;
            b.aura_foes(i, AURA, on, |e| !e.is_target_free());
        }
        ON_CHANGE
    });
    hooks.on_status_time_scale.on(0, false, |b, j, scale| {
        if !b.actors()[j].is_enemy() {
            return;
        }
        for (effects, roster) in b.player_effect_rosters() {
            for gas in effects.seat_hooks::<Gas>() {
                let carrier = roster.start + gas.unit;
                if b.in_aura(carrier, AURA, j) {
                    // The effect shares one override group across all carriers.
                    *scale *= 1. + gas.extra;
                    return;
                }
            }
        }
    });
}
