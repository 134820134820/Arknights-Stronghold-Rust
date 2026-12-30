//! 冻河 S2 意欲呼啸之心.
use crate::support;

use serde_json::{Value, json};
use simcore_engine::engine::{Battle, SpGainOptions, SpSource};

fn field(pack: &simcore::pack::Pack) -> Battle {
    bonded_field(pack, "chess_char_1_06_a", json!({}))
}

fn bonded_field(pack: &simcore::pack::Pack, second: &str, bonds: Value) -> Battle {
    let mut spec = crate::base_spec();
    spec["players"][0]["bonds"] = bonds;
    spec["players"][0]["units"] = json!([
        {"uid": 1, "kind": "chess", "chessId": "chess_char_5_25_a", "row": 9, "col": 3, "dir": "RIGHT",
         "items": [], "skillIndex": 1, "potential": 1},
        {"uid": 2, "kind": "chess", "chessId": second, "row": 10, "col": 3, "dir": "RIGHT",
         "items": [], "skillIndex": 1, "potential": 1},
        {"uid": 3, "kind": "chess", "chessId": "chess_char_4_02_a", "row": 11, "col": 3, "dir": "RIGHT",
         "items": [], "skillIndex": 2, "potential": 1}
    ]);
    spec["spawns"] = json!([{"time": 0.1, "enemyKey": "enemy_1007_slime", "count": 1, "interval": 1, "routeIndex": 0}]);
    spec["enemyOverrides"] =
        json!({"enemy_1007_slime": {"stats": {"atk": 0, "maxHp": 1000000, "moveSpeed": 0.01}}});
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    support::build(&spec, &data).unwrap()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_skill_starts_under_the_medical_bonds_shelter_beside_tocka() {
    let medical = json!({"docShip": {"active": true, "tier": 2, "count": 3, "layers": 100}});
    let mut b = bonded_field(support::pack(), "chess_char_1_15_a", medical);
    // Her second skill marks this ally, whose own skill then starts by itself once it is full.
    assert!((0..300).any(|_| {
        support::step(&mut b).unwrap();
        has(&b, 2, "tocka:s2:trigger")
    }));
    assert!(b.actors()[2].buffs().iter().any(|buff| buff.source.is_some_and(|i| i >= b.actors().len())));
    b.gain_skill_points(2, 200., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!((0..30).any(|_| {
        support::step(&mut b).unwrap();
        b.actors()[2].active
    }));
}

fn has(b: &Battle, i: usize, key: &str) -> bool {
    b.actors()[i].buffs().iter().any(|buff| buff.key == key)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn tocka_s2_marks_the_newest_ally_whose_skill_then_casts_itself_faster() {
    let pack = support::pack();
    let mut b = field(pack);
    let (tocka, newest) = (0, 2);
    support::step(&mut b).unwrap();
    // the automatic S2 (cost 8, start 0) marks one ally anywhere, the most recently created first; the cast plays
    // the 2.17 s skill clip (no attack, SP held) and the trigger lands by projectile, launched at 0.8 s
    let (mut marked, mut cast_at) = (None, None);
    for tick in 0..30 * 10 {
        support::step(&mut b).unwrap();
        if cast_at.is_none() && b.actors()[tocka].active {
            cast_at = Some(tick);
        }
        marked = (0..3).find(|&j| has(&b, j, "tocka:s2:trigger"));
        if marked.is_some() {
            let delay = (tick - cast_at.unwrap()) as f64 / 30.;
            // two tiles at speed 10
            assert!((delay - (0.8 + 0.2)).abs() < 0.07, "{delay}");
            assert!(b.actors()[tocka].active);
            break;
        }
    }
    assert_eq!(marked, Some(newest));
    assert!(!has(&b, 1, "tocka:s2:trigger"));
    // a second cast (8 SP after the 2.17 s clip) skips the holder and marks the other ally
    for _ in 0..30 * 12 {
        support::step(&mut b).unwrap();
        if has(&b, 1, "tocka:s2:trigger") {
            break;
        }
    }
    assert!(has(&b, 1, "tocka:s2:trigger"));
    while b.actors()[tocka].active {
        support::step(&mut b).unwrap();
    }
    // the holder's skill becomes castable: within the 0.2 s trigger it gets +25 attack speed for 15 s, the mark
    // ends, and its manual skill casts itself at the next 0.2 s tick
    let sp_before = b.actors()[tocka].skill_point_ratio();
    b.gain_skill_points(newest, 200., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    let mut cast_tick = None;
    for tick in 0..30 {
        support::step(&mut b).unwrap();
        if b.actors()[newest].active {
            cast_tick = Some(tick);
            break;
        }
    }
    assert!(has(&b, newest, "tocka:s2:auto_skill"));
    assert!(!has(&b, newest, "tocka:s2:trigger"));
    assert!(cast_tick.is_some_and(|t| t <= 13), "{cast_tick:?}");
    let auto = b.actors()[newest]
        .buffs()
        .iter()
        .find(|f| f.key == "tocka:s2:auto_skill")
        .unwrap();
    assert!((auto.left - 15.).abs() < 0.5, "{}", auto.left);
    assert_eq!(auto.mods()["aspd"], json!(25.0));
    // 冻河's talent fired on the trigger
    assert!(b.actors()[tocka].skill_point_ratio() > sp_before);
}

fn snow_value(b: &Battle, target: usize) -> Option<f64> {
    b.actors()[target]
        .buffs()
        .iter()
        .find(|buff| buff.key == "tocka:snow:1")
        .and_then(|buff| buff.ticker)
        .map(|ticker| ticker.data)
}

/// The snow DoT instances from tocka (unit 0) on `target`: the running one and those waiting behind it.
fn snow_count(b: &Battle, target: usize) -> usize {
    b.actors()[target]
        .buffs()
        .iter()
        .filter(|buff| buff.key.starts_with("tocka:snow:1"))
        .count()
}

/// Arm the next attack and wait until its snow lands on `target`.
fn next_snow(b: &mut Battle, target: usize) -> f64 {
    use simcore_engine::engine::Buff;
    for _ in 0..15 {
        support::step(b).unwrap();
    }
    let before = snow_count(b, target);
    b.actor_mut(0).put(Buff::new("tocka:snow", Value::Null));
    for _ in 0..30 * 6 {
        support::step(b).unwrap();
        if snow_count(b, target) > before {
            return snow_value(b, target).unwrap();
        }
    }
    panic!("no snow landed");
}

// The snow DoT fixes its damage when applied: attack x t2_magic_atk_scale (0.8). A reapplication from the same
// source keeps the larger value, and every tick deals that fixed value.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn tocka_snow_dot_snapshots_attack_and_keeps_the_larger_value() {
    use simcore_engine::engine::Buff;
    let pack = support::pack();
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = json!([
        {"uid": 1, "kind": "chess", "chessId": "chess_char_5_25_a", "row": 10, "col": 7, "dir": "RIGHT",
         "items": [], "skillIndex": 0, "potential": 6}
    ]);
    spec["spawns"] = json!([{"time": 0.1, "enemyKey": "enemy_1007_slime", "count": 1, "interval": 1, "routeIndex": 0}]);
    spec["enemyOverrides"] =
        json!({"enemy_1007_slime": {"stats": {"atk": 0, "maxHp": 1.0e9, "moveSpeed": 1}}});
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(&spec, &data).unwrap();
    let e = loop {
        support::step(&mut b).unwrap();
        if let Some(e) = b.actors().iter().position(|a| a.is_enemy() && a.is_alive()) {
            break e;
        }
    };
    let atk = b.actors()[0].attack();
    let first = next_snow(&mut b, e);
    assert!((first - atk * 0.8).abs() < 1e-6, "{first} vs {atk}");
    // a higher attack later does not change the running dot, a new snow takes the larger value
    b.actor_mut(0)
        .put(Buff::new("test:atk", json!({"atkMul": 2.})));
    assert_eq!(snow_value(&b, e), Some(first));
    let raised = next_snow(&mut b, e);
    assert!((raised - b.actors()[0].attack() * 0.8).abs() < 1e-6);
    assert!(raised > first * 1.9);
    b.actor_mut(0).remove("test:atk");
    let kept = next_snow(&mut b, e);
    assert_eq!(kept, raised);
}
