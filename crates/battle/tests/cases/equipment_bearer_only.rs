use crate::support;
use crate::trait_field::{advance, unit};
use serde_json::json;
use simcore_engine::engine::{Battle};
use simcore_model::combat::DamageType;

const MAGE: &str = "chess_char_2_08_a";

/// A bearer of `items` (unit 0), an enemy, and the 莱塔尼亚 summon a fallen member (unit 1) left.
fn field(items: &[&str]) -> (Battle, usize, usize) {
    let mut bearer = unit(1, MAGE, 10, 3, 0);
    bearer["items"] = json!(items);
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = json!([bearer, unit(2, "chess_char_2_07_a", 10, 5, 0)]);
    spec["players"][0]["bonds"] =
        json!({"lethaniaShip": {"active": true, "tier": 2, "count": 6, "layers": 10}});
    spec["timeLimit"] = json!(1000);
    spec["flags"] = json!({"dpInit":100,"dpMax":100,"dpPerSec":0,"leadIn":0,"layerGainsEnabled":true});
    spec["routes"] = json!([{"motion":"WALK","start":[16,18],"end":[16,2],"checkpoints":[["WAIT",1000]]}]);
    spec["spawns"] = json!([{"time":0.1,"enemyKey":"enemy_1007_slime","count":1,"routeIndex":0}]);
    spec["enemyOverrides"] = json!({"enemy_1007_slime":{"stats":{"atk":0,"maxHp":1e9,"moveSpeed":0.01}}});
    let mut data = crate::resolve(&spec);
    data["cells"] = json!(vec![87; 19 * 21]);
    let mut b = support::build(&spec, &data).unwrap();
    advance(&mut b, 2.);
    b.knock_out(1);
    let find = |b: &Battle, summon: bool| {
        b.actors()
            .iter()
            .position(|a| a.alive && a.key().starts_with("enemy_") && a.is_enemy() != summon)
            .unwrap()
    };
    let (foe, summon) = (find(&b, false), find(&b, true));
    (b, foe, summon)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn only_the_bearers_damage_silences() {
    let (mut b, foe, summon) = field(&["chess_item_3_07_e_a"]);
    for (source, expected) in [(summon, false), (0, true)] {
        b.deal_damage(foe, crate::support::ordinary_damage(Some(source), DamageType::Arts, 10.));
        let silenced = b.actors()[foe].buffs().iter().any(|buff| buff.status_key() == "silence");
        assert_eq!(silenced, expected, "hit by {}", b.actors()[source].key());
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_solvent_drains_only_its_bearer() {
    let losses = |items: &[&str]| {
        let (mut b, _, summon) = field(items);
        let hp = [0, summon].map(|i| b.actors()[i].hp());
        advance(&mut b, 3.);
        [hp[0] - b.actors()[0].hp(), hp[1] - b.actors()[summon].hp()]
    };
    let (plain, solvent) = (losses(&[]), losses(&["chess_item_1_05_e_a"]));
    assert_eq!(solvent[0] - plain[0], 180.);
    assert_eq!(solvent[1], plain[1], "the summon was drained");
}
