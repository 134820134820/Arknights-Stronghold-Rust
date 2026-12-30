use crate::attack_field::{board_spec, build_board, defender, op, step};
use crate::summon_field::token;
use crate::support;
use serde_json::json;
use simcore_engine::engine::Battle;

fn opening_spec(kind: &str, left_col: Option<i32>, lead: f64) -> serde_json::Value {
    // Right seat first. On the boss map columns 3 and 17 are tied, with two
    // operators on each. A cannon closer to the outside still lands after its owner.
    let mut upper = defender(3);
    upper["row"] = json!(10);
    let mut spec = board_spec(
        vec![
            op("chess_char_4_05_b", 0, 3),
            upper,
            token("token_10009_weedy_cannon", 2),
        ],
        "enemy_1007_slime",
        10,
        1,
    );
    spec["flags"] = json!({"leadIn":lead,"layerGainsEnabled":false});
    spec["spawns"][0]["time"] = json!(20);
    spec["kind"] = json!(kind);
    spec["rect"]["c1"] = json!(20);
    if let Some(col) = left_col {
        let mut left = spec["players"][0].clone();
        left["units"][0]["col"] = json!(col);
        left["units"][1]["col"] = json!(col);
        left["seat"] = json!(1);
        left["playerId"] = json!("left");
        spec["players"].as_array_mut().unwrap().push(left);
    }
    if kind == "normal" {
        spec["rect"]["c1"] = json!(10);
    } else if kind == "unite" {
        spec["fieldId"] = json!("u");
        spec["players"][0]["colOffset"] = json!(8);
    } else {
        spec["players"][0]["side"] = json!("R");
        spec["fieldId"] = json!("b1");
        spec["round"] = json!(14);
        spec["rect"] = json!({"r0":0,"r1":5,"c0":0,"c1":20});
        spec["waveId"] = json!("act3autochess_h07_10");
        spec["bossId"] = json!("boss_13");
        spec["boss"] = json!({"poolHp":1e9,"poolMax":1e9});
        spec["spawns"] = json!([]);
        spec["routes"] = json!([]);
    }
    spec
}

fn opening_field(kind: &str, left_col: Option<i32>, lead: f64) -> Battle {
    let mut b = build_board(opening_spec(kind, left_col, lead));
    step(&mut b, 32);
    b
}

