// Check timed attacks for both operators and
// enemies. A crate holds the enemy next to
// a melee operator so target movement does
// not change the expected strike frame.
// Supply attack timing explicitly to exercise
// the full cycle from target selection to
// strike, interruption and recovery. Units
// without timing keep their usual fallback.
use crate::support;

use serde_json::{Value, json};
use simcore_engine::engine::{Battle, StatusEvent};
use simcore_model::combat::Status;

const OP: usize = 0;

fn field(spawns: Value, unit: Value) -> (Value, Value) {
    let mut spec = crate::base_spec();
    spec["spawns"] = spawns;
    crate::apply_unit(&mut spec, unit);
    let data = crate::resolve(&spec);
    (spec, data)
}

fn spawn(key: &str, time: f64, count: u32) -> Value {
    json!({"time": time, "enemyKey": key, "count": count, "interval": 0.5, "routeIndex": 0})
}

// The operator's 1.2-second attack strikes at 0.566667 seconds at base speed.
fn varkis() -> Value {
    json!({"default": {"T":1.2,"s":1,"event":17. / 30.,"wait":1,"mas":1,"preDelay":0,"interrupt":0,"model":2,"clip":"Attack"},
        "skills": {}})
}
// The enemy's 1.9-second melee attack strikes at 0.733333 seconds before scaling, capped at 1.1 times base duration.
fn bigbo() -> Value {
    json!({"T":1.9,"s":1,"event":22. / 30.,"wait":1,"mas":1.1,"preDelay":0,"interrupt":0,"model":2,"clip":"Attack2"})
}

/// `op_windup`: varkis's attackWindup (and varkis moved to (10,8), facing the route's first tile (10,9), where a crate
/// holds the enemies); `enemy`: a key and its attackTiming. The crate on (10,9) blocks every enemy at once.
fn build(spawns: Value, op_windup: Option<Value>, enemy: Option<(&str, Value)>) -> Battle {
    let unit = if op_windup.is_some() {
        json!({"row": 10, "col": 8})
    } else {
        json!({})
    };
    let (spec, mut data) = field(spawns, unit);
    if let Some(w) = op_windup {
        data["unit"]["units"][0][0]["definition"]["attackWindup"] = w;
    }
    if let Some((key, t)) = enemy {
        assert!(data["wave"][key].is_object());
        data["wave"][key]["attackTiming"] = t;
    }
    support::build(&spec, &data).unwrap()
}

/// (cooldown, locked targets, attacks made) of unit `i` from the dump.
fn row(b: &Battle, i: usize) -> (f64, Vec<u64>, u64) {
    let dump = b.dump();
    let r = &dump["actors"][i];
    let swing = r["swingTargets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap())
        .collect();
    (
        r["atkCd"].as_f64().unwrap(),
        swing,
        r["stats"]["attacks"].as_u64().unwrap(),
    )
}

fn find(b: &Battle, key: &str) -> Option<usize> {
    b.actors()
        .iter()
        .position(|a| a.is_alive() && a.key() == key)
}

/// Step until a cast of `i` starts on a tick (its swing fills and its cooldown jumps up): (tick, cooldown then).
fn until_cast(b: &mut Battle, i: impl Fn(&Battle) -> Option<usize>, limit: u32) -> (u32, f64) {
    let mut prev = 0.; // the cooldown before the first tick
    for t in 1..=limit {
        support::step(b).unwrap();
        match i(b) {
            Some(i) => {
                let (cd, swing, _) = row(b, i);
                if !swing.is_empty() && cd > prev + 1e-9 {
                    return (t, cd);
                }
                prev = cd;
            }
            // not watching yet: a jump counts only from a tick seen
            None => prev = f64::INFINITY,
        }
    }
    panic!("no cast in {limit} ticks");
}

// varkis: I = 1.2 × 100 / 100 = 1.2, T' = 1.2, k = 1, speed 1, step 0.0333333015: 0.566667 ÷ step = 17.00002 (17 steps =
// 0.5666661 ≤ 0.566667), the 18th step is past it → the strike 18 ticks after the cast start; the cooldown is 1.2 from
// the cast start on.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn operator_strikes_after_its_wind_up_with_the_cooldown_set_at_the_cast() {
    let mut b = build(
        json!([spawn("enemy_1001_bigbo", 0., 1)]),
        Some(varkis()),
        None,
    );
    let (t0, cd) = until_cast(&mut b, |_| Some(OP), 90 * 30);
    assert!((cd - 1.2).abs() < 1e-12, "{cd}");
    let attacks0 = row(&b, OP).2;
    let mut struck = None;
    for t in t0 + 1..t0 + 40 {
        support::step(&mut b).unwrap();
        if row(&b, OP).2 > attacks0 {
            struck = Some(t);
            break;
        }
    }
    assert_eq!(struck.map(|t| t - t0), Some(18));
    // without the data (attackWindup null): the strike on the cast's own tick
    let mut b = build(
        json!([spawn("enemy_1001_bigbo", 0., 1)]),
        Some(Value::Null),
        None,
    );
    let mut seen = 0;
    for _ in 0..30 * 30 {
        support::step(&mut b).unwrap();
        let (cd, swing, attacks) = row(&b, OP);
        assert!(swing.is_empty(), "no wind-up without data");
        if attacks > seen && seen > 0 {
            assert!((cd - 1.2).abs() < 1e-12, "{cd}");
            return;
        }
        seen = attacks;
    }
    panic!("no attack");
}

