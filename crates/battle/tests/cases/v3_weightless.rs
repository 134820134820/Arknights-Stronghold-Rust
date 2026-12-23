// 失重 is one shared state that does not stack: 安洁莉娜 S3, 霍尔海雅's second talent and 予愿安洁莉娜's first
// talent all apply the same buff.
use crate::support;

use serde_json::json;
use simcore_engine::engine::{Battle, Buff, MASS_LOSS, SkillActivation, SpGainOptions, SpSource};

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn aglina_s3_adds_no_second_weightless_to_an_enemy_that_has_one() {
    let pack = support::pack();
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = json!([{
        "uid": 1, "kind": "chess", "chessId": "chess_char_4_25_a", "row": 9, "col": 3,
        "dir": "RIGHT", "items": [], "skillIndex": 2, "potential": 6
    }]);
    spec["routes"][0]["start"] = json!([9, 9]);
    spec["routes"][0]["end"] = json!([9, 2]);
    spec["spawns"] = json!([{
        "time": 0.1, "enemyKey": "enemy_1001_bigbo", "count": 2, "interval": 0.1, "routeIndex": 0
    }]);
    spec["enemyOverrides"] = json!({"enemy_1001_bigbo": {"stats": {
        "maxHp": 10_000_000, "atk": 0, "moveSpeed": 0.0001
    }}});
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b: Battle = support::build(&spec, &data).unwrap();
    let mut enemies = vec![];
    for _ in 0..60 {
        support::step(&mut b).unwrap();
        enemies = (0..b.actors().len())
            .filter(|&j| b.actors()[j].is_enemy() && b.actors()[j].alive)
            .collect();
        if enemies.len() == 2 {
            break;
        }
    }
    let (held, free) = (enemies[0], enemies[1]);
    let base = b.actors()[held].mass();
    let mut other = Buff::new("heyak:weightless", json!({"massFlat": -1})).in_group(MASS_LOSS);
    other.persist = true;
    b.actor_mut(held).put(other);
    b.gain_skill_points(0, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
    for _ in 0..30 {
        support::step(&mut b).unwrap();
    }
    assert!(b.actors()[0].active);
    let has = |b: &Battle, j: usize| {
        b.actors()[j]
            .buffs()
            .iter()
            .any(|x| x.key == "aglina:weightless")
    };
    assert!(has(&b, free));
    assert!(!has(&b, held));
    assert_eq!(b.actors()[held].mass(), base - 1.);
}
