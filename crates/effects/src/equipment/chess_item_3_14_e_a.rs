use super::*;
use simcore_engine::engine::{AttackType, Battle, DamageEvent, hooks::Subscription};
use simcore_model::combat::DamageType;

pub(super) fn params(p: &Value) -> Option<DamageProc> {
    let scale = n(&p["atk_scale"]);
    let hits = 1 + n(&p["double_damage"]).max(0.) as usize;
    (scale > 0.).then_some(DamageProc::Bone { scale, hits })
}

pub(super) fn apply(i: usize, _: &str, _: &str, p: &Value, effects: &mut PlayerEffects) {
    if let Some(proc) = params(p) {
        effects.add_seat_hook(DamageRegistration(i, proc));
    }
}

pub(super) fn register(b: &mut Battle, unit: usize, scale: f64, hits: usize) -> Subscription {
    b.hooks_mut()
        .on_damage_taken
        .from_unit(unit, 0, false, move |b, unit, target, hit, amount| {
            damaged(b, unit, target, hit, amount, scale, hits);
        })
}

fn damaged(
    b: &mut Battle,
    unit: usize,
    target: usize,
    hit: &DamageEvent,
    amount: f64,
    scale: f64,
    hits: usize,
) {
    if hit.kind == DamageType::Element
        || hit.attack_type == AttackType::Addition
        || hit.tags.contains(&"hpLoss")
        || amount <= 0.
        || !b.has_hp(target)
    {
        return;
    }
    for _ in 0..hits {
        if !b.actors()[target].alive {
            break;
        }
        let amount = b.actors()[unit].s.atk * scale;
        b.deal_damage(target, ItemHit::Bone.event(unit, amount));
    }
}
