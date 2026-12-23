use crate::support;
use serde_json::{Value, json};
use simcore_engine::engine::Battle;

pub(crate) fn setup(id: &str, items: &[&str]) -> Value {
    let mut spec =
        serde_json::from_str::<Value>(include_str!("../fixtures/crate.json")).unwrap()["spec"]
            .take();
    spec["players"][0]["units"] = json!([{
        "uid":1,"kind":"chess","chessId":id,"row":10,"col":5,"dir":"RIGHT",
        "items":items,"skillIndex":0,"potential":6
    }]);
    spec["players"][0]["bonds"] = json!({});
    spec["routes"][0]["start"] = json!([10, 6]);
    spec["spawns"] = json!([{"time":0.1,"enemyKey":"enemy_1007_slime","count":1,"routeIndex":0}]);
    spec["enemyOverrides"] = json!({"enemy_1007_slime":{"stats":{
        "atk":0,"maxHp":1.0e9,"def":0,"res":0,"moveSpeed":0.01
    }}});
    spec
}

pub(crate) fn start(spec: &Value) -> Battle {
    let mut data = support::pack().resolve(spec).unwrap();
    data["effect"] = support::pack().effects().clone();
    let mut battle = support::build(spec, &data).unwrap();
    for _ in 0..5 {
        support::step(&mut battle).unwrap();
    }
    battle
}

pub(crate) fn enemy(b: &Battle) -> usize {
    b.actors().iter().position(|a| a.is_enemy()).unwrap()
}
