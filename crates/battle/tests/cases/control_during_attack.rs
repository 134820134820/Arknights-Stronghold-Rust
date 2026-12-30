use crate::combat_events::{OP, SLIME, field, pin, strikes, until};
use crate::support;
use serde_json::{Value, json};
use simcore::pack::Pack;
use simcore_engine::engine::{Battle, Buff};
use simcore_model::combat::Status;

// A stun stops the wind-up but not the attack cooldown. An enemy stunned for longer than its interval
// right after a strike winds up again as the stun ends.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_enemy_attack_cooldown_runs_through_a_stun() {
    let pack = support::pack();
    let mut b = field(pack, &[(OP, 9, 9)], SLIME, 1, true);
    let e = pin(&mut b, SLIME, (9., 9.));
    let t = strikes(&mut b, e, 0, 2, 60.);
    let iv = t[1] - t[0];
    let (at, span) = (t[1] + 0.1, iv + 1.);
    until(&mut b, at);
    assert!(b.status(0, e, Status::Stun, span));
    let next = strikes(&mut b, e, 0, 3, 60.)[2];
    assert!(
        next > at + span - 1e-9,
        "struck at {next} while stunned until {}",
        at + span
    );
    assert!(
        next < t[1] + span + iv - 0.3,
        "next strike {next}: t1 {} iv {iv} stun {span}",
        t[1]
    );
}

// The same holds for operators.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_operator_attack_cooldown_runs_through_a_stun() {
    let pack = support::pack();
    let mut b = field(pack, &[(OP, 9, 9)], SLIME, 1, false);
    let e = pin(&mut b, SLIME, (9., 9.));
    let t = strikes(&mut b, 0, e, 2, 60.);
    let iv = t[1] - t[0];
    let (at, span) = (t[1] + 0.1, iv + 1.);
    until(&mut b, at);
    assert!(b.status(e, 0, Status::Stun, span));
    let next = strikes(&mut b, 0, e, 3, 60.)[2];
    assert!(
        next > at + span - 1e-9,
        "struck at {next} while stunned until {}",
        at + span
    );
    assert!(
        next < t[1] + span + iv - 0.3,
        "next strike {next}: t1 {} iv {iv} stun {span}",
        t[1]
    );
}

const LIFBOS: &str = "enemy_1121_lifbos";

// Attacks lost to palsy do not count toward a prisoner's liberty, which comes with the fourth attack
// that lands.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_palsied_prisoner_attack_does_not_count_toward_liberty() {
    let pack = support::pack();
    let mut b = field(pack, &[(OP, 9, 9)], LIFBOS, 1, true);
    b.hooks_mut().on_enemy_spawn.on(0, false, |b, e, _| {
        if b.actors()[e].key() == LIFBOS { b.apply_palsy(Some(0), e, 3); }
    });
    let e = pin(&mut b, LIFBOS, (9., 9.));
    let free = |b: &Battle| {
        b.actors()[e]
            .buffs()
            .iter()
            .any(|buff| buff.key == "ab:liberty")
    };
    // The attacks made so far (a counter which a palsy-lost attack does not raise).
    let made = |b: &Battle| b.dump()["actors"][e]["stats"]["attacks"].as_u64().unwrap();
    while !free(&b) {
        assert!(b.time() < 120., "never freed after {} attacks", made(&b));
        support::step(&mut b).unwrap();
    }
    assert!(b.actors()[e].buffs().iter().all(|buff| buff.key != "palsy"));
    assert_eq!(made(&b), 3);
}

