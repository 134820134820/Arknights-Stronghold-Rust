use super::*;
use simcore_model::combat::{DamageType, Status};

#[derive(Clone, Copy, Debug)]
struct Grenade {
    unit: usize,
    window: f64,
    stun: f64,
}

pub(super) fn apply(i: usize, p: Option<&Value>, effects: &mut PlayerEffects) {
    let Some(p) = p else { return };
    let window = n(&p["duration"]);
    let stun = n(&p["stun"]);
    if window > 0. && stun > 0. {
        effects.add_seat_hook(Grenade {
            unit: i,
            window,
            stun,
        });
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_damage_output.from_actor(|b, i| b.owner_effects(i).is_some_and(|(effects, local)| {
            effects.seat_hooks::<Grenade>().iter().any(|item| item.unit == local)
        }), 0, false, |b, target, hit, amount| {
        let Some(unit) = hit.source else { return };
        if hit.kind == DamageType::Element
            || hit.tags.contains(&"hpLoss")
            || *amount <= 0.
            || !b.actors()[target].is_enemy()
            || !b.has_hp(target)
        {
            return;
        }
        let elapsed = b.time() - b.actors()[unit].deployed_at();
        let Some((effects, local)) = b.owner_effects(unit) else {
            return;
        };
        for item in effects.seat_hooks::<Grenade>().to_vec() {
            if item.unit == local && elapsed <= item.window + 1e-9 {
                b.status(unit, target, Status::Stun, item.stun);
            }
        }
    });
}
