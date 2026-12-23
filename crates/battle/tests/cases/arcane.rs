use crate::support;
use crate::trait_field::{build, spec, unit, wait_enemies};
use serde_json::json;
use simcore_engine::engine::DamageEvent;
use simcore_model::combat::DamageType;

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
        let dealt = b.deal_damage(target, DamageEvent::new(None, DamageType::Arts, 1000.));
        assert!(
            (dealt - expected).abs() < 1e-6,
            "expected {expected}, got {dealt}"
        );
    }
}
