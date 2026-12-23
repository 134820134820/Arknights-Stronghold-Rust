// A skill without its own range uses the current attack range to start. Its expanded reach does not
// count before the cast: 赫德雷 S3 waits with full SP while enemies stand one tile beyond his two-tile
// range.
use crate::support;

use serde_json::json;
use simcore_engine::engine::{Battle, SpGainOptions, SpSource};

/// 赫德雷 (S3: no rangeId, ability_range_forward_extend 1) on (10,3) facing RIGHT, one harmless slime.
fn hodrer(pack: &simcore::pack::Pack) -> Battle {
    let mut spec = crate::base_spec();
    spec["players"][0]["units"][0] = json!({
        "uid": 1, "kind": "chess", "chessId": "chess_char_4_21_a", "row": 10, "col": 3,
        "dir": "RIGHT", "items": [], "skillIndex": 2, "potential": 6
    });
    spec["spawns"] = json!([{"time": 0, "enemyKey": "enemy_1007_slime", "count": 1, "interval": 1, "routeIndex": 0}]);
    spec["enemyOverrides"] =
        json!({"enemy_1007_slime": {"stats": {"atk": 0, "maxHp": 1_000_000, "moveSpeed": 0}}});
    let mut data = pack.resolve(&spec).unwrap();
    let skill = &data["unit"]["units"][0][0]["definition"]["skill"];
    assert_eq!(skill["id"], "skchr_hodrer_3");
    assert!(skill["rangeGrid"].is_null());
    if skill["trigger"]["rule"] == "ACTIVE_RANGE" {
        assert!(
            skill["trigger"]["grid"]
                .as_array()
                .is_some_and(|g| !g.is_empty())
        );
    }
    data["effect"] = pack.effects().clone();
    support::build(&spec, &data).unwrap()
}

/// Ticks run with the slime held on column `col` of row 10 and full SP until the skill runs; the tick it did.
fn cast_with_slime_on(b: &mut Battle, col: i32, ticks: u32) -> Option<u32> {
    for _ in 0..ticks {
        if !b.actors()[0].active {
            b.gain_skill_points(
                0,
                1000.,
                SpSource::Init,
                SpGainOptions {
                    ignore_lock: true,
                    silent: true,
                },
            );
        }
        if let Some(j) = b.actors().iter().position(|a| a.is_enemy() && a.alive) {
            b.reposition_enemy(j, (f64::from(col), 10.));
        }
        support::step(b).unwrap();
        if b.actors()[0].active {
            return Some(b.tick);
        }
    }
    None
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_skill_without_range_id_waits_for_its_current_attack_range() {
    let pack = support::pack();
    let mut b = hodrer(pack);
    // (10,5): the tile S3's +1 forward reach covers, outside the base 1-1 range (10,3)-(10,4).
    assert_eq!(cast_with_slime_on(&mut b, 5, 300), None);
    assert!(cast_with_slime_on(&mut b, 4, 60).is_some());
    let enemy = b
        .actors()
        .iter()
        .position(|a| a.is_enemy() && a.alive)
        .unwrap();
    b.reposition_enemy(enemy, (5., 10.));
    support::step(&mut b).unwrap();
    assert!(
        b.body_in_current_range(0, enemy),
        "S3 extends reach once active"
    );
}