fn opening_order(b: &Battle, count: usize) -> Vec<usize> {
    let mut order: Vec<_> = (0..count).collect();
    assert!(order.iter().all(|&i| b.actors()[i].deployment() > 0));
    order.sort_by_key(|&i| b.actors()[i].deployment());
    order
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn opening_final_merges_columns_before_tokens() {
    for kind in ["normal", "boss"] {
        let solo = opening_field(kind, None, 3.9);
        assert_eq!(opening_order(&solo, 3), [1, 0, 2]);
    }
    for kind in ["boss", "hidden"] {
        let b = opening_field(kind, Some(3), 3.9);
        assert_eq!(b.actors()[0].tile(), (2, 17));
        assert_eq!(b.actors()[3].tile(), (2, 3));
        assert_eq!(opening_order(&b, 6), [4, 3, 1, 0, 5, 2]);
        // Move the left operators inward. Distance now wins over the column tie-break.
        let b = opening_field(kind, Some(4), 3.9);
        assert_eq!(opening_order(&b, 6), [1, 0, 4, 3, 5, 2]);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn opening_unite_finishes_each_team_including_its_tokens() {
    for lead in [0., 1.2] {
        let b = opening_field("unite", Some(3), lead);
        assert_eq!(opening_order(&b, 6), [1, 0, 2, 4, 3, 5]);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn opening_summons_are_hated_from_when_they_land() {
    for lead in [0., 1.2] {
        let b = opening_field("unite", Some(3), lead);
        let mut order: Vec<_> = (0..6).collect();
        order.sort_by_key(|&i| b.actors()[i].aggro_order());
        assert_eq!(order, opening_order(&b, 6));
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn opening_unite_goes_on_with_the_redeployment_already_waited() {
    let left = |carry: serde_json::Value| {
        let mut spec = opening_spec("unite", None, 0.5);
        spec["players"][0]["units"][1]["carryState"] = carry;
        let mut b = build_board(spec);
        step(&mut b, 32);
        assert!(!b.actors()[1].alive);
        let full = b.actors()[1].unit_content().unwrap().stats.respawn_time;
        (b.actors()[1].redeployment_at() - b.time(), full)
    };
    let (fresh, full) = left(json!({"down":true,"respawnProgress":0.}));
    let (waited, _) = left(json!({"down":true,"respawnProgress":0.75}));
    assert!((fresh - waited - 0.75 * full).abs() < 1e-9, "{fresh} {waited} {full}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn opening_unite_keeps_fixed_drop_interval() {
    let b = opening_field("unite", Some(3), 1.2);
    assert_eq!(drop_frames(&b, 6), [0, 5, 10, 15, 20, 25]);
}

fn drop_frames(b: &Battle, count: usize) -> Vec<i32> {
    opening_order(b, count)
        .iter()
        .map(|&i| (b.actors()[i].deployed_at() / b.dt()).round() as i32)
        .collect()
}

/// Fallen or not, everyone lands in turn; those who fell leave together, one frame after the schedule starts.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn opening_unite_sets_down_the_fallen_too() {
    let mut spec = opening_spec("unite", None, 0.5);
    spec["players"][0]["units"][1]["carryState"] = json!({"down":true});
    spec["players"][0]["units"][0]["carryState"] = json!({"hpPct":0.5});
    let mut b = build_board(spec);
    assert_eq!((b.lead_in() / b.dt()).round(), 30.);
    step(&mut b, 30);
    assert_eq!(drop_frames(&b, 3), [0, 5, 10]);
    assert!(b.actors()[1].alive && b.actors()[0].hp_ratio() == 1.);
    step(&mut b, 2);
    assert!(!b.actors()[1].alive);
    assert_eq!(b.actors()[0].hp_ratio(), 0.5);
}

/// Until they leave, those who fell are deployed like everyone else: talents, skills and deployment effects run.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn opening_unite_deploys_the_fallen_in_full() {
    for id in ["chess_char_5_11_a", "chess_char_4_05_b", "chess_char_2_12_b"] {
        let field = |down: bool| {
            let mut spec = opening_spec("unite", Some(3), 0.5);
            spec["players"][0]["units"][1]["chessId"] = json!(id);
            spec["players"][0]["units"][1]["carryState"] = json!({"down":down});
            simcore::engine::Battle::prepare(&spec, support::pack()).and_then(|b| b.build()).unwrap()
        };
        let (mut fallen, mut standing) = (field(true), field(false));
        for _ in 0..45 {
            fallen.step().unwrap();
            standing.step().unwrap();
            let same = fallen.units() == standing.units();
            assert!(same, "{id} tick {}", fallen.tick());
        }
        for _ in 0..2 {
            fallen.step().unwrap();
        }
        assert_ne!(fallen.units(), standing.units(), "{id}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn opening_unite_schedule_waits_for_the_last_drop() {
    // Six pieces of five frames each, then the cost, then fifteen frames.
    let b = opening_field("unite", Some(3), 0.5);
    assert_eq!((b.lead_in() / b.dt()).round(), 45.);
    let b = opening_field("unite", None, 0.5);
    assert_eq!((b.lead_in() / b.dt()).round(), 30.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn opening_queue_longer_than_its_window_goes_on_landing() {
    // One frame of window for three pieces: they still land a frame apart.
    let b = opening_field("normal", None, 0.5 + 2. / 30.);
    assert_eq!(drop_frames(&b, 3), [0, 1, 2]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn unite_starts_with_the_carried_skill_points() {
    for sp in [0., 3.5] {
        let mut spec = opening_spec("unite", None, 0.5);
        spec["players"][0]["units"] = json!([op("chess_char_4_07_a", 2, 3)]);
        spec["players"][0]["units"][0]["carryState"] = json!({"sp":sp});
        let mut b = build_board(spec);
        step(&mut b, 15);
        let mut lock = simcore_engine::engine::Buff::new("test:pause", json!({}));
        lock.flags = json!({"noSp":true});
        b.actor_mut(0).put(lock);
        step(&mut b, 17);
        assert_eq!(b.actors()[0].skill_points(), sp);
    }
}
