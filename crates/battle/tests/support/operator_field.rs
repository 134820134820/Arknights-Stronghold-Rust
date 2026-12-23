use crate::support;
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Flag, SkillActivation, SpGainOptions, SpSource};

pub(crate) fn field(id: &str, skill: usize, count: usize) -> Battle {
    setup(id, skill, count, None, 20)
}

pub(crate) fn setup(
    id: &str,
    skill: usize,
    count: usize,
    module: Option<&str>,
    frames: usize,
) -> Battle {
    scenario(id, skill, count, module, frames, |_| {})
}

pub(crate) fn scenario(
    id: &str,
    skill: usize,
    count: usize,
    module: Option<&str>,
    frames: usize,
    edit: impl FnOnce(&mut Value),
) -> Battle {
    let mut spec =
        serde_json::from_str::<Value>(include_str!("../fixtures/crate.json")).unwrap()["spec"]
            .take();
    let mut u = json!({"uid":1,"kind":"chess","chessId":id,"row":9,"col":6,"dir":"RIGHT","items":[],"skillIndex":skill,"potential":6});
    if id.starts_with("char_") {
        u["chessId"] = json!("chess_char_6_diy1_b");
        u["diy"] = json!({"charId":id,"skillIndex":skill});
        if let Some(module) = module {
            u["diy"]["uniEquipId"] = json!(module);
        }
    }
    if !id.starts_with("char_")
        && let Some(module) = module
    {
        u["moduleId"] = json!(module);
    }
    spec["players"][0]["units"] = json!([u]);
    spec["routes"][0]["start"] = json!([9, 7]);
    spec["routes"][0]["end"] = json!([9, 2]);
    spec["spawns"] = json!([{"time":0.1,"enemyKey":"enemy_1007_slime","count":count,"interval":0.1,"routeIndex":0}]);
    spec["enemyOverrides"] =
        json!({"enemy_1007_slime":{"stats":{"atk":0,"maxHp":100000,"moveSpeed":0.001}}});
    edit(&mut spec);
    let pack = support::pack();
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(&spec, &data).unwrap();
    for _ in 0..frames {
        support::step(&mut b).unwrap();
    }
    b
}

pub(crate) fn cast(b: &mut Battle) {
    b.gain_skill_points(0, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
}

pub(crate) fn losses(b: &mut Battle, target: usize, frames: usize) -> Vec<(usize, f64, bool)> {
    let mut hits = vec![];
    for f in 1..=frames {
        let hp = b.actors()[target].hp();
        support::step(b).unwrap();
        let e = &b.actors()[target];
        if e.hp() < hp {
            hits.push((f, hp - e.hp(), e.flag(Flag::Stun)));
        }
    }
    hits
}

pub(crate) fn advance(b: &mut Battle, frames: usize) {
    for _ in 0..frames {
        support::step(b).unwrap();
    }
}

pub(crate) fn enemy(b: &Battle) -> usize {
    b.actors().iter().position(|a| a.is_enemy()).unwrap()
}

pub(crate) fn close(value: f64, expected: f64) {
    assert!(
        (value - expected).abs() < 0.01,
        "{value} expected {expected}"
    );
}
