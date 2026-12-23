// 浊心斯卡蒂 S3 clocks: her own bleed first ticks at 0.95 s; the damage first ticks 0.9 s after an enemy
// enters her aura, on a clock per enemy. Both then repeat every 1 s.
use crate::support;

use serde_json::json;
use simcore_engine::engine::{Battle, SkillActivation, SpGainOptions, SpSource};

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skadi2_s3_bleeds_and_hits_on_the_cast_clock_twenty_times() {
    let pack = support::pack();
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = json!([{
        "uid": 1, "kind": "chess", "chessId": "chess_char_6_03_a", "row": 9, "col": 3,
        "dir": "RIGHT", "items": [], "skillIndex": 2, "potential": 6
    }]);
    spec["routes"][0]["start"] = json!([9, 9]);
    spec["routes"][0]["end"] = json!([9, 2]);
    spec["spawns"] = json!([{
        "time": 0.1, "enemyKey": "enemy_1001_bigbo", "count": 1, "interval": 0.1, "routeIndex": 0
    }]);
    spec["timeLimit"] = json!(300);
    spec["enemyOverrides"] = json!({"enemy_1001_bigbo": {"stats": {
        "maxHp": 100_000_000, "atk": 0, "moveSpeed": 0.0001
    }}});
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b: Battle = support::build(&spec, &data).unwrap();
    let mut enemy = None;
    // Let the deploy-aligned 0.5 s heartbeat run an odd number of frames so it cannot line up with the cast.
    for _ in 0..47 {
        support::step(&mut b).unwrap();
        enemy = enemy.or((0..b.actors().len()).find(|&j| b.actors()[j].is_enemy()));
    }
    let j = enemy.unwrap();
    b.actor_mut(j).set_position((4., 9.));
    assert_eq!(
        b.actors()[0].skill_definition().unwrap().id,
        "skchr_skadi2_3"
    );
    b.gain_skill_points(0, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
    let mut start = None;
    let (mut own, mut tide) = (vec![], vec![]);
    let (mut hp, mut foe) = (b.actors()[0].hp(), b.actors()[j].hp());
    for _ in 0..(30 * 25) {
        support::step(&mut b).unwrap();
        let now = b.time();
        if start.is_none() && b.actors()[0].active {
            start = Some(now - 1. / 30.);
        }
        let a = &b.actors()[0];
        if a.hp() < hp - 1e-6 || !a.alive {
            own.push(now - start.unwrap());
        }
        if b.actors()[j].hp() < foe - 1e-6 {
            tide.push(now - start.unwrap());
        }
        hp = b.actors()[0].hp();
        foe = b.actors()[j].hp();
        if !b.actors()[0].alive {
            break;
        }
    }
    // 20 bleeds of 5% max HP from full health: the 20th at 19.95 s takes her down inside the 20 s skill.
    assert_eq!(own.len(), 20, "{own:?}");
    assert!(!b.actors()[0].alive);
    assert!((own[0] - 0.95).abs() < 0.05, "{own:?}");
    for w in own.windows(2) {
        assert!((w[1] - w[0] - 1.).abs() < 1e-6, "{own:?}");
    }
    assert_eq!(tide.len(), 20, "{tide:?}");
    assert!((tide[0] - 0.9).abs() < 0.05, "{tide:?}");
    for w in tide.windows(2) {
        assert!((w[1] - w[0] - 1.).abs() < 1e-6, "{tide:?}");
    }
}

// S3's tide damages each enemy on its own clock, first after 0.9 s and then every 1.0 s, and stops
// when the enemy leaves: an enemy that walks in mid-skill takes its first tide 0.9 s after it entered,
// not on the cast's clock.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skadi2_s3_tide_starts_its_clock_when_an_enemy_enters() {
    let pack = support::pack();
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = json!([{
        "uid": 1, "kind": "chess", "chessId": "chess_char_6_03_a", "row": 9, "col": 3,
        "dir": "RIGHT", "items": [], "skillIndex": 2, "potential": 6
    }]);
    spec["routes"][0]["start"] = json!([9, 9]);
    spec["routes"][0]["end"] = json!([9, 2]);
    spec["spawns"] = json!([{
        "time": 0.1, "enemyKey": "enemy_1001_bigbo", "count": 1, "interval": 0.1, "routeIndex": 0
    }]);
    spec["timeLimit"] = json!(300);
    spec["enemyOverrides"] = json!({"enemy_1001_bigbo": {"stats": {
        "maxHp": 100_000_000, "atk": 0, "moveSpeed": 0.0001
    }}});
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b: Battle = support::build(&spec, &data).unwrap();
    let mut enemy = None;
    for _ in 0..47 {
        support::step(&mut b).unwrap();
        enemy = enemy.or((0..b.actors().len()).find(|&j| b.actors()[j].is_enemy()));
    }
    let j = enemy.unwrap();
    b.actor_mut(j).set_position((0., 0.));
    b.gain_skill_points(0, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
    // 5.85 s into the skill: 175 frames after it became active
    while !b.actors()[0].active {
        support::step(&mut b).unwrap();
    }
    for _ in 0..175 {
        support::step(&mut b).unwrap();
    }
    b.actor_mut(j).set_position((4., 9.));
    let entered = b.time();
    let foe = b.actors()[j].hp();
    let mut first = None;
    for _ in 0..60 {
        support::step(&mut b).unwrap();
        if b.actors()[j].hp() < foe - 1e-6 {
            first = Some(b.time() - entered);
            break;
        }
    }
    let first = first.expect("no tide within 2 s");
    assert!(
        (first - 0.9).abs() < 0.05,
        "first tide {first} s after entering"
    );
}
