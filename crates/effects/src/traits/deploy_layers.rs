use super::*;
use simcore_engine::engine::Battle;
#[derive(Debug)]
struct DeployTrait {
    unit: usize,
    grant: Grant,
    late: bool,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum OpeningOrder {
    Own,
    InRange,
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let (id, p) = (ctx.id, ctx.p);
    if matches!(
        id,
        "garrison_60_a" | "garrison_60_b" | "garrison_63_a" | "garrison_63_b"
    ) {
        // runChild has no handler for attrbybond_inrange. The carrier also owns
        // that row directly, so its independent battle-start/layer-gain aura still runs.
        return s(&p["garrison_trigger_buff_key"]) == "act3autochess_gar_effect_attrbybond_inrange";
    }
    if !matches!(
        id,
        "garrison_68_a"
            | "garrison_68_b"
            | "garrison_69_a"
            | "garrison_69_b"
            | "garrison_16_a"
            | "garrison_16_b"
            | "garrison_57_a"
            | "garrison_57_b"
            | "garrison_67_a"
            | "garrison_67_b"
            | "garrison_132_a"
            | "garrison_132_b"
            | "garrison_162_a"
            | "garrison_162_b"
            | "garrison_225_a"
            | "garrison_225_b"
    ) {
        return false;
    }

    let Some(grant) = Grant::read(ctx, effects, true) else {
        return false;
    };
    effects.add_seat_hook(DeployTrait {
        unit: ctx.i,
        grant,
        late: ctx.late,
    });
    true
}
fn fire(b: &mut Battle, unit: usize, late: bool) {
    let Some((effects, local)) = b.owner_effects(unit) else {
        return;
    };
    let grants: Vec<_> = effects
        .seat_hooks::<DeployTrait>()
        .iter()
        .filter(|effect| effect.unit == local && effect.late == late)
        .map(|effect| effect.grant.clone())
        .collect();
    for grant in grants {
        grant.fire(b, unit);
    }
}

pub(super) fn install(h: &mut Hooks) {
    // Garrison deployment listeners follow the bonds, including Kazimierz and Skillful.
    h.on_effect_setup.on(0, true, |b| {
        let order = b
            .player_effect_rosters()
            .find_map(|(effects, _)| effects.seat_state.get::<OpeningOrder>().copied())
            .unwrap_or(OpeningOrder::Own);
        let own: fn(&mut Battle, usize, bool) = |b, unit, _| fire(b, unit, false);
        let in_range: fn(&mut Battle, usize, bool) = |b, unit, _| deploy_in_range::fire(b, unit);
        let listeners = match order {
            OpeningOrder::Own => [own, in_range],
            OpeningOrder::InRange => [in_range, own],
        };
        for listener in listeners {
            b.hooks_mut().on_deploy.on(-10, false, listener);
        }
    });
}

pub(super) fn install_late(b: &mut Battle, unit: usize) {
    if b.owner_effects(unit).is_some_and(|(effects, local)| {
        effects
            .seat_hooks::<DeployTrait>()
            .iter()
            .any(|effect| effect.unit == local && effect.late)
    }) {
        b.hooks_mut()
            .on_deploy
            .on_owned(unit, 0, false, |b, unit, _| {
                if b.hook_owner() == Some(unit) {
                    fire(b, unit, true);
                }
            });
    }
}
