use super::*;
use simcore_engine::engine::Battle;

#[derive(Debug, Clone)]
pub(super) struct LayerGrant {
    unit: usize,
    id: String,
    bonds: Option<Vec<String>>,
    amount: f64,
    cap: f64,
    cap_add: f64,
    cap_factor: f32,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum CapChange {
    Add(f64),
    Multiply(f64),
}

impl LayerGrant {
    pub fn register(
        effects: &mut PlayerEffects,
        unit: usize,
        id: &str,
        params: &Value,
        bonus: f64,
    ) -> usize {
        let base = n(&params["max_add_count_per_battle"]);
        let index = effects.seat_hooks::<Self>().len();
        effects.add_seat_hook(Self {
            unit,
            id: id.into(),
            amount: n(&params["bond_add_count"]),
            bonds: (s(&params["bond_type"]) == "bond_by_id").then(|| ids(&params["bond_id"])),
            cap: if base > 0. { base } else { f64::INFINITY },
            cap_add: bonus,
            cap_factor: 0.,
        });
        index
    }

    pub fn supports(ctx: &Context<'_>, allow_self: bool) -> bool {
        ctx.layer_gains && Self::supports_params(ctx.p, allow_self)
    }

    pub fn supports_params(p: &Value, allow_self: bool) -> bool {
        s(&p["garrison_type"]) == "garrison_add_bond"
            && (s(&p["bond_type"]) == "bond_by_id"
                || (allow_self && s(&p["bond_type"]) == "bond_self"))
            && s(&p["bond_add_type"]) == "by_count"
            && s(&p["conditionkey"]).is_empty()
    }

    pub fn from_context(ctx: &Context<'_>, effects: &mut PlayerEffects) -> usize {
        Self::register(
            effects,
            ctx.i,
            ctx.id,
            ctx.p,
            n(&ctx.input["commandLayerCapBonus"]),
        )
    }

    pub fn give(b: &mut Battle, index: usize, source: usize, bonds: Option<Vec<String>>) {
        Self::give_to(b, index, source, source, bonds);
    }

    pub fn give_to(
        b: &mut Battle,
        index: usize,
        source: usize,
        recipient: usize,
        bonds: Option<Vec<String>>,
    ) {
        let Some((effects, local)) = b.owner_effects(source) else {
            return;
        };
        let grant = effects.seat_hooks::<Self>()[index].clone();
        debug_assert_eq!(grant.unit, local);
        let cap = grant.effective_cap();
        let bonds = bonds
            .or(grant.bonds)
            .unwrap_or_else(|| b.actors()[recipient].bonds.clone());
        let key = format!("gar:{}:{recipient}", grant.id);
        for bond in bonds {
            b.gain_layers(
                &bond,
                grant.amount,
                true,
                Some(source),
                "garrison",
                Some((&key, cap)),
            );
        }
    }

    fn effective_cap(&self) -> f64 {
        let base = self.cap;
        let scaled = if self.cap_factor != 0. {
            // Round the scaled cap up before adding flat bonuses.
            f64::from((base as f32 * (1. + self.cap_factor)).ceil())
        } else {
            base
        };
        scaled + self.cap_add
    }

