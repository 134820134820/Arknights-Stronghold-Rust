use super::*;
use simcore_engine::engine::Battle;
#[derive(Debug)]
struct DeployTrait {
    unit: usize,
    grant: Grant,
    late: bool,
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let (id, p) = (ctx.id, ctx.p);
    if matches!(
        id,
        "garrison_60_a" | "garrison_60_b" | "garrison_63_a" | "garrison_63_b"
    ) {
        // This row does nothing when triggered here. The carrier also owns it
        // directly, so its independent battle-start/layer-gain aura still runs.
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
            | "garrison_117_a"
            | "garrison_117_b"
            | "garrison_132_a"
            | "garrison_132_b"
            | "garrison_162_a"
            | "garrison_162_b"
            | "garrison_225_a"
            | "garrison_225_b"
            | "garrison_240_a"
            | "garrison_240_b"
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
        // The carrier's own trait fires as it lands, a trait that answers a deployment in its carrier's range
        // once the arrival's entrance is over.
        b.hooks_mut().on_deploy.on(-10, false, |b, unit, _| fire(b, unit, false));
        b.hooks_mut().on_located.on(-10, false, |b, unit, _| deploy_in_range::fire(b, unit));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn updated_deploy_layer_traits_register_the_normal_deploy_hook() {
        for (id, bond_type, bond_id, amount, cap) in [
            ("garrison_117_a", "bond_by_id", "raidShip,indomShip", 4, 16),
            ("garrison_240_b", "bond_self", "", 16, 48),
        ] {
            let params = json!({
                "garrison_type":"garrison_add_bond",
                "bond_type":bond_type,
                "bond_id":bond_id,
                "bond_add_type":"by_count",
                "bond_add_count":amount,
                "max_add_count_per_battle":cap
            });
            let context = Context {
                player: &Value::Null,
                data: &Value::Null,
                p: &params,
                input: &Value::Null,
                payload: false,
                id,
                i: 0,
                layer_gains: true,
                late: false,
            };
            let mut effects = PlayerEffects::default();

            assert!(apply(&context, &mut effects), "{id}");
            assert!(matches!(
                effects.seat_hooks::<DeployTrait>(),
                [DeployTrait { unit: 0, grant: Grant::Layers(0), late: false }]
            ));
        }
    }
}
