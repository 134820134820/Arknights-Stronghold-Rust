// Measure the time from the start
// of a normal attack to its first
// strike. An enemy walks into
// the operator and attacks its
// blocker. Supply the timing
// record for each case and derive
// the expected frame from clip
// length, attack interval,
// playback speed and either the
// strike event or a fixed wind-up.
use crate::attack_field::{
    board_spec, build_board, cast, defender, field as operator_field, op, step,
};
use crate::support;

use serde_json::{Value, json};
use simcore_engine::engine::Battle;

const DT: f64 = 1. / 30.;

fn field(key: &str) -> (Value, Value) {
    let spawns = json!([{"time": 0, "enemyKey": key, "count": 1, "interval": 1, "routeIndex": 0}]);
    let mut spec = crate::base_spec();
    spec["spawns"] = spawns;
    let data = crate::resolve(&spec);
    (spec, data)
}

/// The first swing of `key`: (the cooldown it starts with = the wind-up, ticks from the swing start to the strike, the
/// attack interval). `timing` is injected as the wave definition's attackTiming (Null: none).
fn first_swing(key: &str, timing: Value) -> (f64, u64, f64) {
    let (spec, mut data) = field(key);
    assert!(
        data["wave"][key].is_object(),
        "no wave definition for {key}"
    );
    data["wave"][key]["attackTiming"] = timing;
    let mut b = support::build(&spec, &data).unwrap();
    let find = |b: &Battle| {
        b.actors()
            .iter()
            .position(|a| a.is_alive() && a.key() == key)
    };
    let mut prev = 0.;
    let mut start = None;
    for tick in 1..=(60 * 30u64) {
        support::step(&mut b).unwrap();
        let Some(i) = find(&b) else { continue };
        let a = &b.actors()[i];
        let cd = a.attack_cooldown();
        match start {
            None if prev == 0. && cd > 0. => start = Some((cd, tick)),
            Some((wind, t0)) if cd > prev + 1e-9 => return (wind, tick - t0, a.interval()),
            _ => {}
        }
        prev = cd;
    }
    panic!("{key}: no strike");
}

fn frames(wind: f64) -> u64 {
    // Count the frames in a wind-up with a tolerance of 1e-9 seconds.
    let (mut cd, mut n) = (wind, 0);
    while cd - DT > 1e-9 {
        cd -= DT;
        n += 1;
    }
    n + 1
}

// A six-second interval stretches the
// 1.9-second swing by at most 1.1.
// The hit at 0.733333 seconds therefore
// moves to about 0.807 seconds, or
// 25 ticks after the cast begins.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn bigbo_strikes_at_its_attack2_event_stretched_by_1_1() {
    let timing =
        json!({"T":1.9,"s":1,"event":22. / 30.,"wait":1,"mas":1.1,"preDelay":0,"clip":"Attack2"});
    let (wind, ticks, iv) = first_swing("enemy_1001_bigbo", timing);
    assert!((iv - 6.).abs() < 1e-12, "{iv}");
    assert!((wind - f64::from(1.1_f32) * 22. / 30.).abs() < 1e-9, "{wind}");
    assert_eq!(ticks, 25);
    assert_eq!(ticks, frames(1.1 * 22. / 30.));
    let (old, old_ticks, _) = first_swing("enemy_1001_bigbo", Value::Null);
    assert!((old - 0.167).abs() < 1e-12, "{old}");
    assert_eq!(old_ticks, 6);
}

// Without a scale cap the
// 1.066667-second swing fills the
// 1.5-second interval. Its strike
// moves to 0.65625 seconds, or tick 20.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cbgpro_uncapped_clip_stretches_to_its_interval() {
    let timing =
        json!({"T":32. / 30.,"s":1,"event":14. / 30.,"wait":1,"mas":-1,"preDelay":0,"clip":"Attack"});
    let (wind, ticks, iv) = first_swing("enemy_1325_cbgpro", timing);
    assert!((iv - 1.5).abs() < 1e-12, "{iv}");
    let scale = 1.5_f32 / (32. / 30.);
    assert!((wind - f64::from(scale) * 14. / 30.).abs() < 1e-12, "{wind}");
    assert!((wind - 0.65625).abs() < 1e-6, "{wind}");
    assert_eq!(ticks, 20);
}

