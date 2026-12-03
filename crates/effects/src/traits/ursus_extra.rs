use super::*;

/// The carrier raises the temporary 【乌萨斯】 layers each kill grants: ex_bond_cnt below the power tier,
/// ex_bond_cnt[power] at it. Several carriers keep the largest (the template overwrites only when greater).
pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let p = ctx.p;
    crate::synergies::ursus_kill_extra(effects, n(&p["ex_bond_cnt"]), n(&p["ex_bond_cnt[power]"]));
    true
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use simcore_model::effect_content::BleedSynergy;

    fn temp_per_kill(count: u32, garrisons: &[&str]) -> f64 {
        let player = json!({
            "units": [{"chessId": "carrier"}],
            "bonds": {"ursusShip": {"active": true, "tier": if count >= 6 { 2 } else { 1 }, "count": count}}
        });
        let data = json!({
            "units": {"carrier": {"synergies": ["ursusShip"], "traits": garrisons}},
            "synergies": {"ursusShip": {"thresholds": [3, 6], "buffs": [{"key": "env_gbuff_new", "p": {
                "power_bond_char_cnt": 6, "temp_bond_stack_cnt": 2, "temp_bond_stack_cnt[power]": 4}}]}},
            "traits": {
                "garrison_23_a": {"active": true, "key": "act3autochess_gar_effect_ursusexbondcnt",
                    "params": {"ex_bond_cnt": 2, "ex_bond_cnt[power]": 2}},
                "garrison_23_b": {"active": true, "key": "act3autochess_gar_effect_ursusexbondcnt",
                    "params": {"ex_bond_cnt": 4, "ex_bond_cnt[power]": 4}}
            }
        });
        let effects =
            crate::prepare_player(&player, &data, &[json!({})], &Value::Null, true).unwrap();
        effects.state.get::<BleedSynergy>().unwrap().temp_per_kill
    }

    #[test]
    fn ursus_garrison_raises_kill_layers() {
        assert_eq!(temp_per_kill(3, &[]), 2.);
        assert_eq!(temp_per_kill(6, &[]), 4.);
        assert_eq!(temp_per_kill(3, &["garrison_23_a"]), 4.);
        assert_eq!(temp_per_kill(6, &["garrison_23_a"]), 6.);
        assert_eq!(temp_per_kill(3, &["garrison_23_b"]), 6.);
        assert_eq!(temp_per_kill(6, &["garrison_23_b"]), 8.);
        // Two carriers: the larger one, not the sum.
        assert_eq!(temp_per_kill(3, &["garrison_23_a", "garrison_23_b"]), 6.);
    }
}
