// The 炎 power tier draws one of five elements: neural, erosion, burn, apoptosis or rampage.
use crate::support;

use serde_json::json;
use simcore::pack::Pack;
use simcore_engine::engine::{Battle};
use simcore_model::combat::DamageType;

const YAN: [(&str, i32, i32); 6] = [
    ("chess_char_1_14_a", 10, 5),
    ("chess_char_2_18_a", 10, 6),
    ("chess_char_3_06_a", 10, 7),
    ("chess_char_3_20_a", 10, 8),
    ("chess_char_4_07_a", 9, 5),
    ("chess_char_4_23_a", 9, 6),
];

fn battle(pack: &Pack) -> Battle {
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = YAN
        .iter()
        .enumerate()
        .map(|(i, (id, row, col))| {
            json!({"uid":i + 1,"kind":"chess","chessId":id,"row":row,"col":col,"dir":"RIGHT","items":[]})
        })
        .collect();
    spec["players"][0]["bonds"] =
        json!({"yanShip": {"active": true, "tier": 2, "count": 6, "layers": 0}});
    spec["flags"] =
        json!({"dpInit":100,"dpMax":100,"dpPerSec":0,"leadIn":0,"layerGainsEnabled":false});
    spec["routes"] =
        json!([{"motion":"WALK","start":[12,9],"end":[12,2],"checkpoints":[["WAIT",1000]]}]);
    spec["spawns"] = json!([{"time":0.1,"enemyKey":"enemy_1007_slime","count":1,"routeIndex":0}]);
    spec["enemyOverrides"] = json!({"enemy_1007_slime":{"stats":{"atk":0,"maxHp":10000000}}});
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    data["cells"] = json!(vec![87; 19 * 21]);
    support::build(&spec, &data).unwrap()
}

#[derive(Debug, Default)]
struct Elements(Vec<&'static str>);

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn six_yan_rider_draws_rampage_as_the_fifth_element() {
    let pack = support::pack();
    let mut b = battle(pack);
    let slime = |b: &Battle| {
        b.actors()
            .iter()
            .position(|a| a.key() == "enemy_1007_slime" && a.alive)
    };
    let fielded = |b: &Battle| {
        b.actors()
            .iter()
            .filter(|a| !a.is_enemy() && a.alive)
            .count()
    };
    while slime(&b).is_none() || fielded(&b) < YAN.len() {
        support::step(&mut b).unwrap();
        assert!(b.time() < 5.);
    }
    let slime = slime(&b).unwrap();
    b.hooks_mut()
        .on_element_hit
        .on(-1000, false, |b, _, event| {
            if event.tags.contains(&"bond:yan") {
                if let Some(element) = event.element {
                    b.content_mut().get_or_default::<Elements>().0.push(element);
                }
                // Keep the gauge empty so that no burst lock stops later riders.
                event.cancel = true;
            }
        });
    for _ in 0..2000 {
        b.deal_damage(slime, crate::support::ordinary_damage(Some(0), DamageType::Phys, 1.));
    }
    let seen = b
        .content()
        .get::<Elements>()
        .map_or(vec![], |e| e.0.clone());
    assert!(seen.len() >= 1900, "riders: {}", seen.len());
    for kind in ["neural", "erosion", "burn", "apoptosis", "rampage"] {
        let share = seen.iter().filter(|&&e| e == kind).count() as f64 / seen.len() as f64;
        assert!((share - 0.2).abs() < 0.04, "{kind}: {share}");
    }
}