// A 0.2 s stun 5 ticks into the wind-up: the attack is lost (no strike at +18), the cooldown set at the cast start
// keeps its progress (it pauses while stunned), so the next cast waits for it — 1.2 s of countdown from the
// cast, 36 ticks, plus the stunned ticks.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn operator_stun_in_the_wind_up_loses_the_attack_and_keeps_the_cooldown() {
    let mut b = build(
        json!([spawn("enemy_1001_bigbo", 0., 1)]),
        Some(varkis()),
        None,
    );
    let (t0, _) = until_cast(&mut b, |_| Some(OP), 30 * 30);
    for _ in 0..5 {
        support::step(&mut b).unwrap();
    }
    assert!(b.apply_status(None, OP, StatusEvent::new(Status::Stun, 0.2)));
    let mut next = None;
    for t in t0 + 6..t0 + 120 {
        support::step(&mut b).unwrap();
        let (_, swing, attacks) = row(&b, OP);
        if attacks > 0 && next.is_none() {
            panic!("the interrupted attack struck at {t}");
        }
        if t > t0 + 6 && !swing.is_empty() && next.is_none() {
            next = Some(t);
            break;
        }
    }
    let next = next.expect("no second cast");
    assert!(
        next - t0 >= 36,
        "the next cast came {} ticks after the first",
        next - t0
    );
    assert!(next - t0 <= 36 + 6 + 1, "{}", next - t0);
}

// Four bigbo (22000 HP: varkis does not kill them meanwhile) held by the crate in front of varkis; the ones it locks die
// 3 ticks into the wind-up. At the strike (+18) no locked target lives: no attack, the cooldown cleared, and on that same tick a new cast starts at another one (cooldown full).
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn operator_lost_target_clears_the_cooldown_and_recasts() {
    let mut b = build(
        json!([spawn("enemy_1001_bigbo", 0., 4)]),
        Some(varkis()),
        None,
    );
    let foes = |b: &Battle| {
        b.actors()
            .iter()
            .filter(|a| a.is_alive() && a.key() == "enemy_1001_bigbo")
            .count()
    };
    let (t0, _) = until_cast(&mut b, |b| (foes(b) == 4).then_some(OP), 30 * 30);
    let locked: Vec<usize> = row(&b, OP).1.iter().map(|&id| id as usize - 1).collect();
    assert!(!locked.is_empty() && locked.len() < 4, "{locked:?}");
    let attacks0 = row(&b, OP).2;
    for _ in 0..3 {
        support::step(&mut b).unwrap();
    }
    for &j in &locked {
        b.kill_wave_actor(j, None);
    }
    for t in t0 + 4..=t0 + 18 {
        support::step(&mut b).unwrap();
        let (cd, swing, attacks) = row(&b, OP);
        assert_eq!(attacks, attacks0, "tick {t}: no strike at a dead target");
        if t == t0 + 18 {
            assert!(!swing.is_empty(), "a new cast at the strike tick");
            assert!(
                swing.iter().all(|&id| !locked.contains(&(id as usize - 1))),
                "{swing:?}"
            );
            assert!((cd - 1.2).abs() < 1e-12, "{cd}");
        }
    }
}

