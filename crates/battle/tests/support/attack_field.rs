//! Deterministic single-lane setup for operator attack and summon tests.
use crate::support;
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, DeathReason, SkillActivation, SpGainOptions, SpSource};

pub(crate) fn op(id: &str, skill: usize, col: i32) -> Value {
    let mut u = json!({"kind":"chess","chessId":id,"row":9,"col":col,"dir":"RIGHT","items":[],"skillIndex":skill,"potential":6});
    if id.starts_with("char_") {
        u["chessId"] = json!("chess_char_6_diy1_b");
        u["diy"] = json!({"charId":id,"skillIndex":skill});
    }
    u
}
pub(crate) fn field(units: Vec<Value>, col: i32, count: usize) -> Battle {
    scenario(units, "enemy_1007_slime", col, count)
}
pub(crate) fn scenario(units: Vec<Value>, enemy: &str, col: i32, count: usize) -> Battle {
    let mut b = build_board(board_spec(units, enemy, col, count));
    step(&mut b, 16);
    b
}
pub(crate) fn board_spec(mut units: Vec<Value>, enemy: &str, col: i32, count: usize) -> Value {
    let mut spec =
        serde_json::from_str::<Value>(include_str!("../fixtures/crate.json")).unwrap()["spec"]
            .take();
    for (i, u) in units.iter_mut().enumerate() {
        u["uid"] = json!(i + 1);
    }
    spec["players"][0]["units"] = json!(units);
    spec["routes"][0]["start"] = json!([9, col]);
    spec["routes"][0]["end"] = json!([9, 2]);
    spec["spawns"] =
        json!([{"time":0.1,"enemyKey":enemy,"count":count,"interval":0.1,"routeIndex":0}]);
    spec["enemyOverrides"] = json!({(enemy):{"stats":{"atk":0,"maxHp":100000,"moveSpeed":0.001}}});
    spec
}
pub(crate) fn build_board(spec: Value) -> Battle {
    let pack = support::pack();
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    support::build(&spec, &data).unwrap()
}
pub(crate) fn step(b: &mut Battle, n: usize) {
    for _ in 0..n {
        support::step(b).unwrap();
    }
}
pub(crate) fn exit(b: &mut Battle, i: usize, killed: bool) {
    if killed {
        b.lose_hp(i, 1e7, None, &[]);
    } else {
        b.retreat(i, DeathReason::Retreat, false, false);
    }
    assert!(!b.actors()[i].alive);
}
pub(crate) fn defender(col: i32) -> Value {
    op("chess_char_2_12_b", 0, col)
}

pub(crate) fn cast(b: &mut Battle) {
    b.gain_skill_points(0, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
}
