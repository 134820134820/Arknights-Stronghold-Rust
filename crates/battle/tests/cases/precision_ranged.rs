// The three-member 精准 bond reaches every operator that can be placed on ranged tiles. That includes
// melee operators whose trait allows it (温蒂, 歌蕾蒂娅), wherever they stand.
use crate::support;

use serde_json::json;
use simcore::pack::Pack;
use simcore_engine::engine::Battle;

const WEEDY: &str = "chess_char_4_05_a"; // 温蒂: MELEE, placeable on ranged tiles
const GLADIIA: &str = "chess_char_5_09_a"; // 歌蕾蒂娅: MELEE, placeable on ranged tiles
const SHARK: &str = "chess_char_1_03_a"; // 幽灵鲨: MELEE only

fn battle(pack: &Pack, tier: i64) -> Battle {
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = [WEEDY, GLADIIA, SHARK]
        .iter()
        .enumerate()
        .map(|(i, id)| {
            json!({"uid":i + 1,"kind":"chess","chessId":id,"row":10,"col":5 + i,"dir":"RIGHT","items":[]})
        })
        .collect();
    spec["players"][0]["bonds"] =
        json!({"preciShip": {"active": true, "tier": tier, "count": tier + 1, "layers": 0}});
    spec["flags"] =
        json!({"dpInit":100,"dpMax":100,"dpPerSec":0,"leadIn":0,"layerGainsEnabled":false});
    spec["spawns"] = json!([{"time":60,"enemyKey":"enemy_1007_slime","count":1,"routeIndex":0}]);
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    data["cells"] = json!(vec![87; 19 * 21]);
    support::build(&spec, &data).unwrap()
}

fn has_precision(b: &Battle, i: usize) -> bool {
    b.actors()[i]
        .buffs()
        .iter()
        .any(|buff| buff.key == "bond:preciShip")
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn three_precision_reaches_melee_operators_placeable_on_ranged_tiles() {
    let pack = support::pack();
    let mut b = battle(pack, 2);
    while !(0..3).all(|i| b.actors().get(i).is_some_and(|a| a.alive)) {
        support::step(&mut b).unwrap();
        assert!(b.time() < 5.);
    }
    assert!(has_precision(&b, 0));
    assert!(has_precision(&b, 1));
    assert!(!has_precision(&b, 2));

    // Two members give only their own pieces the bonus.
    let mut b = battle(pack, 1);
    while !(0..3).all(|i| b.actors().get(i).is_some_and(|a| a.alive)) {
        support::step(&mut b).unwrap();
        assert!(b.time() < 5.);
    }
    assert!((0..3).all(|i| !has_precision(&b, i)));
}