// bigbo: I = 6, k = min(6 / 1.9, 1.1) = 1.1, speed f32(1 / 1.1) = 0.909091, step 0.0303030; 0.733333 ÷ step =
// 24.2 → the 25th step passes the event → the strike 25 ticks after the cast start; the cooldown is the full 6 s
// from the cast start.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn enemy_model_2_strikes_on_the_animation_frame_with_the_cooldown_set_at_the_cast() {
    let key = "enemy_1001_bigbo";
    let mut b = build(json!([spawn(key, 0., 1)]), None, Some((key, bigbo())));
    let (t0, cd) = until_cast(&mut b, |b| find(b, key), 60 * 30);
    assert!((cd - 6.).abs() < 1e-12, "{cd}");
    let i = find(&b, key).unwrap();
    let mut struck = None;
    for t in t0 + 1..t0 + 60 {
        support::step(&mut b).unwrap();
        if row(&b, i).2 > 0 {
            struck = Some(t);
            break;
        }
    }
    assert_eq!(struck.map(|t| t - t0), Some(25));
    // the cooldown runs from the cast: 6 s − 25 ticks are left
    let cd = row(&b, i).0;
    assert!((cd - (6. - 25. / 30.)).abs() < 1e-6, "{cd}");
}

// bigbo stunned 0.2 s 5 ticks into its wind-up: no strike, the cooldown (6 s from the cast) runs on — the next cast
// comes about 180 ticks after the first.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn enemy_model_2_stun_in_the_wind_up_spends_the_cooldown() {
    let key = "enemy_1001_bigbo";
    let mut b = build(json!([spawn(key, 0., 1)]), None, Some((key, bigbo())));
    let (t0, _) = until_cast(&mut b, |b| find(b, key), 60 * 30);
    let i = find(&b, key).unwrap();
    for _ in 0..5 {
        support::step(&mut b).unwrap();
    }
    assert!(b.apply_status(None, i, StatusEvent::new(Status::Stun, 0.2)));
    for t in t0 + 6..t0 + 400 {
        support::step(&mut b).unwrap();
        let (_, swing, attacks) = row(&b, i);
        assert_eq!(attacks, 0, "tick {t}: the interrupted attack struck");
        if t > t0 + 12 && !swing.is_empty() {
            assert!(t - t0 >= 180, "next cast {} ticks after the first", t - t0);
            return;
        }
    }
    panic!("no second cast");
}

// bigbo's locked target (the crate that blocks it) is destroyed 5 ticks into the wind-up: at the strike it is gone —
// no attack, the cooldown cleared.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn enemy_model_2_lost_target_clears_the_cooldown() {
    let key = "enemy_1001_bigbo";
    let mut b = build(json!([spawn(key, 0., 1)]), None, Some((key, bigbo())));
    let (t0, _) = until_cast(&mut b, |b| find(b, key), 60 * 30);
    let i = find(&b, key).unwrap();
    for _ in 0..5 {
        support::step(&mut b).unwrap();
    }
    let locked = row(&b, i).1[0] as usize - 1;
    b.knock_out(locked);
    assert!(!b.actors()[locked].is_alive());
    for t in t0 + 6..=t0 + 25 {
        support::step(&mut b).unwrap();
        let (cd, _, attacks) = row(&b, i);
        assert_eq!(attacks, 0, "tick {t}");
        if t == t0 + 25 {
            assert_eq!(cd, 0., "the cooldown is cleared at the strike tick");
        }
    }
}

