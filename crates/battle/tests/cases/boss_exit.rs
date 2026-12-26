use crate::support;

use serde_json::{Value, json};
use simcore::pack::Pack;
use simcore_engine::engine::{Battle, DamageEvent};
use simcore_model::combat::DamageType;

fn field(key: &str, hidden: bool) -> Value {
    json!({
        "version":"act3autochess@V3_1_1", "stageId":"act3autochess_m01", "seed":267030,
        "kind":if hidden {"hidden"} else {"boss"}, "round":if hidden {15} else {14},
        "rect":{"r0":0,"r1":5,"c0":0,"c1":20},
        "boss":{"poolMax":996000,"poolHp":996000},
        "players":[{"playerId":"ai_0","seat":0,"side":"L","units":[]}],
        "spawns":[{"enemyKey":key,"tag":"boss","routeIndex":0,"time":0,"count":1}],
        "routes":[{"motion":"WALK","start":[3,10],"end":[3,10],"steps":[{"t":"wait","s":999}]}]
    })
}

fn build(pack: &Pack, spec: &Value) -> Battle {
    let mut data = pack.resolve(spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(spec, &data).unwrap();
    b.enable_match_events();
    b
}

fn leaks(b: &mut Battle) -> usize {
    b.take_match_events().iter().filter(|e| e[0] == "enemyLeak").count()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn stationary_leaders_wait_at_the_exit_and_take_damage() {
    let pack = support::pack();
    for (key, hidden) in [
        ("enemy_9029_acfnc", false),
        ("enemy_9035_acspider", false),
        ("enemy_9029_acfnc_2", true),
        ("enemy_9035_acspider_2", true),
    ] {
        let mut spec = field(key, hidden);
        let spawn_tick = if hidden { 120 } else { 117 };
        spec["flags"] = json!({"leadIn":spawn_tick as f64 / 30.0});
        spec["players"][0]["units"] = json!([{
            "uid":1,"kind":"chess","chessId":"chess_char_3_16_a","row":3,"col":8,
            "dir":"RIGHT","items":[],"skillIndex":1,"potential":6,"cultivate":3
        }]);
        let mut b = build(pack, &spec);
        for _ in 0..=spawn_tick {
            support::step(&mut b).unwrap();
        }
        let boss = b.actors().iter().position(|a| a.is_boss()).unwrap();
        assert!(b.actors()[boss].is_alive(), "{key} leaked on spawn");
        let wait = b.actors()[boss].route_wait_remaining().unwrap();
        for _ in 0..180 {
            support::step(&mut b).unwrap();
        }
        let a = &b.actors()[boss];
        assert!(
            a.is_alive() && a.route_wait_remaining().unwrap() < wait,
            "{key}"
        );
        assert_eq!(a.tile(), (3, 10));
        assert!(a.hp_ratio() < 1., "{key} took no damage");
        assert!(!b.take_match_events().iter().any(|e| e[0] == "enemyLeak"));
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn only_the_leader_is_protected_and_an_escaped_enemy_comes_back_new() {
    let pack = support::pack();
    let mut spec = field("enemy_9035_acspider", false);
    spec["waveId"] = json!("act3autochess_h07_09_s");
    // A mob shares the leader's wait and a part reaches its final leg.
    spec["routes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"start":[2,2],"end":[2,2]}));
    spec["spawns"].as_array_mut().unwrap().extend([
        json!({"enemyKey":"enemy_1007_slime","time":0,"count":1,"routeIndex":0}),
        json!({"enemyKey":"enemy_1007_slime","time":0,"count":1,"routeIndex":1,"tag":"part"}),
    ]);
    let mut b = build(pack, &spec);
    // Three simultaneous actions, a frame apart.
    for _ in 0..3 {
        support::step(&mut b).unwrap();
    }
    assert!(b.actors().iter().any(|a| a.is_boss() && a.is_alive()));
    // The first exit costs no life, whichever tile it is: the enemy comes back at once on `boss_escaped_walk`, at full
    // health.
    assert_eq!(leaks(&mut b), 0);
    let back = b.actors().iter().filter(|a| a.key() == "enemy_1007_slime" && a.is_alive() && a.tile() == (5, 10));
    assert_eq!(back.count(), 2);
    let first = b
        .spawn_boss_enemy(
            json!({
                "enemyKey":"enemy_1007_slime","route":{"start":[1,3],"end":[1,3]}
            }),
            None,
        )
        .unwrap();
    b.lose_hp(first, 100., None, &[]);
    support::step(&mut b).unwrap();
    assert!(!b.actors()[first].is_alive());
    let second = b.actors().len() - 1;
    let mob = &b.actors()[second];
    assert!(mob.is_alive() && mob.key() == "enemy_1007_slime" && !mob.is_hidden());
    assert_eq!((mob.tile(), mob.hp_ratio()), ((5, 10), 1.));
    assert_eq!(leaks(&mut b), 0);
    // The second exit does.
    for i in 0..b.actors().len() {
        if b.actors()[i].is_alive() && !b.actors()[i].is_boss() {
            b.actor_mut(i).set_position((2., 2.));
        }
    }
    for _ in 0..600 {
        support::step(&mut b).unwrap();
    }
    assert!(!b.actors()[second].is_alive());
    assert_eq!(b.actors().iter().filter(|a| a.key() == "enemy_1007_slime" && a.is_alive()).count(), 0);
    assert_eq!(leaks(&mut b), 3);
}

// The cannon of map 10 shoots a passer-by over the wall, onto a way to the goal at (2, 2).
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_enemy_the_cannon_shoots_comes_back_from_its_first_exit_too() {
    let mut spec = field("enemy_9035_acspider", false);
    spec["stageId"] = json!("act3autochess_m10");
    spec["modeId"] = json!("mode_single_20");
    spec["waveId"] = json!("act3autochess_h07_09_s");
    spec["routes"].as_array_mut().unwrap().push(json!({"motion":"WALK","start":[5,8],"end":[1,3],
        "steps":[{"t":"move","p":[5,6]},{"t":"wait","s":60},{"t":"move","p":[1,3]}]}));
    let slime = json!({"enemyKey":"enemy_1007_slime","routeIndex":1,"time":0,"count":1});
    spec["spawns"].as_array_mut().unwrap().push(slime);
    let mut b = build(support::pack(), &spec);
    let mut shot = false;
    let mut back = None;
    while back.is_none() {
        support::step(&mut b).unwrap();
        assert!(b.time() < 60.);
        let slimes: Vec<_> = b.actors().iter().filter(|a| a.key() == "enemy_1007_slime").collect();
        shot |= slimes.iter().any(|a| a.tile() == (2, 6));
        back = slimes.get(1).map(|a| (a.is_alive(), a.tile()));
    }
    assert!(shot);
    assert_eq!((back, leaks(&mut b)), (Some((true, (5, 10))), 0));
}

// The tutorial level has no way back: an enemy at its first exit takes no life and is gone, summoned or not.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn nobody_comes_back_in_the_training_battle() {
    let mut spec = field("enemy_9033_acdeer", false);
    spec["modeId"] = json!("mode_training_2");
    spec["waveId"] = json!("act1autochess_tr04");
    spec["routes"].as_array_mut().unwrap().push(json!({"start":[2,2],"end":[2,2]}));
    let slime = json!({"enemyKey":"enemy_1007_slime","routeIndex":1,"time":0,"count":1});
    spec["spawns"].as_array_mut().unwrap().push(slime);
    let mut b = build(support::pack(), &spec);
    support::step(&mut b).unwrap();
    let summoned = json!({"enemyKey":"enemy_1007_slime","route":{"start":[1,3],"end":[1,3]}});
    b.spawn_boss_enemy(summoned, None).unwrap();
    for _ in 0..90 {
        support::step(&mut b).unwrap();
    }
    let enemies: Vec<_> = b.actors().iter().filter(|a| a.is_enemy()).map(|a| (a.is_boss(), a.is_alive())).collect();
    assert_eq!(enemies, [(true, true), (false, false), (false, false)]);
    assert_eq!(leaks(&mut b), 0);
}

// The enemy comes back in the form it first entered with: the gargoyle on the ground, the bounty
// hunter with its shot.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_escaped_enemy_comes_back_in_the_form_it_first_had() {
    let pack = support::pack();
    for key in ["enemy_1172_dugago", "enemy_1219_mtrbty"] {
        let mut spec = field("enemy_9035_acspider", false);
        spec["waveId"] = json!("act3autochess_h07_09_s");
        let late = json!({"enemyKey":key,"time":900,"count":1,"routeIndex":0});
        spec["spawns"].as_array_mut().unwrap().push(late);
        let mut b = build(pack, &spec);
        support::step(&mut b).unwrap();
        let first = b
            .spawn_boss_enemy(json!({"enemyKey":key,"route":{"start":[1,3],"end":[1,3]}}), None)
            .unwrap();
        let form = |b: &Battle, i: usize| {
            let def = b.actors()[i].enemy_definition().unwrap();
            (def.flying, def.melee, def.dmg_type)
        };
        let entered = form(&b, first);
        assert!(!entered.0);
        let a = b.actor_mut(first);
        a.start_enemy_flight();
        a.set_enemy_attack_form(DamageType::True, !entered.1);
        let before = b.actors().len();
        for _ in 0..3 {
            support::step(&mut b).unwrap();
        }
        assert!(!b.actors()[first].is_alive(), "{key}");
        let second = (before..b.actors().len()).find(|&i| b.actors()[i].key() == key).unwrap();
        assert_eq!(form(&b, second), entered, "{key}");
        assert_eq!(b.actors()[second].tile(), (5, 10), "{key} walks in");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn leader_patrol_loops_and_a_finite_route_cannot_leak() {
    let pack = support::pack();
    for patrol in [false, true] {
        let mut spec = field("enemy_9017_achunt", false);
        spec["routes"][0] = json!({
            "start":[3,10],"end":[3,10],
            "steps":[{"t":if patrol {"patrol"} else {"move"},"p":[3,9]},
                     {"t":"move","p":[3,10]}]
        });
        let mut b = build(pack, &spec);
        let mut visits = 0;
        let mut last_col = 10;
        for _ in 0..900 {
            support::step(&mut b).unwrap();
            let a = b.actors().iter().find(|a| a.is_boss()).unwrap();
            assert!(a.is_alive());
            let col = a.tile().1;
            if last_col != col && col == 9 {
                visits += 1;
            }
            last_col = col;
        }
        if patrol {
            assert!(visits >= 2, "patrol stopped after {visits} visits");
        } else {
            assert_eq!(visits, 1);
            assert_eq!(last_col, 10);
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn each_leader_hit_rounds_up_before_it_reaches_the_shared_pool() {
    let mut b = build(support::pack(), &field("enemy_9035_acspider", false));
    support::step(&mut b).unwrap();
    let boss = b.actors().iter().position(|a| a.is_boss()).unwrap();
    let before = b.actors()[boss].hp();
    for amount in [10.25, 10.25, 299_999.5] {
        b.lose_hp(boss, amount, None, &[]);
    }
    assert_eq!(before - b.actors()[boss].hp(), 22.);
    let hits: Vec<_> = b
        .take_match_events()
        .into_iter()
        .filter(|e| e[0] == "hit")
        .map(|e| e[1].as_f64().unwrap())
        .collect();
    assert_eq!(hits, [11., 11.]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn leader_escorts_yield_one_frame_per_spawn() {
    for hidden in [false, true] {
        let mut spec = field("enemy_9035_acspider", hidden);
        spec["spawns"].as_array_mut().unwrap().push(json!({
            "enemyKey":"enemy_1007_slime","time":0,"count":3,"interval":0,"routeIndex":0
        }));
        let mut b = build(support::pack(), &spec);
        for expected in [0, 1, 2, 3, 3] {
            support::step(&mut b).unwrap();
            let escorts = b
                .actors()
                .iter()
                .filter(|a| a.key() == "enemy_1007_slime")
                .count();
            assert_eq!(escorts, expected);
        }
    }
}

// This operator gains 2 Siracusa layers per kill. Those of the leader's own death come too late.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_blow_that_ends_a_leader_battle_adds_no_layers() {
    let mut spec = field("enemy_9029_acfnc", false);
    spec["flags"] = json!({"dpInit":100,"dpMax":100,"leadIn":0,"layerGainsEnabled":true});
    // The mob waits short of the exit.
    spec["routes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"motion":"WALK","start":[3,14],"end":[3,10],"steps":[{"t":"wait","s":999}]}));
    spec["spawns"]
        .as_array_mut()
        .unwrap()
        .push(json!({"enemyKey":"enemy_1007_slime","routeIndex":1,"time":0,"count":1}));
    spec["players"][0]["units"] = json!([{
        "uid":1,"kind":"chess","chessId":"chess_char_6_06_a","row":3,"col":2,"dir":"LEFT","items":[]
    }]);
    spec["players"][0]["bonds"] =
        json!({"siracusaShip":{"active":true,"tier":1,"count":2,"layers":0}});
    let mut b = build(support::pack(), &spec);
    while b.time() < 1. || !b.actors()[0].is_alive() {
        support::step(&mut b).unwrap();
    }
    let mut layers = vec![];
    for boss in [false, true] {
        let target = b
            .actors()
            .iter()
            .position(|a| a.is_enemy() && a.is_boss() == boss)
            .unwrap();
        // Nothing can be hurt during its entrance, and a leader rejects single hits of 300000.
        while b.actors()[target].is_alive() {
            support::step(&mut b).unwrap();
            assert!(b.time() < 20.);
            let mut hit = DamageEvent::new(Some(0), DamageType::True, 2e5);
            hit.no_sp = true;
            b.deal_damage(target, hit);
        }
        layers.push(b.field_effects(0).layers.live("siracusaShip"));
    }
    assert_eq!(layers, [2., 2.]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_flyer_reaches_the_points_of_its_route_outside_the_field_and_a_walker_stays_inside() {
    let pack = support::pack();
    let mut spec = field("enemy_9035_acspider", false);
    // The way of the drones a pair's helm calls: along the row below the field, then back up into it.
    let below = |motion: &str| json!({"motion":motion,"start":[6,10],"end":[5,15],"checkpoints":[[6,17],[5,17]]});
    spec["routes"].as_array_mut().unwrap().extend([below("FLY"), below("WALK")]);
    spec["spawns"].as_array_mut().unwrap().extend([
        json!({"enemyKey":"enemy_1005_yokai","time":0,"count":1,"routeIndex":1}),
        json!({"enemyKey":"enemy_1007_slime","time":0,"count":1,"routeIndex":2}),
    ]);
    let mut b = build(pack, &spec);
    let (mut turned, mut left) = (false, false);
    for _ in 0..60 * 30 {
        support::step(&mut b).unwrap();
        for a in b.actors().iter().filter(|a| a.is_alive()) {
            let (x, y) = a.position();
            match a.key() {
                "enemy_1005_yokai" => {
                    assert!(turned || y == 6., "flew at {x}, {y}");
                    turned |= x > 16.9;
                }
                "enemy_1007_slime" => assert!(y < 5.5, "walked out to {x}, {y}"),
                _ => {}
            }
        }
        left |= turned && b.actors().iter().all(|a| a.key() != "enemy_1005_yokai" || !a.is_alive());
    }
    assert!(turned && left);
}
