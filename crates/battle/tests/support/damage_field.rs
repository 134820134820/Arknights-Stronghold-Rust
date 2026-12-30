use crate::support;
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff, SkillActivation};

pub(crate) fn field(ids: &[&str]) -> Value {
    let mut spec =
        serde_json::from_str::<Value>(include_str!("../fixtures/crate.json")).unwrap()["spec"]
            .take();
    let units: Vec<_> = ids
        .iter()
        .enumerate()
        .map(|(i, id)| {
            json!({
                "uid":i+1,"kind":"chess","chessId":format!("chess_char_{id}_a"),
                "row":10,"col":i+1,"dir":"RIGHT","items":[],"skillIndex":0,"potential":6
            })
        })
        .collect();
    spec["players"][0]["units"] = json!(units);
    spec["players"][0]["bonds"] = json!({});
    spec["routes"][0]["start"] = json!([10, 7]);
    spec["spawns"] = json!([{"time":0.1,"enemyKey":"enemy_1007_slime","count":1,"routeIndex":0}]);
    spec["enemyOverrides"] = json!({"enemy_1007_slime":{"stats":{
        "atk":0,"maxHp":1000000.,"def":0,"res":0,"moveSpeed":0.01
    }}});
    spec
}

pub(crate) fn start(spec: &Value) -> (Battle, usize) {
    let mut data = support::pack().resolve(spec).unwrap();
    data["effect"] = support::pack().effects().clone();
    let mut b = support::build(spec, &data).unwrap();
    step(&mut b, 6);
    let target = b
        .actors()
        .iter()
        .position(|a| a.is_enemy() && a.alive)
        .unwrap();
    (b, target)
}

pub(crate) fn step(b: &mut Battle, frames: usize) {
    for _ in 0..frames {
        support::step(b).unwrap();
    }
}

pub(crate) fn hit(b: &mut Battle, source: usize, target: usize) {
    let hit = crate::support::true_strike(b, source);
    b.deal_damage(target, hit);
}

pub(crate) fn loss(b: &mut Battle, target: usize, frames: usize) -> f64 {
    let hp = b.actors()[target].hp();
    step(b, frames);
    hp - b.actors()[target].hp()
}

pub(crate) fn check(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-5,
        "got {actual}, expected {expected}"
    );
}

pub(crate) fn ursus(count: usize, items: &[&str]) -> (Battle, usize) {
    let mut spec = field(&["1_16"]);
    spec["flags"]["layerGainsEnabled"] = json!(!items.is_empty());
    spec["players"][0]["bonds"] =
        json!({"ursusShip":{"active":true,"tier":count/3,"count":count,"layers":0}});
    spec["players"][0]["units"][0]["items"] = json!(items);
    start(&spec)
}

// Install an actual overflow shield on the same controlled Ursus target as the
// other split tests. Don't depend on which bonds a season grants Varkis.
pub(crate) fn overflow_shield(amount: f64) -> Buff {
    let mut spec = field(&["1_10"]);
    spec["players"][0]["units"][0]["skillIndex"] = json!(1);
    let (mut b, _) = start(&spec);
    b.actor_mut(0).resume_skill_without_events();
    b.heal(0, 0, amount, false);
    let mut shield = b.actors()[0]
        .buffs()
        .iter()
        .find(|f| f.key == "varkis:barrier")
        .unwrap()
        .clone();
    check(shield.absorption(), amount);
    shield.seq = 0;
    shield.ticker = None;
    shield
}

/// Rosesa, the first unit, with her S2 up and on whoever stands in her range.
pub(crate) fn open_salt(b: &mut Battle) {
    b.stop_skill(0);
    b.add_skill_charge(0);
    assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
    for _ in 0..60 {
        step(b, 1);
        if b.actors()[0].active {
            return step(b, 1);
        }
    }
    panic!("her skill never opened");
}