// This enemy uses a fixed 0.63-second wind-up.
// At thirty frames per second the nearest
// frame is 19 ticks after the cast starts.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn enemy_model_2_timer_strike_counts_round_to_int_frames() {
    let key = "enemy_2004_balloon";
    let t = json!({"T":40. / 30.,"s":1,"event":0.7,"wait":0,"mas":1,"preDelay":0.63,"interrupt":0,"model":2,"clip":"Attack"});
    let mut b = build(json!([spawn(key, 0., 1)]), None, Some((key, t)));
    let (t0, _) = until_cast(&mut b, |b| find(b, key), 60 * 30);
    let i = find(&b, key).unwrap();
    for t in t0 + 1..t0 + 40 {
        support::step(&mut b).unwrap();
        if row(&b, i).2 > 0 {
            assert_eq!(t - t0, 19);
            return;
        }
    }
    panic!("no strike");
}

// A kit's attack at targets it picks (`begin_attack`, such as 凯尔希·思衡托 S2's ally heal) is a normal cast
// with a wind-up. Called on varkis right after one of its strikes, with the cooldown still running:
// the cooldown is set to the full 1.2 s at once, the target is locked, and the strike comes 18 ticks
// after the cast tick (0.566667 / 0.0333333015 = 17.00002, rounded up). Called between ticks, the cast
// belongs to the next tick, so the strike is in the 19th step.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn begin_attack_is_a_cast_with_the_wind_up() {
    let mut b = build(
        json!([spawn("enemy_1001_bigbo", 0., 1)]),
        Some(varkis()),
        None,
    );
    let foe = |b: &Battle| {
        b.actors()
            .iter()
            .position(|a| a.is_alive() && a.key() == "enemy_1001_bigbo")
    };
    let mut attacks = 0;
    for _ in 0..30 * 30 {
        support::step(&mut b).unwrap();
        attacks = row(&b, OP).2;
        if attacks > 0 {
            break;
        }
    }
    assert_eq!(attacks, 1, "varkis never struck");
    let j = foe(&b).unwrap();
    // The previous strike has landed but its ability has not finished.
    assert!(!b.begin_attack(OP, &[j]));
    for _ in 0..36 {
        if !b.actors()[OP].in_attack_state(b.time()) {
            break;
        }
        support::step(&mut b).unwrap();
    }
    assert!(b.begin_attack(OP, &[j]));
    let (cd, swing, _) = row(&b, OP);
    assert!((cd - 1.2).abs() < 1e-12, "{cd}");
    assert_eq!(swing, [j as u64 + 1]);
    for t in 1..=19 {
        support::step(&mut b).unwrap();
        assert_eq!(row(&b, OP).2, if t < 19 { 1 } else { 2 }, "step {t}");
    }
}

// Six ticks into a 1.2-second cooldown, doubling
// attack speed preserves the one-sixth already
// completed and leaves 0.5 seconds. A
// five-second reload keeps its own duration.
// A full attack interval remains sensitive
// to attack speed, so doubling the speed halves
// the interval from 1.2 to 0.6 seconds.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_kit_cooldown_write_and_the_re_period() {
    for (write, want) in [(0, 0.5), (1, 5.), (2, 0.6)] {
        let mut b = build(
            json!([spawn("enemy_1001_bigbo", 0., 1)]),
            Some(varkis()),
            None,
        );
        let (_, cd) = until_cast(&mut b, |_| Some(OP), 30 * 30);
        assert!((cd - 1.2).abs() < 1e-12, "{cd}");
        for _ in 0..6 {
            support::step(&mut b).unwrap();
        }
        match write {
            1 => b.actor_mut(OP).set_attack_timing(5., None),
            2 => b.actor_mut(OP).start_attack_interval(),
            _ => {}
        }
        let iv = b.actors()[OP].interval();
        b.actor_mut(OP).put(simcore_engine::engine::Buff::new(
            "test:aspd",
            json!({"aspd": 100.}),
        ));
        assert!(
            (b.actors()[OP].interval() - iv / 2.).abs() < 1e-9,
            "{}",
            b.actors()[OP].interval()
        );
        let cd = row(&b, OP).0;
        assert!(
            (cd - want).abs() < 1e-9,
            "write {write}: {cd} (want {want})"
        );
    }
}