// Closure's 迟钝 and Sargon's tile slow are the same effect: both slow the enemy's skill clips by their
// strength, and only the strongest applies at a time.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn slow_down_slows_clips_and_adds_to_the_other_percentages() {
    let pack = support::pack();
    let mut b = field(pack, &[(OP, 9, 6)], SLIME, 1, true);
    let e = pin(&mut b, SLIME, (9., 8.));
    assert_eq!(b.actors()[e].slow_down(), 1.);
    let speed = b.actors()[e].movement_speed();
    b.actor_mut(e).put(Buff::new("hastened", json!({"movePct": 0.2})));
    b.apply_strongest(
        e,
        "slowdown",
        5.,
        0.4,
        json!({"movePct": -0.4, "aspdPct": -0.4}),
        Some(0),
    );
    assert!((b.actors()[e].movement_speed() - speed * 0.8).abs() < 1e-9);
    assert!(
        (b.actors()[e].slow_down() - 0.6).abs() < 1e-9,
        "slow down {}",
        b.actors()[e].slow_down()
    );
    b.apply_strongest(
        e,
        "slowdown",
        5.,
        0.2,
        json!({"movePct": -0.2, "aspdPct": -0.2}),
        None,
    );
    assert!(
        (b.actors()[e].slow_down() - 0.6).abs() < 1e-9,
        "the weaker slow took over: {}",
        b.actors()[e].slow_down()
    );
}

// Under status resistance a palsy stack is shed every clamp(10 × max(0.001, 1 − resistance), 0.03, 10) s,
// recomputed after each stack. With three stacks at resistance 0.5 the first goes after 5 s; raised to
// 0.8 meanwhile, the next goes 2 s later.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn palsy_decay_takes_the_resistance_anew_after_each_stack() {
    let pack = support::pack();
    let mut b = field(pack, &[], SLIME, 1, false);
    let e = pin(&mut b, SLIME, (9., 9.));
    b.apply_status(
        None,
        e,
        simcore_engine::engine::StatusEvent::new(Status::Disarm, 60.),
    );
    let mut resist = Buff::new("test:resist", json!({"statusResistance": 0.5}));
    resist.persist = true;
    b.actor_mut(e).put(resist);
    b.apply_palsy(None, e, 3);
    let t0 = b.time();
    let stacks = |b: &Battle| {
        b.actors()[e]
            .buffs()
            .iter()
            .find(|x| x.key == "palsy")
            .map_or(0, |x| x.stacks)
    };
    assert_eq!(stacks(&b), 3);
    until(&mut b, t0 + 2.);
    let mut more = Buff::new("test:resist2", json!({"statusResistance": 0.8}));
    more.persist = true;
    b.actor_mut(e).put(more);
    let mut drops = Vec::new();
    let mut last = stacks(&b);
    while b.time() < t0 + 14. && last > 0 {
        support::step(&mut b).unwrap();
        let now = stacks(&b);
        if now < last {
            drops.push(b.time() - t0);
        }
        last = now;
    }
    assert!(drops.len() >= 2, "{drops:?}");
    assert!((drops[0] - 5.).abs() < 0.1, "{drops:?}");
    assert!((drops[1] - drops[0] - 2.).abs() < 0.1, "{drops:?}");
}

// stmgun_2's cannon is immune to stun, silence, levitation and freeze for its whole 10 s cast: a stun 6 s
// in takes no hold, one after the cast does.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_cannon_cast_is_immune_to_control_for_all_of_its_cast() {
    const STMGUN: &str = "enemy_1273_stmgun_2";
    let pack = support::pack();
    let mut b = field(pack, &[(OP, 9, 7)], STMGUN, 1, true);
    let e = pin(&mut b, STMGUN, (9., 9.));
    let cannon = |b: &Battle| b.actors()[e].buffs().iter().any(|x| x.key == "ab:cannon");
    while !cannon(&b) {
        assert!(b.time() < 90., "no cannon");
        support::step(&mut b).unwrap();
    }
    let cast = b.time();
    until(&mut b, cast + 6.);
    assert!(
        cannon(&b),
        "the immunity ended at {} s into the cast",
        b.time() - cast
    );
    b.apply_status(
        Some(0),
        e,
        simcore_engine::engine::StatusEvent::new(Status::Stun, 1.),
    );
    b.apply_status(
        Some(0),
        e,
        simcore_engine::engine::StatusEvent::new(Status::Silence, 1.),
    );
    assert!(
        !b.actors()[e]
            .buffs()
            .iter()
            .any(|x| x.key == "stun" || x.key == "silence"),
        "controlled mid-cast"
    );
    until(&mut b, cast + 10.3);
    assert!(!cannon(&b), "the immunity outlasted the cast");
    b.apply_status(
        Some(0),
        e,
        simcore_engine::engine::StatusEvent::new(Status::Stun, 1.),
    );
    assert!(
        b.actors()[e].buffs().iter().any(|x| x.key == "stun"),
        "no stun after the cast"
    );
}

