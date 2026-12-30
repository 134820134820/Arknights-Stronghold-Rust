use super::*;
use simcore_engine::engine::Battle;
use std::cell::RefCell;

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let i = ctx.i;
    let p = ctx.p;
    effects.add_seat_hook(DamageGarrison::Cold { unit: i, duration: n(&p["cold"]) });
    true
}

pub(super) fn register(battle: &mut Battle, rules: Vec<ColdOnDamage>) {
    if rules.is_empty() {
        return;
    }
    let len = rules.len();
    let rules = RefCell::new(rules);
    battle.hooks_mut().on_damage_output.on(0, false, move |b, j, hit, amount| {
        let event = simcore_model::effect_content::DamageEvent {
            source: hit.source,
            credit: hit.credit,
            target: j,
            target_id: j,
            target_alive: b.actors()[j].alive,
            enemy: b.actors()[j].is_enemy(),
            has_hp: b.has_hp(j),
            amount: *amount,
            is_gauge: hit.kind == simcore_model::combat::DamageType::Element,
            is_hp_loss: hit.tags.contains(&"hpLoss"),
        };
        for i in 0..len {
            let cold = rules.borrow_mut()[i].on_damage(event);
            if let Some((source, duration)) = cold {
                b.status(source, j, simcore_model::combat::Status::Cold, duration);
            }
        }
    });
}
