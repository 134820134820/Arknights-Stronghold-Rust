use crate::attack_field::{board_spec, build_board, exit, field, op, step};
use crate::summon_field::token;
use crate::support;
use serde_json::{Value, json};
use simcore_engine::engine::{SpGainOptions, SpSource};

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn manifold_prefers_same_column_over_adjacent_attacker() {
    fn hp(yak: bool, estelle: Option<i32>) -> f64 {
        let mut units = vec![
            op("chess_char_6_19_b", 0, 2),
            token("token_10030_mlyss_wtrman", 3),
        ];
        if yak {
            let mut y = op("chess_char_1_06_b", 0, 3);
            y["row"] = json!(11);
            units.push(y);
        }
        if let Some(col) = estelle {
            units.push(op("chess_char_1_02_b", 0, col));
        }
        let mut b = field(units, 11, 1);
        step(&mut b, 50);
        b.actors()[1].max_hp()
    }
    let tank = hp(true, None);
    assert_ne!(tank, hp(false, Some(4)));
    for col in [4, 5] {
        assert_eq!(hp(true, Some(col)), tank);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn manifold_ranks_in_arena_coordinates() {
    fn hp(boss: bool, right: bool, p: bool, q: bool) -> f64 {
        let mut spec = serde_json::from_str::<Value>(include_str!("../fixtures/crate.json"))
            .unwrap()["spec"]
            .take();
        let mut units = vec![
            op("chess_char_6_19_b", 0, 3),
            token("token_10030_mlyss_wtrman", 4),
        ];
        units[1]["row"] = json!(10);
        if p {
            units.push(op("chess_char_1_06_b", 0, 4));
        }
        if q {
            let mut guard = op("chess_char_1_02_b", 0, 5);
            guard["row"] = json!(12);
            units.push(guard);
        }
        for (i, unit) in units.iter_mut().enumerate() {
            unit["uid"] = json!(i + 1);
        }
        spec["players"][0]["units"] = json!(units);
        if boss {
            spec["kind"] = json!("boss");
            if right {
                spec["players"][0]["side"] = json!("R");
            }
            spec["fieldId"] = json!("b1");
            spec["round"] = json!(14);
            spec["rect"] = json!({"r0":0,"r1":5,"c0":0,"c1":20});
            spec["waveId"] = json!("act3autochess_h07_10");
            spec["bossId"] = json!("boss_13");
            spec["boss"] = json!({"poolHp":1e9,"poolMax":1e9});
            spec["spawns"] = json!([]);
            spec["routes"] = json!([]);
        }
        let pack = support::pack();
        let mut data = pack.resolve(&spec).unwrap();
        data["effect"] = pack.effects().clone();
        let mut b = support::build(&spec, &data).unwrap();
        step(&mut b, 66);
        assert_eq!(
            b.actors()[1].tile(),
            if right {
                (3, 16)
            } else if boss {
                (3, 4)
            } else {
                (10, 4)
            }
        );
        b.actors()[1].max_hp()
    }
    for (boss, right) in [(true, false), (true, true), (false, false)] {
        let p = hp(boss, right, true, false);
        let q = hp(boss, right, false, true);
        assert_ne!(p, q);
        // Normal field ties at 38. Left final scores 53 vs 38. On the right Q wraps.
        assert_eq!(
            hp(boss, right, true, true),
            if boss && !right { q } else { p },
            "boss {boss}"
        );
    }
}

fn manifold_spec() -> Value {
    let mut tank = op("chess_char_1_06_b", 0, 3);
    tank["row"] = json!(11);
    board_spec(
        vec![
            op("chess_char_6_19_b", 0, 2),
            token("token_10030_mlyss_wtrman", 3),
            tank,
            op("chess_char_1_02_b", 0, 4),
        ],
        "enemy_1007_slime",
        11,
        1,
    )
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn manifold_copies_a_fallen_card_before_first_transform() {
    for dead in [3, 2] {
        let mut b = build_board(manifold_spec());
        step(&mut b, 1);
        assert_ne!(b.actors()[1].max_hp(), 3404.);
        exit(&mut b, dead, true);
        step(&mut b, 50);
        assert_eq!(b.actors()[1].max_hp(), 3404.);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn manifold_remembers_a_card_only_at_the_same_tile() {
    for same in [false, true] {
        let mut spec = manifold_spec();
        // Two columns right, clear of the map's rocks at (10, 3) and (10, 4).
        for unit in spec["players"][0]["units"].as_array_mut().unwrap() {
            unit["col"] = json!(unit["col"].as_i64().unwrap() + 2);
        }
        spec["players"][0]["units"][2]["row"] = json!(10);
        // Bring an Estelle in place of the original copy source.
        spec["players"][0]["bench"] = json!([
            {"uid":90,"kind":"chess","chessId":"chess_char_1_02_b","items":[],"idx":0,"bonds":["test"]}
        ]);
        let pack = support::pack();
        let mut data = pack.resolve(&spec).unwrap();
        data["effect"] = pack.effects().clone();
        let mut b = support::build(&spec, &data).unwrap();
        step(&mut b, 50);
        assert_eq!(b.actors()[1].max_hp(), 3404.);
        exit(&mut b, 1, true);
        b.mark_bench_switch(2, &["test".into()]);
        exit(&mut b, 2, true);
        assert!(b.actors().iter().any(|a| a.alive && *a.uid() == json!(90)));
        assert!(b.redeploy_token_at(1, if same { (9, 5) } else { (12, 5) }));
        b.gain_skill_points(1, 1000., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        step(&mut b, 50);
        assert_eq!(
            b.actors()[1].max_hp(),
            if same { 3404. } else { 2589. },
            "same {same}"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn manifold_ranks_its_summoner_like_other_operator_cards() {
    for same_column in [false, true] {
        let mut owner = op("chess_char_6_19_b", 0, if same_column { 3 } else { 2 });
        owner["row"] = json!(10);
        let mut b = field(
            vec![
                owner,
                token("token_10030_mlyss_wtrman", 3),
                op("chess_char_1_02_b", 0, 4),
            ],
            11,
            1,
        );
        step(&mut b, 50);
        let hp = b.actors()[0].max_hp();
        assert_ne!(hp, b.actors()[2].max_hp());
        assert_eq!(
            b.actors()[1].max_hp(),
            if same_column {
                hp
            } else {
                b.actors()[2].max_hp()
            }
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn manifold_ignores_undeployed_cards() {
    let mut spec = manifold_spec();
    let player = &mut spec["players"][0];
    let mut reserve = player["units"].as_array_mut().unwrap().remove(2);
    reserve["commandReserveFor"] = json!(4);
    player["commandReserves"] = json!([reserve]);
    let mut b = build_board(spec);
    step(&mut b, 50);
    assert_eq!(b.actors()[1].max_hp(), 2589.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn manifold_ties_follow_board_order() {
    for reverse in [false, true] {
        let mut spec = manifold_spec();
        let units = &mut spec["players"][0]["units"];
        units[1]["row"] = json!(10);
        units[2]["row"] = json!(9);
        units[3]["row"] = json!(12);
        if reverse {
            units.as_array_mut().unwrap().swap(2, 3);
        }
        let mut b = build_board(spec);
        step(&mut b, 50);
        assert_eq!(b.actors()[1].max_hp(), 3404.);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn manifold_cache_is_local_to_the_player() {
    let mut spec = manifold_spec();
    spec["kind"] = json!("unite");
    spec["fieldId"] = json!("u");
    spec["rect"]["c1"] = json!(20);
    spec["flags"]["layerGainsEnabled"] = json!(false);
    let mut helper = spec["players"][0].clone();
    helper["seat"] = json!(1);
    helper["playerId"] = json!("helper");
    helper["colOffset"] = json!(8);
    helper["units"].as_array_mut().unwrap().remove(2);
    for u in helper["units"].as_array_mut().unwrap() {
        u["uid"] = json!(u["uid"].as_i64().unwrap() + 10);
    }
    helper["units"][1]["ownerUid"] = json!(11);
    spec["players"].as_array_mut().unwrap().push(helper);
    let mut b = build_board(spec);
    step(&mut b, 50);
    assert_eq!(b.actors()[1].max_hp(), 3404.);
    let tile = b.actors()[1].tile();
    exit(&mut b, 1, true);
    exit(&mut b, 5, true);
    assert!(b.redeploy_token_at(5, tile));
    b.gain_skill_points(5, 1000., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    step(&mut b, 50);
    assert_eq!(b.actors()[5].max_hp(), b.actors()[4].max_hp());
}
