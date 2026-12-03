use super::*;
use simcore_model::combat::DeathReason;

#[derive(Debug)]
struct Sacrifice {
    bond: String,
    fixed_gain: Option<f64>,
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let Some(bond) = ctx.p["bond_id"].as_str().filter(|s| !s.is_empty()) else {
        return true;
    };
    let by_tier = ctx.p["bond_add_type"].is_null() || ctx.p["bond_add_type"] == "by_charlevel";
    effects.add_seat_hook(Sacrifice {
        bond: bond.into(),
        fixed_gain: (!by_tier).then(|| number(&ctx.p["value"]).unwrap_or(1.).floor().max(1.)),
    });
    true
}

pub(super) fn install_hooks(hooks: &mut Hooks) {
    hooks.on_effect_setup.on(0, true, |b| {
        b.hooks_mut()
            .on_death_context
            .on(0, false, |battle, unit, reason, _, _| {
                if reason != DeathReason::Killed || !battle.actors()[unit].is_operator() {
                    return;
                }
                let Some((effects, _)) = battle.owner_effects(unit) else {
                    return;
                };
                let seat = battle.field_slot(unit);
                for n in 0..effects.seat_hooks::<Sacrifice>().len() {
                    let rule = &battle.field_effects(seat).seat_hooks::<Sacrifice>()[n];
                    if battle.actors()[unit].bonds.contains(&rule.bond) {
                        let gain = rule
                            .fixed_gain
                            .unwrap_or_else(|| f64::from(battle.unit_tier(unit)));
                        let bond = rule.bond.clone();
                        battle.gain_layers(&bond, gain, true, Some(unit), "band", None);
                    }
                }
            });
    });
}
