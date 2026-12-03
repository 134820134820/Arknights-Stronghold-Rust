use super::*;
use simcore_engine::engine::{Battle, hooks::Subscription};
use simcore_model::combat::{DamageType, Status};

pub(super) fn params(p: Option<&Value>) -> Option<DamageProc> {
    let p = p?;
    let chance = n(&p["prob"]);
    let duration = n(&p["cold"]);
    (chance > 0. && duration > 0.).then_some(DamageProc::Cold { chance, duration })
}

pub(super) fn apply(i: usize, p: Option<&Value>, effects: &mut PlayerEffects) {
    if let Some(proc) = params(p) {
        effects.add_seat_hook(DamageRegistration(i, proc));
    }
}

pub(super) fn register(b: &mut Battle, unit: usize, chance: f64, duration: f64) -> Subscription {
    b.hooks_mut()
        .on_damage_taken
        .on_owned(unit, 0, false, move |b, target, hit, amount| {
            if hit.source == Some(unit)
                && hit.kind != DamageType::Element
                && !hit.tags.contains(&"hpLoss")
                && amount > 0.
                && b.actors()[target].is_enemy()
                && b.has_hp(target)
                && (chance >= 1. || b.rng_draw() < chance)
            {
                b.status(unit, target, Status::Cold, duration);
            }
        })
}