const REID: &str = "enemy_1539_reid";

/// The reid walking at an operator on its road; `reborn` knocks it out first (its rebirth). With `stun_at`, a 2 s stun
/// then. The time its first rush (ab:rush) starts after that.
fn reid_rush(pack: &Pack, reborn: bool, stun_at: Option<f64>) -> Option<f64> {
    let spec = &mut crate::base_spec();
    spec["stageId"] = json!("act3autochess_m04");
    spec["players"][0]["units"] = json!([{"uid": 1, "kind": "chess", "chessId": OP, "row": 9, "col": 4, "dir": "RIGHT",
        "items": []}]);
    spec["routes"] =
        json!([{"motion": "WALK", "start": [9, 10], "end": [9, 2], "checkpoints": []}]);
    spec["spawns"] =
        json!([{"time": 0, "enemyKey": REID, "count": 1, "interval": 1, "routeIndex": 0}]);
    spec["enemyOverrides"] = json!({REID: {"stats": {"maxHp": 1e7}}});
    let mut data = pack.resolve(spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(spec, &data).unwrap();
    let mut tank = Buff::new("test:tank", json!({"hpFlat": 1e9, "atkMul": 0}));
    tank.persist = true;
    b.actor_mut(0).put(tank);
    let mut e = None;
    while e.is_none() {
        assert!(b.time() < 30., "no reid");
        support::step(&mut b).unwrap();
        e = (0..b.actors().len())
            .find(|&i| b.actors()[i].key() == REID && b.actors()[i].is_alive());
    }
    let e = e.unwrap();
    if reborn {
        let mut hit = crate::support::ordinary_damage(
            None,
            simcore_model::combat::DamageType::True,
            1e8,
        );
        hit.ignore_select = true;
        b.deal_damage(e, hit);
        assert!(b.actors()[e].is_alive(), "no rebirth");
    }
    let mut stunned = false;
    while b.time() < 80. {
        support::step(&mut b).unwrap();
        if let Some(at) = stun_at
            && !stunned
            && b.time() >= at - 1e-9
        {
            b.apply_status(
                Some(0),
                e,
                simcore_engine::engine::StatusEvent::new(Status::Stun, 2.),
            );
            stunned = true;
        }
        if b.actors()[e].buffs().iter().any(|x| x.key == "ab:rush") {
            return Some(b.time());
        }
    }
    None
}

// The reborn reid takes no stun through the rush's 0.567 s wind-up, and the rush starts on time;
// before the rebirth a stun cuts the wind-up.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_reborn_reids_rush_wind_up_takes_no_stun() {
    let pack = support::pack();
    for reborn in [false, true] {
        let rush = reid_rush(pack, reborn, None).expect("no rush");
        let stunned = reid_rush(pack, reborn, Some(rush - 0.3));
        if reborn {
            assert!(
                stunned.is_some_and(|t| (t - rush).abs() < 1e-6),
                "reborn: {rush} then {stunned:?}"
            );
        } else {
            assert!(
                stunned.is_none_or(|t| t > rush + 1.),
                "first life: {rush} then {stunned:?}"
            );
        }
    }
}

