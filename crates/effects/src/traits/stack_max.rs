use super::*;
use gain_buff::AROUND_EIGHT;
use layer_grant::{CapChange, ids};
use simcore_engine::engine::Battle;

#[derive(Clone, Copy, Debug)]
enum Scope {
    Global,
    Front,
    Around,
}

#[derive(Debug, Clone)]
struct StackMax {
    unit: usize,
    id: String,
    from_parent: bool,
    scope: Scope,
    shared_bond: bool,
    required: Vec<String>,
    /// The filter also takes 【调和】 members (see bond_filter_passes).
    harmony: bool,
    change: CapChange,
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    register(ctx, ctx.id, ctx.p, false, effects)
}

pub(super) fn register(
    ctx: &Context<'_>,
    id: &str,
    p: &Value,
    from_parent: bool,
    effects: &mut PlayerEffects,
) -> bool {
    let scope = match (n(&p["use_global_range"]), s(&p["range_id"])) {
        (1., _) => Scope::Global,
        (_, "1-1") => Scope::Front,
        (_, "x-4") => Scope::Around,
        _ => return false,
    };
    let change = if let Some(add) = number(&p["max_add"]) {
        CapChange::Add(add)
    } else if let Some(factor) = number(&p["max_factor"]) {
        CapChange::Multiply(1. + factor)
    } else {
        return false;
    };
    if !effects.layers.gains_enabled() {
        return true;
    }
    let required = ids(&p["filter_bond_ids"]);
    // A Harmony operator matches
    // a listed core bond even
    // when neither Harmony nor
    // the listed bond is active.
    let harmony = required
        .iter()
        .any(|id| enabled(&ctx.data["synergies"][id]["core"]));
    effects.add_seat_hook(StackMax {
        unit: ctx.i,
        id: id.into(),
        scope,
        from_parent,
        harmony,
        required,
        shared_bond: n(&p["filter_bond_by_self"]) == 1.,
        change,
    });
    true
}

/// Accept any of the listed bonds,
/// including Harmony when enabled. An
/// empty list accepts every operator.
fn bond_filter_passes(required: &[String], harmony: bool, bonds: &[String]) -> bool {
    required.is_empty()
        || required.iter().any(|bond| bonds.contains(bond))
        || (harmony && bonds.iter().any(|bond| bond == "maniShip"))
}

fn apply_stack_max(b: &mut Battle, seat: usize, rule: &StackMax) {
    let start = b.player_effect_roster(seat).1.start;
    let source_id = start + rule.unit;
    let source = &b.actors()[source_id];
    let recipients: Vec<_> = b
        .deployment_members(false)
        .filter(|(i, a)| {
            a.field_seat() == Some(seat)
                && (!rule.shared_bond
                    || (*i != source_id && a.bonds.iter().any(|bond| source.bonds.contains(bond))))
                && bond_filter_passes(&rule.required, rule.harmony, &a.bonds)
                && match rule.scope {
                    Scope::Global => true,
                    Scope::Front => *i == source_id
                        || b.inside_range(source_id, *i, &[[0, 1]]),
                    Scope::Around => b.inside_range(source_id, *i, AROUND_EIGHT),
                }
        })
        .map(|(i, _)| i)
        .collect();
    for unit in recipients {
        LayerGrant::change_caps(b.field_effects_mut(seat), unit - start, rule.change);
    }
}

pub(super) fn apply_rules(b: &mut Battle, seat: usize, first: usize) {
    let rules = b.field_effects(seat).seat_hooks::<StackMax>().to_vec();
    for rule in &rules[first..] {
        if rule.from_parent
            || !rules
                .iter()
                .any(|p| p.from_parent && p.unit == rule.unit && p.id == rule.id)
        {
            apply_stack_max(b, seat, rule);
        }
    }
}

pub(super) fn install(hooks: &mut Hooks) {
    // A trait referenced as another's child runs at its parent's position only.
    hooks.on_battle_start.on(0, false, |b| {
        for seat in 0..b.player_effect_rosters().count() {
            apply_rules(b, seat, 0);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    // the trait lists two bonds; an operator with either qualifies.
    #[test]
    fn bond_filter_is_any_of_the_listed_bonds() {
        let required = ids(&json!("kjeragShip,skillfulShip"));
        let own = |b: &[&str]| b.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(bond_filter_passes(&required, false, &own(&["kjeragShip"])));
        assert!(bond_filter_passes(&required, false, &own(&["skillfulShip", "yanShip"])));
        assert!(bond_filter_passes(&required, false, &own(&["kjeragShip", "skillfulShip"])));
        assert!(!bond_filter_passes(&required, false, &own(&["yanShip"])));
        assert!(bond_filter_passes(&[], false, &own(&[])));
        // Harmony qualifies whenever a listed bond is core, even before activation.
        assert!(!bond_filter_passes(&required, false, &own(&["maniShip"])));
        assert!(bond_filter_passes(&required, true, &own(&["maniShip", "yanShip"])));
    }

    // Kjerag's core status alone qualifies a Harmony
    // operator. Neither bond needs to be active.
    #[test]
    fn harmony_members_pass_the_kjerag_stack_cap_filter_without_activation() {
        for (mani, core, expect) in [(true, true, true), (false, true, true), (true, false, false)] {
            let player = json!({
                "units": [{"chessId": "svash"}],
                "bonds": {"maniShip": {"active": mani, "tier": i64::from(mani)}}
            });
            let data = json!({
                "units": {"svash": {"traits": ["garrison_227_a"]}},
                "synergies": {"kjeragShip": {"core": core}, "skillfulShip": {}},
                "traits": {"garrison_227_a": {"active": true, "key": "act3autochess_gar_effect_bondstackmax",
                    "params": {"max_factor": 0.75, "range_id": "1-1", "filter_bond_ids": "kjeragShip,skillfulShip"}}}
            });
            let effects = crate::prepare_player(&player, &data, &[json!({})], true).unwrap();
            let rules = effects.seat_hooks::<StackMax>();
            assert_eq!(rules.len(), 1);
            assert_eq!(rules[0].harmony, expect, "mani {mani} core {core}");
        }
    }
}