#[derive(Debug, Default)]
struct HookCalls(Vec<u32>);

// Run attack-start effects before locking targets. If the
// effects leave no targets, retry next tick without spending
// cooldown. Otherwise retain the resulting attack profile
// until impact without running those effects twice.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn attack_hooks_run_at_the_cast_and_a_cleared_cast_does_not_start() {
    let mut b = build(
        json!([spawn("enemy_1001_bigbo", 0., 1)]),
        Some(varkis()),
        None,
    );
    b.hooks_mut()
        .on_before_attack
        .on(0, false, |b, i, targets, _, _| {
            if i == OP {
                let tick = b.tick;
                let calls = &mut b.content_mut().get_or_default::<HookCalls>().0;
                calls.push(tick);
                if calls.len() == 1 {
                    targets.clear();
                }
            }
        });
    let calls = |b: &Battle| b.content().get::<HookCalls>().map_or(0, |c| c.0.len());
    for _ in 0..30 * 30 {
        support::step(&mut b).unwrap();
        if calls(&b) > 0 {
            break;
        }
    }
    assert_eq!(calls(&b), 1, "the hook never ran");
    let (cd, swing, attacks) = row(&b, OP);
    assert_eq!(
        (cd, swing.len(), attacks),
        (0., 0, 0),
        "cleared by the hook: no cast"
    );
    support::step(&mut b).unwrap();
    assert_eq!(calls(&b), 2, "tried again on the next tick");
    let (cd, swing, _) = row(&b, OP);
    assert!(
        (cd - 1.2).abs() < 1e-12 && swing.len() == 1,
        "the cast: {cd} {swing:?}"
    );
    for t in 1..=18 {
        support::step(&mut b).unwrap();
        assert_eq!(calls(&b), 2, "tick {t}: no hook at the strike");
    }
    assert_eq!(row(&b, OP).2, 1, "struck");
}

// Two locked targets die during wind-up while a third
// survives. A locked attack loses its strike and may
// cast again immediately. A reselecting attack can
// hit the third enemy on the scheduled strike frame.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn select_target_timing_reselects_at_the_strike() {
    for select in [0, 1] {
        let mut w = varkis();
        w["default"]["select"] = json!(select);
        let mut b = build(json!([spawn("enemy_1001_bigbo", 0., 3)]), Some(w), None);
        let alive = |b: &Battle| {
            b.actors()
                .iter()
                .filter(|a| a.is_alive() && a.key() == "enemy_1001_bigbo")
                .count()
        };
        for _ in 0..30 * 30 {
            support::step(&mut b).unwrap();
            if alive(&b) == 3 {
                break;
            }
        }
        // a fresh cast with both there (the cooldown jumps up)
        let mut prev = row(&b, OP).0;
        let mut cast = None;
        for _ in 0..30 * 30 {
            support::step(&mut b).unwrap();
            let (cd, swing, _) = row(&b, OP);
            if !swing.is_empty() && cd > prev + 1e-9 {
                cast = Some(swing.iter().map(|&j| j as usize - 1).collect::<Vec<_>>());
                break;
            }
            prev = cd;
        }
        let locked = cast.expect("no cast");
        assert_eq!(alive(&b), 3);
        let attacks0 = row(&b, OP).2;
        for &j in &locked {
            b.knock_out(j);
        }
        for _ in 0..18 {
            support::step(&mut b).unwrap();
        }
        let (cd, swing, attacks) = row(&b, OP);
        if select == 0 {
            assert_eq!(attacks, attacks0, "select 0: the target died, no attack");
            assert!(
                (cd - 1.2).abs() < 1e-12
                    && swing.len() == 1
                    && !locked.contains(&(swing[0] as usize - 1)),
                "select 0: recast {cd} {swing:?}"
            );
        } else {
            assert_eq!(attacks, attacks0 + 1, "select 1: the other one is hit");
            assert!((cd - 0.6).abs() < 1e-9, "select 1: {cd}");
        }
    }
}

