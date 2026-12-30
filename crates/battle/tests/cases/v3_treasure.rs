use serde_json::json;
use simcore::spec_check;
use simcore_engine::engine::Battle;

use crate::support::{self, registry};

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn only_walking_enemies_destroy_the_chest_and_cancel_its_reward() {
    let pack = support::pack();
    for (enemy, motion, alive) in [
        ("enemy_1007_slime", "WALK", false),
        ("enemy_1005_yokai_3", "FLY", true),
    ] {
        let spec = &mut crate::base_spec();
        spec["players"][0]["commandMarks"] = json!([
            {"id":17, "row":10, "col":8, "enemyId":"enemy_9038_achest", "coin":1}
        ]);
        spec["spawns"][0]["count"] = json!(1);
        spec["spawns"][0]["enemyKey"] = json!(enemy);
        spec["routes"][0]["start"] = json!([10, 8]);
        spec["routes"][0]["motion"] = json!(motion);
        let input = spec_check::decode(spec).unwrap();
        let data = pack.resolve_input(&input).unwrap();
        let mut battle =
            Battle::from_input(registry::CONTENT, &input, &data, pack.shared_effects()).unwrap();
        for _ in 0..3000 {
            battle.advance_tick();
            if battle.result.is_some() || battle.fault().is_some() {
                break;
            }
        }
        assert_eq!(battle.fault(), None);
        let seat = &battle.result.expect("battle completed")["perPlayer"]["ai_0"];
        assert_eq!(seat["commandChests"].as_array().unwrap().len(), 1);
        assert_eq!(seat["commandChests"][0]["id"], 17);
        assert_eq!(seat["commandChests"][0]["alive"], alive, "{enemy}");
        assert_eq!(
            seat["coins"].as_f64().unwrap(),
            if alive { 1. } else { 0. },
            "{enemy}"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn chest_contact_uses_a_circle() {
    let touched = |at: (f64, f64)| {
        let spec = &mut crate::base_spec();
        spec["players"][0]["commandMarks"] =
            json!([{"id":17, "row":10, "col":8, "enemyId":"enemy_9038_achest", "coin":1}]);
        spec["spawns"][0]["count"] = json!(1);
        spec["spawns"][0]["enemyKey"] = json!("enemy_1007_slime");
        let mut b = support::build(spec, &crate::resolve(spec)).unwrap();
        let slime = loop {
            support::step(&mut b).unwrap();
            if let Some(i) = b.actors().iter().position(|a| a.key() == "enemy_1007_slime") {
                break i;
            }
        };
        let chest = b.actors().iter().position(|a| a.key() == "enemy_9038_achest").unwrap();
        b.actor_mut(slime).set_position(at);
        support::step(&mut b).unwrap();
        !b.actors()[chest].is_alive()
    };
    assert_eq!([(8., 10.), (8.45, 10.), (8.48, 10.48)].map(touched), [true, true, false]);
}
