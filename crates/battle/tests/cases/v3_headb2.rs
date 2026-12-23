//! 怒潮凛冬 talent 汹涌怒火: highlands next to the field, counted across the whole map.
use crate::support;

use serde_json::json;
use simcore_engine::engine::Battle;

fn field(pack: &simcore::pack::Pack) -> Battle {
    // act3autochess_m03: the solo field is rows 9..12; row 8 under the row-9 lane is a highland strip
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = json!([
        {"uid": 1, "kind": "chess", "chessId": "chess_char_5_02_b", "row": 9, "col": 5, "dir": "RIGHT",
         "items": [], "skillIndex": 0, "potential": 1}
    ]);
    spec["routes"] =
        json!([{"motion": "WALK", "start": [9, 10], "end": [9, 2], "checkpoints": []}]);
    spec["spawns"] = json!([{"time": 0.1, "enemyKey": "enemy_1007_slime", "count": 1, "interval": 1, "routeIndex": 0}]);
    spec["enemyOverrides"] = json!({"enemy_1007_slime": {"stats": {"atk": 0, "maxHp": 1000000}}});
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    support::build(&spec, &data).unwrap()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn headb2_splash_uses_the_highland_strip_beside_the_field() {
    let pack = support::pack();
    let mut b = field(pack);
    assert!(!b.battlefield().inside((8, 6)) && b.battlefield().terrain_high((8, 6)));
    // the slime walks the row-9 lane into 怒潮's block; each attack on it splashes the row-8 highlands,
    // which hit the ground enemies on their four sides and stall them for 0.5 s
    let mut stalled = false;
    for _ in 0..30 * 40 {
        support::step(&mut b).unwrap();
        let s = b.actors().len() - 1;
        if b.actors()[s].is_enemy()
            && b.actors()[s]
                .buffs()
                .iter()
                .any(|buff| buff.key == "sluggish")
        {
            stalled = true;
            break;
        }
    }
    assert!(stalled, "no highland stall reached the lane");
}