    pub fn change_caps(
        effects: &mut PlayerEffects,
        unit: usize,
        change: CapChange,
        regulation_hotfix: bool,
    ) {
        for grant in effects.seat_hooks_mut::<Self>() {
            if grant.unit == unit && grant.cap.is_finite() {
                if regulation_hotfix {
                    match change {
                        CapChange::Add(amount) => grant.cap_add += amount,
                        CapChange::Multiply(factor) => grant.cap_factor += (factor - 1.) as f32,
                    }
                } else {
                    let cap = grant.effective_cap();
                    // The frozen rules floor each multiplier in application order.
                    grant.cap = match change {
                        CapChange::Add(amount) => cap + amount,
                        CapChange::Multiply(factor) => (cap * factor).floor(),
                    };
                    grant.cap_add = 0.;
                }
            }
        }
    }
}

pub(super) fn ids(value: &Value) -> Vec<String> {
    s(value)
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

#[derive(Clone, Debug)]
pub(super) enum Grant {
    NoLayers,
    Layers(usize),
    Child(String),
    Respawn(gain_buff::RespawnCut),
    Bench(Vec<String>),
}

impl Grant {
    pub fn read(ctx: &Context<'_>, effects: &mut PlayerEffects, allow_self: bool) -> Option<Self> {
        let Context {
            p,
            id,
            data,
            player,
            ..
        } = *ctx;
        let key = s(&p["key"]);
        Some(match s(&p["garrison_type"]) {
            "garrison_trigger_buff"
                if key == "act1autochess_gar_event_enemykilled_inrange"
                    && s(&p["garrison_trigger_buff_key"])
                        == "act3autochess_gar_effect_addsp_inrange" =>
            {
                Grant::Child(s(&p["garrison_trigger_buff_garrison_key"]).into())
            }
            "garrison_trigger_buff"
                if matches!(
                    id,
                    "garrison_70_a" | "garrison_70_b" | "garrison_170_a" | "garrison_170_b"
                ) && p["garrison_trigger_buff_key"]
                    == "act3autochess_gar_effect_minus_respawn" =>
            {
                let child = &data["traits"][s(&p["garrison_trigger_buff_garrison_key"])]["params"];
                let cut = gain_buff::RespawnCut::read(child, player, effects)?;
                Grant::Respawn(cut)
            }
            "garrison_trigger_buff"
                if key == "act1autochess_gar_event_selfdead"
                    && p["garrison_trigger_buff_key"] == reserve_summon::BENCH_SWITCH =>
            {
                let child = &data["traits"][s(&p["garrison_trigger_buff_garrison_key"])];
                if s(&child["key"]) != reserve_summon::BENCH_SWITCH {
                    return None;
                }
                Grant::Bench(ids(&child["params"]["switch_bond_id"]))
            }
            "garrison_add_bond" if LayerGrant::supports(ctx, allow_self) => {
                Grant::Layers(LayerGrant::from_context(ctx, effects))
            }
            _ => return None,
        })
    }

    pub fn fire(self, b: &mut Battle, unit: usize) {
        match self {
            Grant::NoLayers => {}
            Grant::Layers(index) => LayerGrant::give(b, index, unit, None),
            Grant::Child(id) => add_sp::fire(b, unit, &id),
            Grant::Respawn(cut) => cut.apply(b, unit),
            Grant::Bench(required) => {
                b.summon_from_bench(unit, &required);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cap_changes_follow_instance_order_and_only_affect_the_recipient() {
        let mut effects = PlayerEffects::default();
        let params = json!({"max_add_count_per_battle":4,"bond_add_count":1});
        let a = LayerGrant::register(&mut effects, 0, "a", &params, -0.5);
        let b = LayerGrant::register(&mut effects, 1, "b", &params, 0.);
        let uncapped = LayerGrant::register(&mut effects, 0, "c", &Value::Null, 7.);
        LayerGrant::change_caps(&mut effects, 0, CapChange::Multiply(1.5), false);
        LayerGrant::change_caps(&mut effects, 0, CapChange::Add(0.75), false);
        let grants = effects.seat_hooks::<LayerGrant>();
        assert_eq!(grants[a].effective_cap(), 5.75);
        assert_eq!(grants[b].effective_cap(), 4.);
        assert_eq!(grants[uncapped].effective_cap(), f64::INFINITY);
    }

    #[test]
    fn regulation_hotfix_adds_factors_before_rounding_and_flat_bonuses() {
        let mut effects = PlayerEffects::default();
        let params = json!({"max_add_count_per_battle":4,"bond_add_count":1});
        let grant = LayerGrant::register(&mut effects, 0, "a", &params, 7.);
        LayerGrant::change_caps(&mut effects, 0, CapChange::Multiply(1.75), true);
        LayerGrant::change_caps(&mut effects, 0, CapChange::Add(14.), true);
        LayerGrant::change_caps(&mut effects, 0, CapChange::Multiply(1.3), true);
        assert_eq!(
            effects.seat_hooks::<LayerGrant>()[grant].effective_cap(),
            30.
        );
    }
}
