use super::*;
#[derive(Debug)]
pub(super) struct SkillGrant {
    unit: usize,
    grant: Grant,
}

pub(super) fn install(h: &mut Hooks) {
    // Runs in registration order, after the kit's own skill start.
    h.on_skill_start.on(-10, false, |b, unit, _| {
        let Some((effects, local)) = b.owner_effects(unit) else {
            return;
        };
        let seat = b.field_slot(unit);
        for i in 0..effects.seat_hooks::<SkillGrant>().len() {
            let trigger = &b.field_effects(seat).seat_hooks::<SkillGrant>()[i];
            if trigger.unit == local {
                trigger.grant.clone().fire(b, unit);
            }
        }
    });
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let Context {
        p,
        layer_gains,
        i,
        id,
        ..
    } = *ctx;
    if matches!(id, "garrison_44_a" | "garrison_44_b")
        && s(&p["garrison_type"]) == "garrison_trigger_buff"
        && s(&p["garrison_trigger_buff_key"]) == "act3autochess_gar_effect_addsp_inrange"
    {
        effects.add_seat_hook(SkillGrant {
            unit: i,
            grant: Grant::Child(s(&p["garrison_trigger_buff_garrison_key"]).into()),
        });
        return true;
    }
    let own_bonds = s(&p["bond_type"]) == "bond_self";
    let supported = own_bonds || {
        s(&p["bond_type"]) == "bond_by_id"
            && (matches!(
                id,
                "garrison_43_a" | "garrison_43_b" | "garrison_47_a" | "garrison_47_b"
            ) || (s(&p["bond_id"]) == "sargonShip"
                && matches!(id, "garrison_42_a" | "garrison_42_b"))
                || (s(&p["bond_id"]) == "swiftShip,skillfulShip"
                    && matches!(id, "garrison_102_a" | "garrison_102_b"))
                || (s(&p["bond_id"]) == "swiftShip"
                    && effects.seat_state.get::<SkillEndSp>().is_some()))
    };
    if own_bonds && !layer_gains {
        return true;
    }
    if !supported || !LayerGrant::supports(ctx, true) {
        return false;
    }
    register(effects, i, id, p, ctx.input);
    true
}

pub(super) fn register(
    effects: &mut PlayerEffects,
    unit: usize,
    id: &str,
    p: &Value,
    input: &Value,
) {
    if !effects.layers.gains_enabled() {
        return;
    }
    let index = LayerGrant::register(effects, unit, id, p, n(&input["commandLayerCapBonus"]));
    effects.add_seat_hook(SkillGrant {
        unit,
        grant: Grant::Layers(index),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn updated_dual_bond_trait_registers_a_skill_grant() {
        let params = json!({
            "garrison_type":"garrison_add_bond",
            "bond_type":"bond_by_id",
            "bond_id":"swiftShip,skillfulShip",
            "bond_add_type":"by_count",
            "bond_add_count":1,
            "max_add_count_per_battle":2
        });
        let context = Context {
            player: &Value::Null,
            data: &Value::Null,
            p: &params,
            input: &Value::Null,
            payload: false,
            id: "garrison_102_a",
            i: 0,
            layer_gains: true,
            late: false,
        };
        let mut effects = PlayerEffects {
            layers: BondLayers::new(&Value::Null, true),
            ..PlayerEffects::default()
        };

        assert!(apply(&context, &mut effects));
        assert!(matches!(
            effects.seat_hooks::<SkillGrant>(),
            [SkillGrant { unit: 0, grant: Grant::Layers(0) }]
        ));
    }
}
