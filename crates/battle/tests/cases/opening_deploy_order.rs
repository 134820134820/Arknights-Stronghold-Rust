use crate::attack_field::{board_spec, build_board, defender, op, step};
use crate::summon_field::token;
use serde_json::json;
use simcore_engine::engine::Battle;

fn opening_field(kind: &str, left_col: Option<i32>, lead: f64) -> Battle {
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
    let mut b = build_board(spec);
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
fn opening_unite_keeps_fixed_drop_interval() {
    let b = opening_field("unite", Some(3), 1.2);
    let order = opening_order(&b, 6);
    let frames: Vec<_> = order
        .iter()
        .map(|&i| (b.actors()[i].deployed_at() * 30.).round() as i32)
        .collect();
    assert_eq!(frames, [0, 5, 10, 15, 20, 25]);
}