#[derive(Debug, Default)]
struct EndCalls(Vec<u32>);

// Attack-end effects run exactly once. A
// normal attack ends after its recovery.
// Stun during wind-up ends it before the
// strike. Stun after the strike ends it
// on the interruption frame without a
// second event at the original end time.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_attack_end_hook_comes_when_the_cast_ends() {
    for stun_at in [None, Some(20), Some(5)] {
        let mut b = build(
            json!([spawn("enemy_1001_bigbo", 0., 1)]),
            Some(varkis()),
            None,
        );
        b.hooks_mut().on_attack_end.on(0, false, |b, i| {
            if i == OP {
                let tick = b.tick;
                b.content_mut().get_or_default::<EndCalls>().0.push(tick);
            }
        });
        let (_, cd) = until_cast(&mut b, |_| Some(OP), 30 * 30);
        assert!((cd - 1.2).abs() < 1e-12);
        // the hook sees the tick being run: the cast was in tick `cast`, the k-th step after it runs tick cast + k
        let cast = b.tick - 1;
        let attacks0 = row(&b, OP).2;
        let ends0 = b.content().get::<EndCalls>().map_or(0, |e| e.0.len());
        for k in 1..=36 {
            if stun_at == Some(k) {
                assert!(b.apply_status(None, OP, StatusEvent::new(Status::Stun, 0.1)));
            }
            support::step(&mut b).unwrap();
        }
        let ends: Vec<u32> = b
            .content()
            .get::<EndCalls>()
            .map_or(vec![], |e| e.0[ends0..].to_vec());
        let attacks = row(&b, OP).2 - attacks0;
        match stun_at {
            None => assert_eq!((ends, attacks), (vec![cast + 36], 1)),
            Some(20) => assert_eq!((ends, attacks), (vec![cast + 20], 1)),
            _ => assert_eq!((ends, attacks), (vec![cast + 5], 0)),
        }
    }
}

// The first attack in a sequence waits for its
// opening before the strike segment. Here the
// opener takes four frames and the strike another
// five. Consecutive attacks skip the opener and
// compute their speed from the shorter sequence.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn three_part_begin_only_on_the_first_attack_of_a_stay() {
    let w = json!({"default": {"T":1,"s":1,"event":4. / 30.,"wait":1,"mas":-1,"preDelay":0,"interrupt":0,"model":2,
        "three": {"begin":4. / 30.,"first":1,"end":0,"min":-1}}, "skills": {}});
    let mut b = build(json!([spawn("enemy_1001_bigbo", 0., 1)]), Some(w), None);
    let mut strikes = vec![];
    let (mut cast, mut prev_cd, mut prev_attacks) = (None::<u32>, row(&b, OP).0, 0);
    for t in 0..30 * 30 {
        if t == 50 {
            assert!(b.apply_status(None, OP, StatusEvent::new(Status::Stun, 0.5)));
        }
        support::step(&mut b).unwrap();
        let (cd, swing, attacks) = row(&b, OP);
        if !swing.is_empty() && cd > prev_cd + 1e-9 {
            cast = Some(b.tick);
        }
        if attacks > prev_attacks {
            strikes.push((b.tick, b.tick - cast.unwrap()));
        }
        (prev_cd, prev_attacks) = (cd, attacks);
    }
    // strikes: the first, a later one, then (stunned at tick 50, between them) a first again, then later ones
    let gaps: Vec<u32> = strikes.iter().map(|s| s.1).collect();
    assert!(gaps.len() >= 4, "{strikes:?}");
    assert_eq!(gaps[0], 9, "first attack: {strikes:?}");
    assert_eq!(gaps[1], 5, "a later attack: {strikes:?}");
    let k = strikes.iter().position(|s| s.0 > 50).unwrap();
    assert_eq!(gaps[k], 9, "the first after the stun: {strikes:?}");
    assert_eq!(gaps[k + 1], 5, "then later again: {strikes:?}");
}

