use crate::support;
use crate::trait_field::{build, spec, unit, wait_enemies};
use serde_json::json;
use simcore_model::combat::DamageType;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn arcane_shred_starts_over_on_a_reborn_enemy() {
    let mut field = spec(
        json!([unit(1, "chess_char_4_02_a", 1, 1, 0)]),
        json!({"arcaneShip": {"active": true, "tier": 2, "count": 6, "layers": 100}}),
    );
    field["spawns"][0]["enemyKey"] = json!("enemy_1104_lfkght");
    field["spawns"][0]["count"] = json!(1);
    field["enemyOverrides"] = json!({"enemy_1104_lfkght": {"stats": {"res": 20, "moveSpeed": 0.01}}});
    let mut b = build(support::pack(), &field);
    let target = wait_enemies(&mut b, 1)[0];
    for life in 1..=2 {
        for expected in [800., 810.] {
            let dealt = b.deal_damage(target, crate::support::ordinary_damage(None, DamageType::Arts, 1000.));
            assert!((dealt - expected).abs() < 1e-6, "life {life}: {dealt} vs {expected}");
        }
        if life == 1 {
            b.lose_hp(target, 1e9, None, &[]);
            crate::trait_field::advance(&mut b, 6.);
            assert!(b.actors()[target].is_alive());
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn arcane_shred_removes_resistance_without_amplifying_arts_below_zero() {
    let mut field = spec(
        json!([unit(1, "chess_char_4_02_a", 10, 3, 0)]),
        json!({"arcaneShip": {"active": true, "tier": 2, "count": 6, "layers": 100}}),
    );
    field["enemyOverrides"]["enemy_1007_slime"]["stats"]["res"] = json!(2);
    let mut b = build(support::pack(), &field);
    let target = wait_enemies(&mut b, 1)[0];
    // No source, so each hit lowers resistance once without an Arcane rider.
    for expected in [980., 990., 1000., 1000.] {
        let dealt = b.deal_damage(target, crate::support::ordinary_damage(None, DamageType::Arts, 1000.));
        assert!(
            (dealt - expected).abs() < 1e-6,
            "expected {expected}, got {dealt}"
        );
    }
}
