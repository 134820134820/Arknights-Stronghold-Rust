use super::*;
use layer_grant::ids;
use simcore_engine::engine::{Battle, DeathReason, hooks::Hooks};

pub(super) const BENCH_SWITCH: &str = "act3autochess_gar_effect_switchcharinhand[trigger]";

#[derive(Clone, Debug)]
struct Switch {
    unit: usize,
    required: Vec<String>,
    grant: Option<usize>,
    late: bool,
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let p = ctx.p;
    if s(&p["key"]) == BENCH_SWITCH {
        if !ctx.payload {
            death_layers::register(effects, ctx, Grant::Bench(ids(&p["switch_bond_id"])));
        }
        return true;
    }
    if p["garrison_type"] != "garrison_add_bond"
        || p["bond_type"] != "bond_self"
        || p["bond_add_type"] != "by_count"
    {
        return false;
    }
    if !ctx.payload {
        let grant = ctx
            .layer_gains
            .then(|| LayerGrant::from_context(ctx, effects));
        effects.add_seat_hook(Switch {
            unit: ctx.i,
            required: ids(&p["switch_bond_id"]),
            grant,
            late: ctx.late,
        });
    }
    true
}

fn fire(b: &mut Battle, unit: usize, reason: DeathReason, late: bool) {
    if !matches!(reason, DeathReason::Killed | DeathReason::Retreat) {
        return;
    }
    let Some((effects, local)) = b.owner_effects(unit) else {
        return;
    };
    let rules: Vec<_> = effects
        .seat_hooks::<Switch>()
        .iter()
        .filter(|rule| rule.unit == local && rule.late == late)
        .cloned()
        .collect();
    for rule in rules {
        b.mark_bench_switch(unit, &rule.required);
        if let Some(grant) = rule.grant {
            LayerGrant::give(b, grant, unit, None);
        }
    }
}

/// The trait fires once more on the chess that came in.
fn arrived(b: &mut Battle, left: usize, arrived: usize) {
    let Some((effects, local)) = b.owner_effects(left) else {
        return;
    };
    let grants: Vec<_> = effects
        .seat_hooks::<Switch>()
        .iter()
        .filter(|rule| rule.unit == local)
        .filter_map(|rule| rule.grant)
        .collect();
    for grant in grants {
        LayerGrant::pass_on(b, grant, left, arrived);
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_effect_setup.on(0, true, |b| {
        b.hooks_mut()
            .on_death_context
            .on(0, false, |b, unit, reason, _, _| {
                fire(b, unit, reason, false);
            });
        b.hooks_mut().on_bench_switch.on(0, false, arrived);
    });
}

pub(super) fn install_late(b: &mut Battle, unit: usize) {
    if b.owner_effects(unit).is_some_and(|(effects, local)| {
        effects
            .seat_hooks::<Switch>()
            .iter()
            .any(|rule| rule.unit == local && rule.late)
    }) {
        b.hooks_mut()
            .on_death_context
            .on_owned(unit, 0, false, |b, unit, reason, _, _| {
                if b.hook_owner() == Some(unit) {
                    fire(b, unit, reason, true);
                }
            });
    }
}
