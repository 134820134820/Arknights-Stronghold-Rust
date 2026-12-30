use crate::support;

use serde_json::{Value, json};
use simcore::pack::Pack;
use simcore_engine::engine::Battle;

fn lower_gate(stage: &str, units: Value) -> Value {
    let spec = &mut crate::base_spec();
    spec["stageId"] = json!(stage);
    spec["players"][0]["units"] = units;
    spec["routes"] =
        json!([{"motion": "WALK", "start": [9, 10], "end": [9, 2], "checkpoints": []}]);
    spec["spawns"] = json!([{
        "time": 1, "enemyKey": "enemy_1007_slime", "count": 1, "interval": 1, "routeIndex": 0
    }]);
    spec["enemyOverrides"] = json!({"enemy_1007_slime": {"stats": {
        "atk": 0, "maxHp": 50000, "def": 500, "res": 0, "moveSpeed": 1
    }}});
    spec.clone()
}

fn build(pack: &Pack, spec: &Value) -> Battle {
    let mut data = pack.resolve(spec).unwrap();
    data["effect"] = pack.effects().clone();
    support::build(spec, &data).unwrap()
}

fn slime(battle: &Battle) -> Option<usize> {
    battle
        .actors()
        .iter()
        .position(|a| a.is_enemy() && a.is_alive())
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn contact_radius_and_the_first_search_choose_the_blocker() {
    // Deliberately put the right-hand operator first in the roster.
    let units = json!([
        {"uid":1, "kind":"chess", "chessId":"chess_char_1_09_a", "row":10, "col":6, "dir":"UP", "items":[]},
        {"uid":2, "kind":"chess", "chessId":"chess_char_1_09_a", "row":10, "col":5, "dir":"UP", "items":[]}
    ]);
    let mut battle = build(support::pack(), &lower_gate("act3autochess_m04", units));
    for _ in 0..40 {
        support::step(&mut battle).unwrap();
    }
    let enemy = slime(&battle).unwrap();
    assert_eq!(battle.actors()[0].tile(), (10, 6));
    assert_eq!(battle.actors()[1].tile(), (10, 5));
    battle.reposition_enemy(enemy, (6.71, 10.));
    battle.search_blockees(0);
    assert_eq!(battle.actors()[enemy].blocker(), None);
    battle.reposition_enemy(enemy, (5.5, 10.));
    battle.search_blockees(1);
    battle.search_blockees(0);
    assert_eq!(battle.actors()[enemy].blocker(), Some(1));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lower_gate_enemy_meets_the_corner_operator() {
    let pack = support::pack();
    let unit = json!([{
        "uid": 1, "kind": "chess", "chessId": "chess_char_1_09_a", "row": 9, "col": 8, "dir": "UP", "items": []
    }]);
    let mut battle = build(pack, &lower_gate("act3autochess_m04", unit));
    let blocker = battle.actors().iter().position(|a| !a.is_enemy()).unwrap();
    let mut blocked = None;
    for _ in 0..30 * 20 {
        support::step(&mut battle).unwrap();
        if let Some(i) = slime(&battle)
            && battle.actors()[i].blocker().is_some()
        {
            blocked = Some(i);
            break;
        }
    }
    let i = blocked.expect("the enemy walked past the operator on (9,8) unblocked");
    let a = &battle.actors()[i];
    assert_eq!(a.blocker(), Some(blocker));
    // Blocked inside (10,8), above the operator.
    assert_eq!(a.tile(), (10, 8), "blocked at ({}, {})", a.y, a.x);
    assert!((a.x - 8.).hypot(a.y - 9.) < 0.5f64.sqrt());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lower_gate_enemy_cuts_through_the_floor_tile() {
    let pack = support::pack();
    let mut battle = build(pack, &lower_gate("act3autochess_m04", json!([])));
    let mut tiles = vec![];
    for _ in 0..30 * 40 {
        support::step(&mut battle).unwrap();
        let Some(i) = slime(&battle) else {
            if tiles.is_empty() { continue } else { break }
        };
        let a = &battle.actors()[i];
        if tiles.last() != Some(&a.tile()) {
            tiles.push(a.tile());
        }
        // Never back on row 9 between the gate and the end's column turn.
        assert!(
            !(a.tile().0 == 9 && (5..=8).contains(&a.tile().1)),
            "walked through {:?}",
            a.tile()
        );
    }
    assert!(
        tiles.starts_with(&[(9, 10), (9, 9), (10, 9), (10, 8)]),
        "{tiles:?}"
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn steering_acceleration_depends_on_the_level_for_walkers_and_flyers_alike() {
    let pack = support::pack();
    let mut spec = lower_gate("act3autochess_m04", json!([]));
    spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["moveSpeed"] = json!(12);
    for (enabled, flying, expected) in [
        (true, false, 10. / 30. / 30.),
        (false, false, 100. / 30. / 30.),
        (true, true, 10. / 30. / 30.),
        (false, true, 100. / 30. / 30.),
    ] {
        let mut data = pack.resolve(&spec).unwrap();
        assert_eq!(data["steeringEnabled"], true);
        data["steeringEnabled"] = json!(enabled);
        data["effect"] = pack.effects().clone();
        if flying {
            data["wave"]["enemy_1007_slime"]["motion"] = json!("FLY");
        }
        let mut battle = support::build(&spec, &data).unwrap();
        let mut first_delta = None;
        for _ in 0..120 {
            support::step(&mut battle).unwrap();
            if let Some(i) = slime(&battle) {
                assert_eq!(battle.actors()[i].is_flying(), flying);
                let (x, y) = battle.actors()[i].position();
                let distance = (x - 10.).hypot(y - 9.);
                if distance > 0. {
                    first_delta = Some(distance);
                    break;
                }
            }
        }
        let delta = first_delta.expect("the enemy took its first step");
        assert!(
            (delta - expected).abs() < 1e-9,
            "enabled={enabled} flying={flying} distance={delta}"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ground_checkpoint_completion_uses_its_own_offset() {
    let pack = support::pack();
    let mut spec = lower_gate("act3autochess_m04", json!([]));
    spec["routes"][0]["end"] = json!([9, 9]);
    spec["routes"][0]["endOffset"] = json!({"x":0.25,"y":0.1});
    let mut battle = build(pack, &spec);
    let mut position = None;
    for _ in 0..300 {
        support::step(&mut battle).unwrap();
        if let Some(actor) = battle.actors().iter().find(|a| a.is_enemy()) {
            if !actor.is_alive() {
                position = Some(actor.position());
                break;
            }
        }
    }
    let (x, y) = position.expect("ground enemy reached the offset endpoint");
    assert!((x - 9.25).hypot(y - 9.1) <= 0.05, "ended at ({x}, {y})");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn clearing_a_walkers_route_replans_without_a_tile_change() {
    let pack = support::pack();
    let mut battle = build(pack, &lower_gate("act3autochess_m04", json!([])));
    let i = loop {
        support::step(&mut battle).unwrap();
        if let Some(i) = slime(&battle) {
            let actor = &battle.actors()[i];
            if actor.tile() == (9, 10) && actor.x < 9.9 {
                break i;
            }
        }
        assert!(battle.time() < 5., "walker did not start moving");
    };
    battle.actor_mut(i).clear_route();
    for _ in 0..60 {
        support::step(&mut battle).unwrap();
    }
    assert_ne!(
        battle.actors()[i].tile(),
        (9, 10),
        "clearing a path stranded the walker"
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn invalid_checkpoint_can_be_skipped_but_the_final_gate_is_separate() {
    let pack = support::pack();
    for required in [false, true] {
        let mut spec = lower_gate("act3autochess_m04", json!([]));
        spec["routes"][0]["checkpoints"] = json!([{
            "type":"MOVE", "pos":[100, 100], "alwaysCheckCurrentPoint":required
        }]);
        spec["routes"][0]["end"] = json!([9, 9]);
        let mut battle = build(pack, &spec);
        for _ in 0..210 {
            support::step(&mut battle).unwrap();
        }
        assert_eq!(slime(&battle).is_some(), required);
    }

    for visit_all in [false, true] {
        let mut spec = lower_gate("act3autochess_m04", json!([]));
        spec["routes"][0]["end"] = json!([9, 10]);
        spec["routes"][0]["visitEveryCheckPoint"] = json!(visit_all);
        spec["routes"][0]["cursorOffset"] = json!({"x":0.05});
        spec["routes"][0]["checkpoints"] = json!([{
            "type":"MOVE", "pos":[9, 9], "reachOffset":{"x":0.2}, "reachDistance":0.1
        }]);
        let mut data = pack.resolve(&spec).unwrap();
        data["effect"] = pack.effects().clone();
        data["wave"]["enemy_1007_slime"]["motion"] = json!("FLY");
        let mut battle = support::build(&spec, &data).unwrap();
        let mut min_x: f64 = 10.;
        for _ in 0..180 {
            support::step(&mut battle).unwrap();
            if let Some(i) = slime(&battle) {
                min_x = min_x.min(battle.actors()[i].x);
            }
        }
        if visit_all {
            assert!((9.14..=9.26).contains(&min_x), "{min_x}");
        } else {
            assert_eq!(min_x, 10.);
        }
        assert!(slime(&battle).is_none());
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn empty_checkpoint_route_keeps_the_selected_ground_node_until_close() {
    // Both routes cross the same corner. With an explicit move checkpoint, even the exit itself, the enemy
    // need not visit every path node closely.
    for (checkpoints, stable) in [(json!([]), true), (json!([[9, 2]]), false)] {
        let mut spec = lower_gate("act3autochess_m02", json!([]));
        spec["routes"][0]["checkpoints"] = checkpoints;
        let mut battle = build(support::pack(), &spec);
        for _ in 0..40 {
            support::step(&mut battle).unwrap();
        }
        let i = slime(&battle).unwrap();
        assert_corner(&mut battle, i, stable);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn child_and_passenger_keep_the_hosts_checkpoint_rule_after_its_last_move() {
    for passenger in [false, true] {
        for (checkpoints, stable) in [(json!([]), true), (json!([[9, 9]]), false)] {
            let mut spec = lower_gate("act3autochess_m02", json!([]));
            spec["routes"][0]["checkpoints"] = checkpoints;
            spec["spawns"][0]["enemyKey"] = json!("enemy_1222_dpvt");
            let mut battle = build(support::pack(), &spec);
            let host = loop {
                support::step(&mut battle).unwrap();
                if let Some(i) = slime(&battle)
                    && battle.actors()[i].y > 9.6
                {
                    break i;
                }
                assert!(battle.time() < 15.);
            };
            let (x, y) = battle.actors()[host].position();
            let child = battle
                .spawn_child_at(host, x, y, battle.walking_child())
                .unwrap();
            if passenger {
                assert!(battle.carry_enemy(host, child));
                battle.unload_enemy(child, (x, y), host);
            }
            assert_corner(&mut battle, child, stable);
        }
    }
}

fn assert_corner(battle: &mut Battle, i: usize, stable: bool) {
    for _ in 0..400 {
        support::step(battle).unwrap();
        let a = &battle.actors()[i];
        if a.x < 8.8 {
            assert_eq!(a.y > 10.75, stable, "turned at ({}, {})", a.x, a.y);
            return;
        }
    }
    panic!("enemy never turned");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn short_push_inside_the_selected_tile_keeps_the_corner_target() {
    let unit = json!([{
        "uid":1, "kind":"chess", "chessId":"chess_char_1_09_a", "row":9, "col":3, "dir":"UP", "items":[]
    }]);
    let mut battle = build(support::pack(), &lower_gate("act3autochess_m02", unit));
    let i = loop {
        support::step(&mut battle).unwrap();
        if let Some(i) = slime(&battle)
            && battle.actors()[i].tile() == (11, 9)
        {
            break i;
        }
        assert!(battle.time() < 10.);
    };
    let force = battle.actors()[i].mass() - 2.;
    assert!(
        battle.push_enemy(
            0,
            i,
            force,
            simcore_engine::engine::PushDirection::FixedFacing,
            false
        )
    );
    while battle.actors()[i].is_unbalanced() {
        support::step(&mut battle).unwrap();
    }
    let a = &battle.actors()[i];
    assert_eq!(a.tile(), (11, 9));
    assert!(a.y < 10.75);
    assert_corner(&mut battle, i, true);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn only_the_selected_tile_draws_a_walker_back_on_a_straight_path() {
    // The flow goes directly from (10,9) to (10,4). A new cursor selects its
    // starting tile, but a walker passing through (10,8) must not turn back.
    for (x, land, returns) in [
        (8.65, false, true),
        (7.65, false, false),
        (7.65, true, true),
    ] {
        let mut spec = lower_gate("act3autochess_m04", json!([]));
        spec["routes"][0]["start"] = json!([10, 9]);
        spec["routes"][0]["end"] = json!([10, 4]);
        spec["spawns"][0]["enemyKey"] = json!("enemy_1222_dpvt");
        let mut battle = build(support::pack(), &spec);
        for _ in 0..40 {
            support::step(&mut battle).unwrap();
        }
        let host = slime(&battle).unwrap();
        let i = battle
            .spawn_child_at(host, x, 10., battle.walking_child())
            .unwrap();
        if land {
            battle.actor_mut(i).set_enemy_flight(true);
            battle.actor_mut(i).set_enemy_flight(false);
        }
        for _ in 0..100 {
            support::step(&mut battle).unwrap();
            if battle.actors()[i].x != x {
                break;
            }
        }
        let moved = battle.actors()[i].x - x;
        assert!(
            moved != 0. && (moved > 0.) == returns,
            "x={x} land={land} moved={moved}"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_hovering_walker_steers_along_the_same_ground_route() {
    let track = |hovers: bool| {
        let mut battle = build(support::pack(), &lower_gate("act3autochess_m04", json!([])));
        for _ in 0..40 {
            support::step(&mut battle).unwrap();
        }
        let i = slime(&battle).unwrap();
        let mut buff = simcore_engine::engine::Buff::new("test:hover", Value::Null);
        buff.flags = json!({"unblockable": true, "float": hovers});
        battle.actor_mut(i).put(buff);
        assert_eq!(battle.actors()[i].is_flying(), hovers);
        let mut track = Vec::new();
        while battle.actors()[i].is_alive() {
            track.push(battle.actors()[i].position());
            assert!(track.len() < 1200, "never reached the exit");
            support::step(&mut battle).unwrap();
        }
        track
    };
    assert_eq!(track(true), track(false));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_route_with_a_random_entrance_spreads_its_enemies_for_good() {
    let pack = support::pack();
    let mut spec = lower_gate("act3autochess_m04", json!([]));
    spec["routes"][0]["end"] = json!([9, 5]);
    spec["routes"][0]["spawnRandom"] = json!([0.3, 0.1]);
    spec["spawns"][0]["count"] = json!(8);
    spec["spawns"][0]["interval"] = json!(0);
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    data["wave"]["enemy_1007_slime"]["motion"] = json!("FLY");
    let mut battle = support::build(&spec, &data).unwrap();
    let rows = |battle: &Battle| -> Vec<(f64, f64)> {
        battle.actors().iter().filter(|a| a.is_enemy() && a.is_alive()).map(|a| (a.x, a.y)).collect()
    };
    while rows(&battle).len() < 8 {
        support::step(&mut battle).unwrap();
    }
    let first = rows(&battle);
    let (x0, y0) = (first.iter().map(|p| p.0).sum::<f64>() / 8., 9.);
    assert!(first.iter().all(|&(x, y)| (x - x0).abs() < 0.65 && (y - y0).abs() <= 0.1 + 1e-9), "{first:?}");
    assert!(first.iter().any(|p| (p.1 - y0).abs() > 0.02), "{first:?}");
    for _ in 0..60 {
        support::step(&mut battle).unwrap();
    }
    let later = rows(&battle);
    assert_eq!(later.len(), 8);
    for (a, z) in first.iter().zip(&later) {
        assert!(z.0 < a.0 && (z.1 - a.1).abs() < 0.02, "{a:?} {z:?}");
    }
}
