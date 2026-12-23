use super::*;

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

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_status_time_scale.on(0, false, |b, j, scale| {
        if !b.actors()[j].is_enemy() {
            return;
        }
        for (effects, roster) in b.player_effect_rosters() {
            for gas in effects.seat_hooks::<Gas>() {
                let carrier = roster.start + gas.unit;
                let a = &b.actors()[carrier];
                if a.alive && !a.hidden && b.body_in_current_range(carrier, j) {
                    // acarm143 shares one override group across all carriers.
                    *scale *= 1. + gas.extra;
                    return;
                }
            }
        }
    });
}
