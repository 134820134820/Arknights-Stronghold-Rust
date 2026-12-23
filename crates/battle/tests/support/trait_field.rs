use crate::support;
use serde_json::{Value, json};
use simcore::pack::Pack;
use simcore_engine::engine::Battle;

/// The base spec with the given units, bonds and tough, harmless slimes.
pub(crate) fn spec(units: Value, bonds: Value) -> Value {
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = units;
    spec["players"][0]["bonds"] = bonds;
    spec["routes"][0]["start"] = json!([10, 6]);
    spec["spawns"] = json!([{
        "time": 0.1, "enemyKey": "enemy_1007_slime", "count": 3, "interval": 0.1, "routeIndex": 0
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

pub(crate) fn advance(b: &mut Battle, seconds: f64) {
    let end = b.time() + seconds;
    while b.time() < end - 1e-9 {
        support::step(b).unwrap();
    }
}

pub(crate) fn enemies(b: &Battle) -> Vec<usize> {
    b.actors()
        .iter()
        .enumerate()
        .filter_map(|(j, a)| (a.alive && a.is_enemy()).then_some(j))
        .collect()
}

pub(crate) fn wait_enemies(b: &mut Battle, count: usize) -> Vec<usize> {
    for _ in 0..200 {
        let es = enemies(b);
        if es.len() >= count {
            return es;
        }
        support::step(b).unwrap();
    }
    panic!("enemies did not arrive");
}

pub(crate) fn slime_speed(spec: &mut Value, speed: f64, atk: f64) {
    spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["moveSpeed"] = json!(speed);
    spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["atk"] = json!(atk);
}

#[derive(Debug, Default)]
pub(crate) struct Tagged(pub(crate) Vec<(usize, f64)>);

pub(crate) fn record_tag(b: &mut Battle, tag: &'static str) {
    b.hooks_mut()
        .on_damage_hit
        .on(1000, false, move |b, j, dmg| {
            if dmg.tags.contains(&tag) {
                let t = b.time();
                b.content_mut().get_or_default::<Tagged>().0.push((j, t));
            }
        });
}

pub(crate) fn tagged(b: &Battle) -> Vec<(usize, f64)> {
    b.content().get::<Tagged>().map_or(vec![], |t| t.0.clone())
}

pub(crate) fn cast(b: &mut Battle, i: usize) {
    b.stop_skill(i);
    b.add_skill_charge(i);
    assert!(
        b.activate_ready_skill(i, simcore_engine::engine::SkillActivation::StoredCharge),
        "unit {i} could not cast at {}",
        b.time()
    );
}

/// `cast` once the unit can take a new cast: a cast holds the SKILL state for its ability's clip (skill_hold), and
/// no other cast starts meanwhile.
pub(crate) fn cast_when_able(b: &mut Battle, i: usize) {
    for _ in 0..300 {
        if !b.actors()[i].in_skill_state() && !b.actors()[i].spell_pending() {
            break;
        }
        support::step(b).unwrap();
    }
    cast(b, i);
}