// A stun interrupts an enemy's cast and so ends the stand it holds. A stun-immune cast is not
// interrupted, so its stand outlasts the stun (the translator's form changes, the cannon's shell).
fn walks_after_a_stun_during_a_hold(pack: &Pack, immune: bool) -> bool {
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = json!([]);
    spec["spawns"][0]["count"] = json!(1);
    // row 9 is open ground
    spec["routes"][0]["start"] = json!([9, 9]);
    spec["routes"][0]["end"] = json!([9, 2]);
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(&spec, &data).unwrap();
    let e = loop {
        support::step(&mut b).unwrap();
        if let Some(e) = (0..b.actors().len())
            .find(|&i| b.actors()[i].key() == SLIME && b.actors()[i].is_alive())
        {
            break e;
        }
    };
    let t = b.time() + 1.;
    until(&mut b, t);
    let a = b.actor_mut(e);
    if immune {
        a.set_held_turns_through_stun(90);
    } else {
        a.set_held_turns(90);
    }
    assert!(b.apply_status(
        None,
        e,
        simcore_engine::engine::StatusEvent::new(Status::Stun, 0.5)
    ));
    let t = b.time() + 0.7;
    until(&mut b, t);
    let at = b.actors()[e].position();
    let t = b.time() + 1.;
    until(&mut b, t);
    b.actors()[e].position() != at
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_stun_immune_cast_keeps_its_stand_through_a_stun() {
    let pack = support::pack();
    assert!(
        walks_after_a_stun_during_a_hold(pack, false),
        "a plain cast's stand outlasted the stun"
    );
    assert!(
        !walks_after_a_stun_during_a_hold(pack, true),
        "a stun-immune cast's stand ended with the stun"
    );
}

// The leader launches its armor plates 10 s in. The timer runs while the armor is on, even through a
// stun, which holds only the cast: stunned for 3 s from 6 s on, it still casts at 10 s. The plates move
// two 25/30 s wind-ups after the cast begins: the leader's and their own.
fn plates_launch(pack: &Pack, stun: Option<(f64, f64)>) -> f64 {
    const LEADER: &str = "enemy_9029_acfnc_2";
    const PLATE: &str = "enemy_9027_acfnca";
    // a hidden-round field: the leader comes with its armor on
    let spec = json!({
        "version":"act3autochess@V3_1_1", "stageId":"act3autochess_m01", "seed":267030,
        "kind":"hidden", "round":15,
        "rect":{"r0":0,"r1":5,"c0":0,"c1":20},
        "boss":{"poolMax":996000,"poolHp":996000},
        "players":[{"playerId":"ai_0","seat":0,"side":"L","units":[]}],
        "spawns":[{"enemyKey":LEADER,"tag":"boss","routeIndex":0,"time":0,"count":1}],
        "routes":[{"motion":"WALK","start":[3,10],"end":[3,10],"steps":[{"t":"wait","s":999}]}]
    });
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(&spec, &data).unwrap();
    let mut seen: Option<(f64, Vec<(usize, (f64, f64))>)> = None;
    let mut stunned = false;
    while b.time() < 60. && b.result.is_none() {
        support::step(&mut b).unwrap();
        let plates: Vec<_> = (0..b.actors().len())
            .filter(|&j| b.actors()[j].key() == PLATE && b.actors()[j].is_alive())
            .map(|j| (j, b.actors()[j].position()))
            .collect();
        if plates.is_empty() {
            continue;
        }
        let first = seen.get_or_insert_with(|| (b.time(), plates.clone())).0;
        if let Some((after, span)) = stun
            && !stunned
            && b.time() >= first + after - 1e-9
        {
            stunned = true;
            let leader = (0..b.actors().len())
                .find(|&j| b.actors()[j].key() == LEADER)
                .unwrap();
            // the leader resists stuns; a stun flag held by a test buff stands in for one
            let mut hold = Buff::new("test:stun", Value::Null);
            hold.left = span;
            hold.flags = json!({"stun": true});
            b.actor_mut(leader).put(hold);
        }
        let start = &seen.as_ref().unwrap().1;
        if plates
            .iter()
            .any(|(j, at)| start.iter().any(|(k, s)| k == j && s != at))
        {
            return b.time() - first;
        }
    }
    panic!("the plates never launched (seen {seen:?})");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_stun_does_not_stop_the_armor_launch_timer() {
    let pack = support::pack();
    let free = plates_launch(pack, None);
    let stunned = plates_launch(pack, Some((6., 3.)));
    assert!(
        (free - 10. - 2.5 - 25. / 30.).abs() < 0.2,
        "launched {free} s after the armor came"
    );
    assert!(
        (stunned - free).abs() < 0.2,
        "a 3 s stun moved the launch from {free} to {stunned}"
    );
}
