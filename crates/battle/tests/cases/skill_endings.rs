// What a skill still does once it, or its last mode, is over.
use crate::spell_field::{build, cast, enemy, setup, spec, step};
use crate::support;

use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff, Flag};
use simcore_model::combat::DamageType;

fn scene(chess: &str, skill: usize, col: i32) -> Battle {
    let mut b = setup(support::pack(), Some((chess, skill)), &["enemy_1007_slime"], col, |_| {});
    step(&mut b, 80);
    cast(&mut b);
    b
}

#[derive(Debug, Default)]
struct Bursts(Vec<u32>);

fn hold(b: &mut Battle, flags: Value, seconds: f64) {
    let mut buff = Buff::new("test:hold", Value::Null);
    buff.left = seconds;
    buff.flags = flags;
    b.actor_mut(0).put(buff);
}

/// Frames from Czerny's second skill to her closing burst, held for `seconds` from a frame on.
fn czerny(held: Option<(usize, Value, f64)>) -> Vec<u32> {
    let mut b = scene("chess_char_3_01_a", 1, 4);
    let start = (b.time() * 30.).round() as u32;
    b.hooks_mut().on_damage_landing.on(0, false, |b, _, d, _| {
        if d.source == Some(0) && d.kind == DamageType::Arts && d.tags.contains(&"skill") {
            let now = (b.time() * 30.).round() as u32;
            b.content_mut().get_or_default::<Bursts>().0.push(now);
        }
    });
    for frame in 0..600 {
        if let Some((at, flags, seconds)) = &held
            && *at == frame
        {
            hold(&mut b, flags.clone(), *seconds);
        }
        step(&mut b, 1);
    }
    b.content().get::<Bursts>().map_or_else(Vec::new, |t| t.0.iter().map(|t| t - start).collect())
}

// The last part starts 18.6 s in (frame 558) and the closing burst strikes 0.5 s later. A stun between the two leaves
// the burst alone.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn czernys_closing_burst_strikes_half_a_second_into_its_own_cast() {
    assert_eq!(czerny(None), [573]);
    assert_eq!(czerny(Some((565, json!({"stun":true}), 0.2))), [573]);
    assert_eq!(czerny(Some((565, json!({"stun":true}), 1.))), [573]);
}

// Stunned or disarmed as the last part starts, she never bursts, however soon the control ends.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn czernys_closing_burst_needs_her_able_to_attack_as_it_starts() {
    assert!(czerny(Some((550, json!({"stun":true}), 0.4))).is_empty());
    assert!(czerny(Some((550, json!({"disarm":true}), 0.4))).is_empty());
    assert_eq!(czerny(Some((560, json!({"disarm":true}), 1.))), [573]);
}

// She stays aloft, and does not attack, until the landing is over.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn angelina_stays_aloft_for_the_second_she_lands_in() {
    let mut b = scene("char_1015_aglna2", 2, 4);
    step(&mut b, 60);
    assert!(b.actors()[0].flag(Flag::Liftoff));
    b.stop_skill(0);
    let mut landing = 0;
    while b.actors()[0].flag(Flag::Liftoff) {
        assert!(b.actors()[0].flag(Flag::Disarm));
        step(&mut b, 1);
        landing += 1;
    }
    assert!((29..=31).contains(&landing), "{landing}");
    assert!(!b.actors()[0].flag(Flag::Disarm));
}

/// Frames from the cast of Gladiia's third skill.
#[derive(Debug, Default)]
struct Net {
    /// The tornado's hits.
    hits: Vec<u32>,
    /// The frame of the cast.
    start: u32,
    /// The net's pull.
    pulled: Option<u32>,
    /// The skill's end, her first strike and her first SP after the cast.
    ended: u32,
    struck: u32,
    sp: u32,
}

/// What the skill does while `at` runs before each frame.
fn net(mut b: Battle, mut at: impl FnMut(&mut Battle, u32)) -> Net {
    let wait = (80. / 30. / b.dt()).round() as usize;
    step(&mut b, wait);
    cast(&mut b);
    let foe = enemy(&b);
    let start = (b.time() / b.dt()).round() as u32;
    b.content_mut().get_or_default::<Net>().start = start;
    b.hooks_mut().on_damage_landing.on(0, false, |b, _, d, _| {
        let now = (b.time() / b.dt()).round() as u32;
        let net = b.content_mut().get_or_default::<Net>();
        let now = now - net.start;
        if d.source == Some(0) && d.kind == DamageType::Phys && net.struck == 0 && now > 1 {
            net.struck = now;
        }
        if d.source == Some(0) && d.kind == DamageType::Arts && d.amount > 100. {
            net.hits.push(now);
        }
    });
    let mut x = b.actors()[foe].position().0;
    for frame in 1..=450 {
        at(&mut b, frame);
        step(&mut b, 1);
        let now = b.actors()[foe].position().0;
        let gladiia = &b.actors()[0];
        let (active, sp) = (gladiia.active, gladiia.skill_points());
        let net = b.content_mut().get_or_default::<Net>();
        if net.pulled.is_none() && x - now > 0.01 {
            net.pulled = Some(frame);
        }
        if net.ended == 0 && !active {
            net.ended = frame;
        }
        if net.sp == 0 && sp > 0. {
            net.sp = frame;
        }
        x = now;
    }
    std::mem::take(b.content_mut().get_or_default::<Net>())
}

