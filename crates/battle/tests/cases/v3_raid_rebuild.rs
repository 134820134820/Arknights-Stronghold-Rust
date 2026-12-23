// 突袭 rebuilds a member on its target.
// Initial SP stays, then a rounded share of the new skill capacity is added.
use crate::support;

use serde_json::json;
use simcore_engine::engine::{Battle, DeathReason, SpGainOptions, SpSource};

fn hellagur(pack: &simcore::pack::Pack, charges: u32, raid: bool) -> (Battle, f64) {
    let mut spec = crate::base_spec();
    // 赫拉格 (S2 弦月: 32 SP, 5 initial) faces a slime parked out of reach, so [attack] fires after 10 s idle.
    spec["players"][0]["units"][0] = json!({
        "uid": 1, "kind": "chess", "chessId": "chess_char_4_03_a", "row": 10, "col": 3,
        "dir": "RIGHT", "items": [], "skillIndex": 1, "potential": 1
    });
    spec["players"][0]["bonds"] =
        json!({"raidShip": {"active": true, "tier": 1, "count": 2, "layers": 0}});
    spec["spawns"] = json!([{"time": 0, "enemyKey": "enemy_1007_slime", "count": 1, "interval": 1, "routeIndex": 0}]);
    spec["enemyOverrides"] =
        json!({"enemy_1007_slime": {"stats": {"atk": 0, "maxHp": 1_000_000, "moveSpeed": 0}}});
    let mut data = pack.resolve(&spec).unwrap();
    let skill = data["unit"]["units"][0][0]["definition"]["skill"].clone();
    assert_eq!(skill["id"], "skchr_helage_2");
    let init_sp = skill["initSp"].as_f64().unwrap();
    data["unit"]["units"][0][0]["definition"]["skill"]["maxCharges"] = json!(charges);
    if !raid {
        spec["players"][0]["bonds"] = json!({});
    }
    data["effect"] = pack.effects().clone();
    (support::build(&spec, &data).unwrap(), init_sp)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_idle_raid_jump_adds_the_old_sp_ratio_to_the_initial_sp() {
    let pack = support::pack();
    let (mut b, init_sp) = hellagur(pack, 1, true);

    let home = b.actors()[0].tile();
    let mut before = None;
    for _ in 0..30 * 15 {
        if let Some(j) = b.actors().iter().position(|a| a.is_enemy() && a.alive) {
            b.reposition_enemy(j, (7., 10.));
        }
        let sp = b.actors()[0].skill_points();
        support::step(&mut b).unwrap();
        if b.actors()[0].alive && b.actors()[0].tile() != home {
            before = Some(sp);
            break;
        }
    }
    let before = before.expect("赫拉格 never left his tile");
    let after = b.actors()[0].skill_points();
    assert!(before > init_sp + 1., "{before}");
    assert!(
        (after - (before.round_ties_even() + init_sp)).abs() < 0.1,
        "SP {before} -> {after}, initial {init_sp}"
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn raid_transfer_rounds_total_capacity_and_caps_multiple_charges() {
    let pack = support::pack();
    for (old_sp, ratio, expected_charges, expected_sp) in [
        (0., 0., 0, 5.),
        (10.49, 10.49 / 96., 0, 15.),
        (10.5, 10.5 / 96., 0, 15.),
        (10.51, 10.51 / 96., 0, 16.),
        (48., 0.5, 1, 21.),
        (96., 1., 3, 32.),
    ] {
        let (mut battle, init_sp) = hellagur(pack, 3, false);
        support::step(&mut battle).unwrap();
        let current = battle.actors()[0].skill_points();
        if old_sp > current {
            battle.gain_skill_points(
                0,
                old_sp - current,
                SpSource::Bond,
                SpGainOptions {
                    ignore_lock: true,
                    silent: true,
                },
            );
            assert!((battle.actors()[0].skill_point_ratio() - ratio).abs() < 1e-10);
        } else if old_sp == 0. {
            assert!(current >= init_sp);
        }
        let home = battle.actors()[0].tile();
        battle.retreat(0, DeathReason::Raid, false, false);
        assert!(battle.redeploy_operator(0, Some(home), Some(ratio)));
        assert_eq!(battle.actors()[0].charges(), expected_charges, "{old_sp}");
        assert_eq!(battle.actors()[0].skill_points(), expected_sp, "{old_sp}");
    }
}