// Playback at 1.4 times base speed
// puts the 0.533333-second strike
// at about 0.381 seconds. The
// expected hit is on tick 12.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn duskls_strike_follows_its_animator_speed() {
    let timing = json!({"T":1.5,"s":1.399999976158142,"event":16. / 30.,"wait":1,"mas":1,"preDelay":0,"clip":"Attack"});
    let (wind, ticks, _) = first_swing("enemy_1288_duskls", timing);
    assert!(
        (wind - 16. / 30. / 1.399999976158142).abs() < 1e-12,
        "{wind}"
    );
    assert!((wind - 0.380952).abs() < 1e-6, "{wind}");
    assert_eq!(ticks, 12);
    let t = simcore_engine::wave_content::AttackTiming {
        t: 1.5,
        s: 1.399999976158142,
        event: Some(16. / 30.),
        follow: [None; 2],
        trigger_delta: None,
        mode_volley: None,
        from_animation: false,
        whole_interval: false,
        wait: true,
        max_scale: 1.,
        pre_delay: 0.,
        min_post_delay: 0.,
        cycle: false,
        group: false,
        projectile: None,
        bound: false,
        shot_wait: Default::default(),
        no_target: false,
        close: false,
        interrupt: false,
        back: None,
        down: None,
        channel: None,
        pick: [None; 3],
        select: 0,
        aim: Default::default(),
        three: None,
        reload: None,
        slowed: true,
        later: None,
    };
    let (strike, cast) = t.swing(2., 1.);
    assert!((cast - 1.5 / 1.399999976158142).abs() < 1e-12, "{cast}");
    assert!((cast - strike - 0.690476).abs() < 1e-6, "{}", cast - strike);
}

// A 1.7-second interval compresses
// the 2.5-second swing by a factor of
// 0.68. The strike lands on tick ten.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn bslime_clip_longer_than_its_interval_plays_faster() {
    let timing =
        json!({"T":2.5,"s":1,"event":14. / 30.,"wait":1,"mas":1,"preDelay":0,"clip":"Attack"});
    let (wind, ticks, iv) = first_swing("enemy_1021_bslime", timing);
    assert!((iv - 1.7).abs() < 1e-12, "{iv}");
    assert!((wind - f64::from(1.7_f32 / 2.5) * 14. / 30.).abs() < 1e-12, "{wind}");
    assert_eq!(ticks, 10);
}

// This attack has a fixed wind-up.
// Its unscaled 0.63-second delay rounds
// to 19 frames regardless of the
// timing of the animation's hit event.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn balloon_timer_strike_at_its_pre_delay() {
    let timing =
        json!({"T":40. / 30.,"s":1,"event":0.7,"wait":0,"mas":1,"preDelay":0.63,"clip":"Attack"});
    let (wind, ticks, _) = first_swing("enemy_2004_balloon", timing);
    assert!((wind - 0.63).abs() < 1e-12, "{wind}");
    assert_eq!(ticks, 19);
}

// Compare the first strike with later strikes in an
// uninterrupted attack sequence. At attack speed 100
// the opener shares the timing scale with the strike
// segment and is skipped on subsequent attacks.
#[test]
fn three_part_attacks_open_only_the_first_strike() {
    let rec = |a: f64, tb: f64, to: f64, e: f64| {
        simcore_engine::wave_content::attack_timing_record(&json!({"T": to, "s": 1, "event": e, "wait": 1, "mas": -1,
            "preDelay": 0, "interrupt": 0, "model": 2, "three": {"begin": tb, "first": 1, "end": 0, "min": -1, "fix": 0}}))
        .map(|t| (a, t))
        .unwrap()
    };
    for (name, (a, t), first, later) in [
        ("angel2", rec(1.3, 4. / 30., 40. / 30., 8. / 30.), 12, 8),
        ("kalts2", rec(2.85, 10. / 30., 3., 0.6), 25, 18),
        ("nian", rec(1.5, 0.5, 1.5, 0.1), 14, 4),
        ("bpipe", rec(1., 5. / 30., 25. / 30., 8. / 30.), 14, 10),
        ("saga", rec(1.05, 4. / 30., 1., 4. / 30.), 8, 5),
        ("ray Attack", rec(1.6, 0.2, 1.6, 11. / 30.), 15, 12),
    ] {
        assert_eq!(
            t.strike_ticks(simcore_engine::engine::Frame::FIELD, a, 1.),
            first,
            "{name} first"
        );
        assert_eq!(
            t.continued()
                .strike_ticks(simcore_engine::engine::Frame::FIELD, a, 1.),
            later,
            "{name} later"
        );
        // one cast = the interval
        assert_eq!(t.swing(a, 1.).1, a, "{name} cast");
    }
}