fn gladiia(at: impl FnMut(&mut Battle, u32)) -> Net {
    let slime = ["enemy_1007_slime"];
    net(setup(support::pack(), Some(("chess_char_5_09_a", 2)), &slime, 5, |_| {}), at)
}

fn faster(b: &mut Battle) {
    b.actor_mut(0).put(Buff::new("test:fast", json!({"aspd":100.})));
}

// The tornado comes with the cast, whatever the attack speed; it pulls seven times, the last without damage.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gladiias_tornado_comes_with_the_cast() {
    assert_eq!(gladiia(|_, _| {}).hits, [0, 45, 90, 135, 180, 225]);
    let mut b = setup(
        support::pack(), Some(("chess_char_5_09_a", 2)), &["enemy_1007_slime"], 5, |_| {},
    );
    faster(&mut b);
    assert_eq!(net(b, |_, _| {}).hits, [0, 45, 90, 135, 180, 225]);
}

// The opening takes 15 frames, the channel 1 + 240, the throw comes 12 frames in and the net closes 9 later. Twice the
// attack speed halves the throw's wind-up.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gladiias_net_is_thrown_at_her_attack_speed() {
    assert_eq!(gladiia(|_, _| {}).pulled, Some(279));
    let fast = gladiia(|b, frame| {
        if frame == 200 {
            faster(b);
        }
    });
    assert_eq!(fast.pulled, Some(273));
}

// The same steps on the leader fight's frame: 10 + 1 + 160 + 8 + 6.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gladiias_net_keeps_its_seconds_on_the_longer_frame() {
    let mut spec = spec(Some(("chess_char_5_09_a", 2)), &["enemy_1007_slime"], 5);
    spec["stageId"] = json!("act3autochess_m01");
    spec["kind"] = json!("boss");
    spec["round"] = json!(14);
    spec["rect"] = json!({"r0":0,"r1":5,"c0":0,"c1":20});
    spec["boss"] = json!({"poolMax":99_600_000,"poolHp":99_600_000});
    spec["players"][0]["units"][0]["row"] = json!(3);
    spec["players"][0]["units"][0]["col"] = json!(8);
    spec["routes"] = json!([{"motion":"WALK","start":[3,10],"end":[3,7],"steps":[]}]);
    let b = build(support::pack(), spec, |_| {});
    assert_eq!(b.dt(), 0.05);
    assert_eq!(net(b, |_, _| {}).pulled, Some(187));
}

// The skill lasts two attack intervals and 8 s, 11.6 s: neither an attack nor SP comes before.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gladiia_neither_attacks_nor_recovers_sp_until_the_net_is_gone() {
    let plain = gladiia(|_, _| {});
    assert_eq!(plain.ended, 348);
    assert!(plain.struck > 348 && plain.sp >= 348, "{plain:?}");
    let fast = gladiia(|b, frame| {
        if frame == 1 {
            faster(b);
        }
    });
    assert_eq!(fast.ended, 348);
    assert!(fast.struck > 348 && fast.sp >= 348, "{fast:?}");
}

// She has to be able to attack as the throw starts (frame 256). A stun that is over by then stops nothing.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gladiias_net_needs_her_able_to_attack_as_it_starts() {
    let held = |from: u32, flags: Value, seconds: f64| {
        gladiia(move |b, frame| {
            if frame == from {
                hold(b, flags.clone(), seconds);
            }
        })
        .pulled
    };
    assert_eq!(held(250, json!({"stun":true}), 0.4), None);
    assert_eq!(held(250, json!({"disarm":true}), 0.4), None);
    assert_eq!(held(5, json!({"stun":true}), 1.), Some(279));
    assert_eq!(held(200, json!({"stun":true}), 1.), Some(279));
    assert_eq!(held(258, json!({"disarm":true}), 1.), Some(279));
}

// After a stun in the wind-up the clip plays anew, the attack interval bounding the wait; a net in the air closes all
// the same.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_stun_puts_gladiias_throw_off() {
    let stunned = |from: u32, seconds: f64| {
        gladiia(move |b, frame| {
            if frame == from {
                hold(b, json!({"stun":true}), seconds);
            }
        })
    };
    assert_eq!(stunned(261, 0.5).pulled, Some(293));
    let long = stunned(261, 4.);
    // The cast waits 1 s for a net that is gone as it leaves, less than the sequence lasts.
    assert_eq!((long.pulled, long.ended), (None, 348));
    assert_eq!(stunned(270, 1.).pulled, None);
    let silenced = gladiia(|b, frame| {
        if frame == 270 {
            hold(b, json!({"silence":true}), 1.);
        }
    });
    assert_eq!(silenced.pulled, None);
}
