// 斯卡蒂's talent 深海掠食者 raises the ATK of every abyssal hunter in the squad. It applies to each piece when
// its unit is made, so a hand piece that joins mid-battle takes it too.
use crate::support;

use serde_json::json;
use simcore::pack::Pack;
use simcore_engine::engine::{Battle, DamageEvent};
use simcore_model::combat::DamageType;

const SKADI: &str = "chess_char_3_11_a"; // 斯卡蒂
const CARRIER: &str = "chess_char_3_20_a"; // garrison_223_a / 224_a: on its death a kazimierzShip bench piece takes over
const GHOST: &str = "chess_char_1_03_a"; // 幽灵鲨, an abyssal hunter

fn battle(pack: &Pack) -> Battle {
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = json!([
        {"uid":1,"kind":"chess","chessId":SKADI,"row":10,"col":5,"dir":"RIGHT","items":[]},
        {"uid":2,"kind":"chess","chessId":CARRIER,"row":10,"col":7,"dir":"RIGHT","items":[]}
    ]);
    // The bench input's bonds decide who may answer the carrier's kazimierzShip switch.
    spec["players"][0]["bench"] = json!([
        {"uid":9,"kind":"chess","chessId":GHOST,"dir":"RIGHT","items":[],"skillIndex":0,"potential":1,
         "cultivate":1,"idx":0,"bonds":["kazimierzShip","egirShip","indomShip"]}
    ]);
    spec["players"][0]["bonds"] =
        json!({"kazimierzShip": {"active": true, "tier": 1, "count": 3, "layers": 0}});
    spec["flags"] =
        json!({"dpInit":100,"dpMax":100,"dpPerSec":0,"leadIn":0,"layerGainsEnabled":false});
    spec["routes"] =
        json!([{"motion":"WALK","start":[12,9],"end":[12,2],"checkpoints":[["WAIT",1000]]}]);
    spec["spawns"] = json!([{"time":0.1,"enemyKey":"enemy_1007_slime","count":1,"routeIndex":0}]);
    spec["enemyOverrides"] = json!({"enemy_1007_slime":{"stats":{"atk":0,"maxHp":1000000}}});
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    data["cells"] = json!(vec![87; 19 * 21]);
    support::build(&spec, &data).unwrap()
}

fn predator(b: &Battle, i: usize) -> bool {
    b.actors()[i]
        .buffs()
        .iter()
        .any(|buff| buff.key == "talent:skadi_predator")
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_bench_hunter_that_joins_mid_battle_takes_skadis_predator_talent() {
    let pack = support::pack();
    let mut b = battle(pack);
    let slime = |b: &Battle| {
        b.actors()
            .iter()
            .position(|a| a.key() == "enemy_1007_slime" && a.alive)
    };
    while slime(&b).is_none() || !b.actors()[0].alive || !b.actors()[1].alive {
        support::step(&mut b).unwrap();
        assert!(b.time() < 5.);
    }
    assert!(predator(&b, 0));
    assert!(!predator(&b, 1));
    let enemy = slime(&b).unwrap();
    b.deal_damage(1, DamageEvent::new(Some(enemy), DamageType::True, 1e8));
    assert!(!b.actors()[1].alive);
    let ghost = (0..b.actors().len())
        .find(|&i| {
            !b.actors()[i].is_enemy() && b.actors()[i].alive && *b.actors()[i].uid() == json!(9)
        })
        .expect("the bench hunter came in");
    assert!(predator(&b, ghost));
}