// Closure's third skill uses a half-second
// attack with no opening segment. At the specified
// interval its strike segment plays at 1.08
// times base speed and hits on the fourth step.
#[test]
fn closur_s3_attacks_on_its_mode_2_clip() {
    let t = simcore_engine::wave_content::attack_timing_record(&json!({"T": 0.5, "s": 1, "event": 4. / 30., "wait": 1,
        "mas": 1, "preDelay": 0, "interrupt": 0, "model": 2, "three": {"begin": 0, "first": 0, "end": 0, "min": -1, "fix": 1}}))
    .unwrap();
    assert_eq!(
        t.strike_ticks(simcore_engine::engine::Frame::FIELD, 0.462963, 1.),
        4
    );
}

#[derive(Debug, Default)]
pub(super) struct ReleaseFrames {
    pub(super) start: Option<f64>,
    pub(super) release: Option<f64>,
}

pub(super) fn trace_release(b: &mut Battle) {
    b.actor_mut(0)
        .content_mut()
        .insert(ReleaseFrames::default());
    b.hooks_mut()
        .on_before_attack
        .on(0, false, |b, i, _, _, _| {
            if i == 0 {
                let now = b.time();
                b.actor_mut(0)
                    .content_mut()
                    .get_or_default::<ReleaseFrames>()
                    .start
                    .get_or_insert(now);
            }
        });
    b.hooks_mut().on_attack.on(0, false, |b, i, _, _, _| {
        if i == 0 {
            let now = b.time();
            b.actor_mut(0)
                .content_mut()
                .get_or_default::<ReleaseFrames>()
                .release
                .get_or_insert(now);
        }
    });
}

pub(super) fn release_frames(b: &Battle) -> &ReleaseFrames {
    b.actors()[0].content().get::<ReleaseFrames>().unwrap()
}

fn late_target(id: &str, skill: usize, active: bool) -> Battle {
    let mut b = operator_field(vec![op(id, skill, 6)], 14, 1);
    if active {
        cast(&mut b);
        step(&mut b, 50);
        assert!(b.actors()[0].active);
    }
    let j = b.actors().iter().position(|a| a.is_enemy()).unwrap();
    trace_release(&mut b);
    b.reposition_enemy(j, (8., 9.));
    b
}

