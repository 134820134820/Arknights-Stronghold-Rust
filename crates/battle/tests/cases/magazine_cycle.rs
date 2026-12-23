use crate::spell_field::{Landings, cast, enemy, setup, skill_timing, step, watch};
use crate::support;
use serde_json::json;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ray_has_a_distinct_first_shot_after_an_empty_magazine() {
    #[derive(Debug, Default)]
    struct Shots(Vec<u32>);
    let mut b = setup(
        support::pack(),
        Some(("char_4117_ray", 2)),
        &["enemy_1007_slime"],
        4,
        |_| {},
    );
    b.hooks_mut().on_attack.on(0, false, |b, i, _, skill, _| {
        if i == 0 && skill {
            let now = (b.time() * 30.).round() as u32;
            b.content_mut().get_or_default::<Shots>().0.push(now);
        }
    });
    step(&mut b, 14);
    cast(&mut b);
    let j = enemy(&b);
    watch(&mut b);
    let mut travel = 0;
    let mut gaps = 0;
    for _ in 0..560 {
        let x = b.actors()[j].position().0;
        step(&mut b, 1);
        if b.content()
            .get::<Landings>()
            .is_some_and(|s| s.0.len() == 8)
        {
            if !b.actors()[j].flag(simcore_engine::engine::Flag::Bind) {
                gaps += 1;
            }
            if b.actors()[j].position().0 != x {
                travel += 1;
            }
        }
    }
    let shots = &b.content().get::<Shots>().unwrap().0;
    let delta = shots
        .windows(2)
        .take(9)
        .map(|x| x[1] - x[0])
        .collect::<Vec<_>>();
    assert_eq!(delta, [48, 48, 48, 48, 48, 48, 48, 65, 61], "{shots:?}");
    assert!((4..=5).contains(&gaps) && travel > 0, "{gaps} {travel}");
    assert_eq!(skill_timing("char_4117_ray", 1).unwrap().event, Some(0.4));
}

#[derive(Debug, Default)]
struct RayShots(Vec<(u32, bool)>);

/// Ray fires three shots, her target dies, she reloads while idle, and a second
/// enemy arrives on 600.
fn ray_after_idle_reload(skill: usize) -> Vec<(u32, bool)> {
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = json!([{
        "uid": 1, "kind": "chess", "chessId": "chess_char_6_diy1_a", "row": 9, "col": 3,
        "dir": "RIGHT", "items": [], "skillIndex": skill, "potential": 6,
        "diy": {"charId": "char_4117_ray", "skillIndex": skill}
    }]);
    spec["routes"][0]["start"] = json!([9, 4]);
    spec["routes"][0]["end"] = json!([9, 2]);
    spec["spawns"] = json!([0.1, 20.].map(|time| json!({
        "time": time, "enemyKey": "enemy_1007_slime", "count": 1, "interval": 0.1, "routeIndex": 0
    })));
    spec["enemyOverrides"] = json!({"enemy_1007_slime":
        {"stats": {"maxHp": 10_000_000, "atk": 0, "moveSpeed": 0.0001}}});
    let pack = support::pack();
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(&spec, &data).unwrap();
    b.hooks_mut().on_attack.on(0, false, |b, i, _, skill, _| {
        if i == 0 {
            let now = (b.time() * 30.).round() as u32;
            b.content_mut()
                .get_or_default::<RayShots>()
                .0
                .push((now, skill));
        }
    });
    step(&mut b, 120);
    let j = enemy(&b);
    let hp = b.actors()[j].max_hp() * 2.;
    b.lose_hp(j, hp, None, &[]);
    step(&mut b, 700);
    b.content().get::<RayShots>().unwrap().0.clone()
}

/// The shot after the reloaded one counts as a first attack again, so it replays the attack's opening
/// clip instead of continuing.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ray_replays_her_opening_after_the_reloaded_shot() {
    let shots = ray_after_idle_reload(1)
        .into_iter()
        .map(|(t, _)| t)
        .collect::<Vec<_>>();
    // The first engagement keeps its opening and continuation.
    assert_eq!(shots[..3], [18, 63, 111]);
    // The second target arrives at 601 (one prior spawn). After the reloaded
    // shot the next one raises the gun again, 48 rather than 45 ticks later.
    assert_eq!(shots[3..6], [616, 664, 709]);
}
