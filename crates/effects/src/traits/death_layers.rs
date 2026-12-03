use super::*;
use simcore_engine::engine::{Battle, DeathReason};
#[derive(Debug)]
struct DeathGrant {
    unit: usize,
    grant: Grant,
    late: bool,
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let Context {
        id,
        i,
        data,
        p,
        player,
        ..
    } = *ctx;
    if matches!(id, "garrison_62_a" | "garrison_62_b")
        && p["garrison_trigger_buff_key"] == "act3autochess_gar_effect_addsp_inrange"
    {
        let child = &data["traits"][s(&p["garrison_trigger_buff_garrison_key"])]["params"];
        return gain_buff::register_doll_sp(effects, i, child, player);
    }
    let Some(grant) = Grant::read(ctx, effects, false) else {
        return false;
    };
    register(effects, ctx, grant);
    true
}

pub(super) fn register(effects: &mut PlayerEffects, ctx: &Context<'_>, grant: Grant) {
    effects.add_seat_hook(DeathGrant {
        unit: ctx.i,
        grant,
        late: ctx.late,
    });
}

fn fire(b: &mut Battle, unit: usize, reason: DeathReason, late: bool) {
    if reason != DeathReason::Killed {
        return;
    }
    let Some((effects, local)) = b.owner_effects(unit) else {
        return;
    };
    let grants: Vec<_> = effects
        .seat_hooks::<DeathGrant>()
        .iter()
        .filter(|grant| grant.unit == local && grant.late == late)
        .map(|grant| grant.grant.clone())
        .collect();
    for grant in grants {
        grant.fire(b, unit);
    }
}

/// The deployment (deployed_at) whose first switch into the 傀儡 already fired this unit's selfdead garrisons.
#[derive(Debug, Default)]
struct DollRebornAt(Option<f64>);

/// act1autochess_gar_event_selfdead, ON_BUFF_FINISH branch: the buff ends while its owner is still alive,
/// FilterCharacterSubPrefession dollkeeper, the owner's [doll] reborn_triggered is 0 -> set to 1 -> trigger the
/// garrison. So a 傀儡师 carrier's selfdead garrisons also fire on its first switch into the 傀儡 in a deployment
/// (garrison_124 「被击倒或与傀儡发生替换时」). [ASSUMED] [doll] (and its reborn_triggered) is renewed per
/// deployment. Upstream 5867e968 (1), which matched the word 傀儡 and fired on every switch.
fn doll_swapped(b: &mut Battle, unit: usize, doll: bool) {
    if !doll {
        return;
    }
    let deployed = b.actors()[unit].deployed_at();
    let marker = b.actor_mut(unit).content_mut().get_or_default::<DollRebornAt>();
    if marker.0 == Some(deployed) {
        return;
    }
    marker.0 = Some(deployed);
    let Some((effects, local)) = b.owner_effects(unit) else {
        return;
    };
    let grants: Vec<_> = effects
        .seat_hooks::<DeathGrant>()
        .iter()
        .filter(|grant| grant.unit == local)
        .map(|grant| grant.grant.clone())
        .collect();
    for grant in grants {
        grant.fire(b, unit);
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_effect_setup.on(0, true, |b| {
        b.hooks_mut()
            .on_death_context
            .on(0, false, |b, unit, reason, _, _| {
                fire(b, unit, reason, false);
            });
        b.hooks_mut().on_doll_swap.on(0, false, doll_swapped);
    });
}

pub(super) fn install_late(b: &mut Battle, unit: usize) {
    if b.owner_effects(unit).is_some_and(|(effects, local)| {
        effects
            .seat_hooks::<DeathGrant>()
            .iter()
            .any(|grant| grant.unit == local && grant.late)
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
