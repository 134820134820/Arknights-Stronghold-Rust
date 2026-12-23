use super::*;
use simcore_engine::engine::{Battle, DamageEvent, HealOptions};

#[derive(Clone, Copy, Debug)]
struct Beak {
    unit: usize,
    scale: f64,
    can_double: bool,
}

pub(super) fn apply(i: usize, _: &str, _: &str, p: &Value, effects: &mut PlayerEffects) {
    let scale = n(&p["heal_scale"]);
    if scale > 0. {
        effects.add_seat_hook(Beak {
            unit: i,
            scale,
            can_double: enabled(&p["can_double"]),
        });
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_effect_setup.on(0, true, |b| {
        // Triggers after damage is dealt, including lethal hits and equipment damage with a source,
        // but not on direct HP loss or gauge changes.
        b.hooks_mut().on_damage_applied.on(0, false, damaged);
    });
}
fn damaged(b: &mut Battle, target: usize, hit: &DamageEvent, amount: f64, _hp_removed: f64) {
    let Some(unit) = hit.source else { return };
    if !b.actors()[target].is_enemy() {
        return;
    }
    let Some((effects, local)) = b.owner_effects(unit) else {
        return;
    };
    let seat = b.field_slot(unit);
    for index in 0..effects.seat_hooks::<Beak>().len() {
        let item = b.field_effects(seat).seat_hooks::<Beak>()[index];
        if item.unit == local {
            let mul = if item.can_double && b.actors()[unit].active {
                2.
            } else {
                1.
            };
            // Only this drain heals through a healing ban.
            b.heal_with_options(
                unit,
                unit,
                amount * item.scale * mul,
                HealOptions {
                    ignore_heal_free: true,
                    ..HealOptions::SELF
                },
            );
        }
    }
}
