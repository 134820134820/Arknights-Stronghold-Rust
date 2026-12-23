use crate::support;
use serde_json::{Value, json};
use simcore::pack::Pack;
use simcore_engine::engine::Battle;

/// The base spec with the given units and slow, harmless, unkillable slimes.
pub(crate) fn spec(units: Value) -> Value {
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = units;
    spec["players"][0]["bonds"] = json!({});
    spec["spawns"] = json!([{
        "time": 0.1, "enemyKey": "enemy_1007_slime", "count": 1, "interval": 0.1, "routeIndex": 0
    }]);
    spec["enemyOverrides"] = json!({"enemy_1007_slime": {"stats": {
        "atk": 0, "maxHp": 1.0e9, "def": 0, "res": 0, "moveSpeed": 0.01
    }}});
    spec
}

pub(crate) fn unit(uid: u64, chess: &str, row: i64, col: i64, skill: usize) -> Value {
    json!({
        "uid": uid, "kind": "chess", "chessId": chess, "row": row, "col": col,
        "dir": "RIGHT", "items": [], "skillIndex": skill, "potential": 6
    })
}

pub(crate) fn build(pack: &Pack, spec: &Value) -> Battle {
    let mut data = pack.resolve(spec).unwrap();
    data["effect"] = pack.effects().clone();
    support::build(spec, &data).unwrap()
}

pub(crate) fn step(b: &mut Battle) {
    assert!(b.result.is_none(), "the battle ended at {}", b.time());
    support::step(b).unwrap();
}

#[derive(Debug, Default)]
pub(crate) struct Heals(pub(crate) Vec<(f64, usize, f64)>);

pub(crate) fn heals(b: &Battle) -> Vec<(f64, usize, f64)> {
    b.content().get::<Heals>().map_or(vec![], |h| h.0.clone())
}