// Branch's second skill changes her attack
// timing. After the opening quake, subsequent
// attacks use a 1.533333-second loop with
// a strike at 0.8 seconds before scaling.
// Supply that skill timing for this fixture.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn branch_s2_later_attacks_strike_on_skill_2_loop() {
    use simcore_engine::engine::{SkillActivation, SpGainOptions, SpSource};
    let mut spec = serde_json::from_str::<Value>(include_str!("../fixtures/two_lanes.json"))
        .unwrap()["spec"]
        .take();
    spec["version"] = support::pack().version().into();
    let mut data = crate::resolve(&spec);
    data["unit"]["units"][0][0]["definition"]["attackWindup"]["skills"]["skchr_branch_2"] = json!({"T":46. / 30.,"s":1,
        "event":0.8,"wait":1,"mas":1,"preDelay":0,"interrupt":0,"model":2,"clip":"Skill_2_Loop","select":1});
    let mut b = support::build(&spec, &data).unwrap();
    b.hooks_mut().on_battle_start.on(0, false, |b| {
        b.set_skill_trigger(0, simcore_model::combat::SkillTrigger::Never, None)
    });
    // wait for a target, then open S2
    let (_, _) = until_cast(&mut b, |_| Some(OP), 90 * 30);
    let cost = b.actors()[OP].skill_definition().unwrap().cost;
    b.gain_skill_points(OP, cost, SpSource::Talent, SpGainOptions::IGNORE_LOCK);
    assert!(b.activate_ready_skill(OP, SkillActivation::StoredCharge));
    let mut gaps = vec![];
    let (mut cast, mut prev_cd, mut prev_attacks) = (None::<u32>, row(&b, OP).0, row(&b, OP).2);
    for _ in 0..20 * 30 {
        support::step(&mut b).unwrap();
        if !b.actors()[OP].active {
            break;
        }
        let (cd, swing, attacks) = row(&b, OP);
        if !swing.is_empty() && cd > prev_cd + 1e-9 {
            cast = Some(b.tick);
        }
        if attacks > prev_attacks
            && let Some(c) = cast.take()
        {
            gaps.push(b.tick - c);
        }
        (prev_cd, prev_attacks) = (cd, attacks);
    }
    assert!(!gaps.is_empty(), "no attack under S2");
    assert!(gaps.iter().all(|&g| g == 25), "{gaps:?}");
}

// Disarming the operator during wind-up ends the
// attack immediately. The scheduled strike is lost and
// the cooldown keeps its progress. Casting resumes
// only after the disarm and cooldown have both ended.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn disarm_in_the_wind_up_interrupts_the_attack_and_keeps_the_cooldown() {
    let mut b = build(
        json!([spawn("enemy_1001_bigbo", 0., 1)]),
        Some(varkis()),
        None,
    );
    b.hooks_mut().on_attack_end.on(0, false, |b, i| {
        if i == OP {
            let tick = b.tick;
            b.content_mut().get_or_default::<EndCalls>().0.push(tick);
        }
    });
    let (_, cd) = until_cast(&mut b, |_| Some(OP), 30 * 30);
    assert!((cd - 1.2).abs() < 1e-12);
    let cast = b.tick - 1;
    let attacks0 = row(&b, OP).2;
    for k in 1..=18 {
        if k == 5 {
            assert!(b.apply_status(None, OP, StatusEvent::new(Status::Disarm, 0.2)));
        }
        support::step(&mut b).unwrap();
    }
    let (cd, swing, attacks) = row(&b, OP);
    assert_eq!(attacks, attacks0, "no strike while disarmed");
    assert!(swing.is_empty());
    assert!(
        (cd - 0.6).abs() < 1e-9,
        "the cooldown keeps its progress: {cd}"
    );
    let ends = b
        .content()
        .get::<EndCalls>()
        .map_or(vec![], |e| e.0.clone());
    assert_eq!(ends.last(), Some(&(cast + 5)), "{ends:?}");
    // the next cast: when the cooldown is over (+36), seen on the frame after
    let (t, cd) = until_cast(&mut b, |_| Some(OP), 60);
    assert!((cd - 1.2).abs() < 1e-12);
    assert_eq!(cast + 18 + t, cast + 37);
}