fn release_delay(mut b: Battle) -> i32 {
    for _ in 0..100 {
        step(&mut b, 1);
        if let Some(t) = release_frames(&b).release {
            return ((t - release_frames(&b).start.unwrap()) * 30.).round() as i32;
        }
    }
    panic!("no release: {:?}", release_frames(&b))
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mantra_waits_for_fixed_delay() {
    let id = "chess_char_6_09_b";
    assert!(release_delay(late_target(id, 1, false)) > 0);
    assert_eq!(release_delay(late_target(id, 1, true)), 21);
    let mut fast = late_target(id, 1, true);
    fast.actor_mut(0).put(simcore_engine::engine::Buff::new(
        "fast",
        json!({"aspd":400.}),
    ));
    let expected = (fast.actors()[0].interval() * 30.).round() as i32;
    assert!(expected < 21);
    assert_eq!(release_delay(fast), expected);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn glassb_waits_for_fixed_delay() {
    let id = "chess_char_2_20_b";
    assert!(release_delay(late_target(id, 1, false)) > 0);
    assert_eq!(release_delay(late_target(id, 1, true)), 15);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn dusk_waits_for_fixed_delay() {
    let id = "chess_char_6_17_b";
    assert!(release_delay(late_target(id, 1, false)) > 0);
    assert_eq!(release_delay(late_target(id, 1, true)), 15);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn melee_spell_waits_for_fixed_delay_then_hits_without_a_projectile() {
    for (id, skill) in [
        ("chess_char_6_17_b", 1),
        ("chess_char_3_09_b", 0),
        ("chess_char_3_09_b", 1),
    ] {
        let mut b = late_target(id, skill, true);
        let j = b.actors().iter().position(|a| a.is_enemy()).unwrap();
        let hp = b.actors()[j].hp();
        for _ in 0..60 {
            step(&mut b, 1);
            if let Some(t) = release_frames(&b).release {
                let delay = ((t - release_frames(&b).start.unwrap()) * 30.).round();
                assert_eq!(delay, 15., "skill {skill}");
                assert!(b.actors()[j].hp() < hp);
                break;
            }
            assert_eq!(b.actors()[j].hp(), hp);
        }
        assert!(release_frames(&b).release.is_some());
    }
    assert!(release_delay(late_target("chess_char_3_09_b", 1, false)) > 0);
}

fn bubble(b: &Battle, i: usize) -> bool {
    b.actors()[i]
        .buffs()
        .iter()
        .any(|f| f.key == "haruka:bubble")
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn haruka_idle_shield_waits_for_attack_event() {
    let mut b = build_board(board_spec(
        vec![op("chess_char_6_11_b", 1, 6)],
        "enemy_1007_slime",
        14,
        1,
    ));
    trace_release(&mut b);
    step(&mut b, 1);
    assert!(!bubble(&b, 0));
    step(&mut b, 12);
    assert!(!bubble(&b, 0));
    step(&mut b, 5);
    assert!(bubble(&b, 0));
    assert!(release_frames(&b).release.is_none());

    let mut b = build_board(board_spec(
        vec![op("chess_char_6_11_b", 1, 6)],
        "enemy_1007_slime",
        14,
        1,
    ));
    step(&mut b, 6);
    b.interrupt_attack(0);
    step(&mut b, 12);
    assert!(!bubble(&b, 0));
}

// Measure from the start hook to release, including event delivery.
// The heal projectile still has to travel after release.
fn haruka_heal(skill: usize, expected: i32) {
    let mut b = operator_field(vec![op("chess_char_6_11_b", skill, 6), defender(7)], 14, 1);
    cast(&mut b);
    step(&mut b, 48);
    // Start from a ready skill attack, with no shield-only cast in progress.
    b.interrupt_attack(0);
    b.actor_mut(0).restart_attack(false);
    b.actor_mut(1).remove("haruka:bubble");
    b.lose_hp(1, 900., None, &[]);
    let hp = b.actors()[1].hp();
    trace_release(&mut b);
    for _ in 0..150 {
        step(&mut b, 1);
        if let Some(t) = release_frames(&b).release {
            let f = ((t - release_frames(&b).start.unwrap()) * 30.).round() as i32;
            assert_eq!(f, expected, "skill {skill}");
            assert!(bubble(&b, 1));
            assert_eq!(b.actors()[1].hp(), hp);
            step(&mut b, 5);
            assert!(b.actors()[1].hp() > hp);
            return;
        }
        assert!(
            !bubble(&b, 1),
            "time={} {:?} interval={}",
            b.time(),
            release_frames(&b),
            b.actors()[0].interval()
        );
        assert_eq!(b.actors()[1].hp(), hp);
    }
    panic!("no heal: {:?}", release_frames(&b))
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn haruka_s1_waits_for_heal_event() {
    // The heal comes 0.2 s in, scaled by the skill's +45 ASPD.
    haruka_heal(0, 5);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn haruka_s2_waits_for_heal_event() {
    haruka_heal(1, 17);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn haruka_normal_attack_waits_for_event() {
    let delay = release_delay(late_target("chess_char_6_11_b", 1, false));
    assert_eq!(delay, 16);
}

/// Frames between the attacks of an enemy whose clip lasts `clip` seconds, at an interval of `interval`; `free`: it
/// shoots past an operator who cannot block it.
fn spacing(clip: f64, interval: f64, group: bool, free: bool) -> u32 {
    const KEY: &str = "enemy_1158_divman";
    let mut spec = board_spec(vec![defender(3)], KEY, 5, 1);
    spec["enemyOverrides"][KEY]["stats"]["atk"] = json!(1);
    let mut data = crate::resolve(&spec);
    data["wave"][KEY]["attackTiming"] = json!({"T": clip, "s": 1., "event": 0.2, "wait": 1, "mas": 1., "preDelay": 0.,
        "interrupt": 0, "model": 2, "group": u8::from(group)});
    let mut b = support::build(&spec, &data).unwrap();
    let mut starts = vec![];
    let mut enemy = None;
    let mut last = 0.;
    for tick in 0..60 * 30 {
        support::step(&mut b).unwrap();
        if enemy.is_none() {
            let Some(i) = b.actors().iter().position(|a| a.is_enemy()) else { continue };
            b.actor_mut(i).replace_base_attack_interval(interval);
            let mut hold = simcore_engine::engine::Buff::new("test:hold", Value::Null);
            hold.persist = true;
            hold.flags = json!({"noMove": free, "unblockable": free, "silence": true});
            b.actor_mut(i).put(hold);
            let (x, y) = b.actors()[0].position();
            b.actor_mut(i).set_position((x + 0.3, y));
            enemy = Some(i);
        }
        let i = enemy.unwrap();
        let a = &b.actors()[i];
        let cd = a.attack_cooldown();
        if cd > last {
            assert!(starts.is_empty() || a.blocker().is_none() == free, "{tick} {:?}", a.position());
            starts.push(tick);
        }
        last = cd;
        if starts.len() == 4 {
            break;
        }
    }
    assert!(starts.windows(2).skip(1).all(|w| w[1] - w[0] == starts[2] - starts[1]), "{starts:?}");
    starts[2] - starts[1]
}

// The next attack comes on the frame after the cooldown runs out, or on the frame the clip ends if it fills the
// interval, to the nearest frame. A group of attacks keeps a remainder below half a frame.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_next_attack_waits_for_the_cooldown_and_a_frame_unless_the_clip_fills_the_interval() {
    let blocked = |clip, interval, group| spacing(clip, interval, group, false);
    assert_eq!(blocked(0.8, 1., false), 31);
    assert_eq!(blocked(0.8, 1.01, false), 32);
    assert_eq!(blocked(2., 1., false), 30);
    assert_eq!(blocked(2., 1.01, false), 30);
    assert_eq!(blocked(2., 1.02, false), 31);
    assert_eq!(blocked(2., 1., true), 30);
    assert_eq!(blocked(2., 1.01, true), 32);
    assert_eq!(blocked(2., 1.02, true), 31);
}

// An enemy that nobody blocks looks for its next target two frames after its clip at the earliest.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_unblocked_enemy_goes_through_move_between_attacks() {
    let free = |clip, interval| spacing(clip, interval, false, true);
    assert_eq!(free(0.8, 1.), 31);
    assert_eq!(free(29. / 30., 1.), 31);
    assert_eq!(free(2., 1.), 32);
    assert_eq!(free(2., 1.02), 33);
}

// Clips at their own speed that strike on a whole frame: ten steps of a thirtieth reach a third of a second in 32-bit
// floats, and the eleventh passes it.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_event_on_a_whole_frame_is_passed_on_the_next() {
    for (id, frame) in [("char_017_huang", 11), ("char_136_hsguma", 11), ("char_134_ifrit", 11), ("chess_char_5_09_a", 18)] {
        let b = operator_field(vec![op(id, 0, 6)], 14, 1);
        let timing = b.actors()[0].unit_content().unwrap().attack_windup.as_ref().unwrap().default.unwrap();
        assert_eq!(timing.strike_ticks(simcore_engine::engine::Frame::FIELD, timing.t, 1.), frame, "{id}");
    }
}