#[derive(Debug, Default)]
struct EndStates(Vec<bool>);

// An interruption after the strike ends the attack state too. varkis strikes 18 ticks after its cast
// (its attack state would run to +36); a disarm, or a stun, applied before the 19th step ends the cast there: the
// attack-end hook sees the unit out of its attack state, and so does the tick after it.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_interruption_after_the_strike_ends_the_attack_state() {
    for status in [Status::Disarm, Status::Stun] {
        let mut b = build(
            json!([spawn("enemy_1001_bigbo", 0., 1)]),
            Some(varkis()),
            None,
        );
        b.hooks_mut().on_attack_end.on(0, false, |b, i| {
            if i == OP {
                let now = b.time();
                let in_state = b.actors()[i].in_attack_state(now);
                b.content_mut()
                    .get_or_default::<EndStates>()
                    .0
                    .push(in_state);
            }
        });
        let _ = until_cast(&mut b, |_| Some(OP), 30 * 30);
        let attacks0 = row(&b, OP).2;
        for _ in 0..18 {
            support::step(&mut b).unwrap();
        }
        assert_eq!(row(&b, OP).2, attacks0 + 1, "struck");
        assert!(
            b.actors()[OP].in_attack_state(b.time()),
            "the rest of the cast"
        );
        assert!(b.apply_status(None, OP, StatusEvent::new(status, 0.2)));
        support::step(&mut b).unwrap();
        let seen = b
            .content()
            .get::<EndStates>()
            .map_or(vec![], |e| e.0.clone());
        assert_eq!(
            seen,
            [false],
            "{status:?}: the hook saw the attack state over"
        );
        assert!(
            !b.actors()[OP].in_attack_state(b.time()),
            "{status:?}: out of the attack state"
        );
    }
}

// Removing the speed bonus partway through a
// three-part attack doubles its interval. A
// segment already playing keeps its current
// rate unless configured to slow down immediately.
// The two cases therefore strike on different
// frames despite identical speed at the end.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn three_part_slower_interval_with_fix_moves_the_strike() {
    for (fix, want) in [(0, 10), (1, 15)] {
        let w = json!({"default": {"T":1,"s":1,"event":0.4,"wait":1,"mas":1,"preDelay":0,"interrupt":0,"model":2,
            "three": {"begin":0.2,"first":1,"end":0,"min":-1,"fix":fix}}, "skills": {}});
        let mut b = build(json!([spawn("enemy_1001_bigbo", 0., 1)]), Some(w), None);
        b.actor_mut(OP).put(simcore_engine::engine::Buff::new(
            "test:aspd",
            json!({"aspd": 100.}),
        ));
        let _ = until_cast(&mut b, |_| Some(OP), 30 * 30);
        let attacks0 = row(&b, OP).2;
        let mut strike = None;
        for k in 1..=30 {
            if k == 4 {
                b.actor_mut(OP).remove("test:aspd");
            }
            support::step(&mut b).unwrap();
            if strike.is_none() && row(&b, OP).2 > attacks0 {
                strike = Some(k);
            }
        }
        assert_eq!(strike, Some(want), "fix {fix}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_interruptible_windup_releases_its_dead_target_before_the_strike() {
    let mut timing = varkis();
    timing["default"]["interrupt"] = json!(1);
    let mut b = build(
        json!([spawn("enemy_1001_bigbo", 0., 1)]),
        Some(timing),
        None,
    );
    until_cast(&mut b, |_| Some(OP), 30 * 30);
    let target = row(&b, OP).1[0] as usize - 1;
    b.kill_wave_actor(target, None);
    support::step(&mut b).unwrap();
    let (_, locked, attacks) = row(&b, OP);
    assert!(locked.is_empty());
    assert_eq!(attacks, 0);
}
