use crate::combat_events::{OP, SLIME, TOCKA, field, pin, strikes, until};
use crate::support;
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff, SpGainOptions, SpSource};

#[derive(Debug, Default)]
struct Attacks(Vec<(f64, usize, bool)>);

fn record_attacks(b: &mut Battle) {
    b.hooks_mut()
        .on_attack
        .on(1000, false, |b, i, _, is_skill, _| {
            let now = b.time();
            b.content_mut()
                .get_or_default::<Attacks>()
                .0
                .push((now, i, is_skill));
        });
}

#[derive(Debug, Default)]
struct Casts(Vec<(f64, usize)>);

/// Fill unit `i`'s SP and let it cast on its own; the time of the cast (its skill start).
fn cast_soon(b: &mut Battle, i: usize) -> f64 {
    b.hooks_mut().on_skill_start.on(1000, false, |b, u, _| {
        let now = b.time();
        b.content_mut().get_or_default::<Casts>().0.push((now, u));
    });
    b.gain_skill_points(i, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    loop {
        if let Some(&(t, _)) = b
            .content()
            .get::<Casts>()
            .and_then(|c| c.0.iter().find(|c| c.1 == i))
        {
            return t;
        }
        assert!(
            b.time() < 30. && b.fault().is_none(),
            "no cast by {} ({:?})",
            b.time(),
            b.fault()
        );
        support::step(b).unwrap();
    }
}

const BGSNOW: &str = "chess_char_5_23_a";

// The skill holds the normal attack for its 1.6 s clip, but not its own shot, which goes off inside the
// clip at 0.533 s, not after it.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_skill_state_cast_strikes_its_skill_attack_on_its_spell() {
    let pack = support::pack();
    let mut b = field(pack, &[(BGSNOW, 9, 6)], SLIME, 1, false);
    let e = pin(&mut b, SLIME, (9., 8.));
    assert_eq!(
        b.actors()[0]
            .unit_content()
            .unwrap()
            .skill
            .as_ref()
            .unwrap()
            .id,
        "skchr_bgsnow_2"
    );
    record_attacks(&mut b);
    strikes(&mut b, 0, e, 1, 30.);
    let cast = cast_soon(&mut b, 0);
    assert!(b.actors()[0].in_skill_state());
    let mut hold_end = None;
    while b.time() < cast + 3. {
        support::step(&mut b).unwrap();
        if hold_end.is_none() && !b.actors()[0].in_skill_state() {
            hold_end = Some(b.time());
        }
    }
    let hold_end = hold_end.expect("still in SKILL");
    let shot = b
        .content()
        .get::<Attacks>()
        .unwrap()
        .0
        .iter()
        .find(|&&(t, i, skill)| i == 0 && skill && t >= cast - 1e-9)
        .map(|a| a.0);
    let shot = shot.expect("no skill shot");
    assert!(
        shot < hold_end - 1e-9,
        "the skill shot at {shot}, the SKILL state from {cast} to {hold_end}"
    );
    assert!(
        shot - cast > 0.4,
        "the skill shot {} s into the cast",
        shot - cast
    );
}

// A cast timed by the attack interval takes the interval after the skill's own buffs are applied. Golden
// Turdus S2 (a 1.5 s clip, never played slower) with a start that triples her attack speed holds a third
// of her interval, not 1.5 s.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_skill_state_hold_takes_the_interval_after_the_skill_start() {
    const TURDUS: &str = "chess_char_3_03_b";
    let pack = support::pack();
    let mut b = field(pack, &[(TURDUS, 11, 2), (OP, 11, 4)], SLIME, 1, false);
    b.hooks_mut().on_skill_open.on(1000, false, |b, i, _| {
        if i == 0 {
            let mut haste = Buff::new("test:haste", json!({"batPct": -0.7}));
            haste.persist = true;
            b.actor_mut(0).put(haste);
        }
    });
    until(&mut b, 1.);
    let mut hit = simcore_engine::engine::DamageEvent::new(
        None,
        simcore_model::combat::DamageType::True,
        1e8,
    );
    hit.ignore_select = true;
    b.deal_damage(1, hit);
    let start = cast_soon(&mut b, 0);
    assert!(b.actors()[0].in_skill_state(), "no SKILL state");
    let iv = b.actors()[0].interval();
    assert!(iv < 1.4, "interval {iv}");
    while b.actors()[0].in_skill_state() {
        assert!(b.time() < start + 3., "still in SKILL");
        support::step(&mut b).unwrap();
    }
    let held = b.time() - start;
    assert!((held - iv).abs() < 0.07, "held {held} at interval {iv}");
}

// 冻河 S2 picks its allies at the spell, 0.8 s in. With nobody left to pick then, the skill ends there
// and gives its SP back.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn tocka_s2_with_no_one_to_pick_ends_and_gives_its_sp_back() {
    let pack = support::pack();
    let spec = &mut crate::base_spec();
    spec["players"][0]["units"] = json!([{"uid": 1, "kind": "chess", "chessId": TOCKA, "row": 10, "col": 7,
        "dir": "RIGHT", "items": [], "skillIndex": 1, "potential": 6}]);
    spec["spawns"] =
        json!([{"time": 30, "enemyKey": SLIME, "count": 1, "interval": 1, "routeIndex": 0}]);
    let mut data = pack.resolve(spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(spec, &data).unwrap();
    for _ in 0..3 {
        support::step(&mut b).unwrap();
    }
    b.gain_skill_points(0, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!(b.activate_ready_skill(0, simcore_engine::engine::SkillActivation::StoredCharge));
    assert!(b.actors()[0].active && b.actors()[0].charges() == 0);
    let cast = b.time();
    while b.time() < cast + 0.5 {
        support::step(&mut b).unwrap();
    }
    // she was the only one to pick; another 冻河's S2 on her takes her out of the selector
    let mut held = Buff::new("tocka:s2:trigger", Value::Null);
    held.persist = true;
    b.actor_mut(0).put(held);
    while b.time() < cast + 1. {
        support::step(&mut b).unwrap();
    }
    let a = &b.actors()[0];
    assert!(!a.active, "the skill runs on with nothing picked");
    assert_eq!(a.charges(), 1, "the SP did not come back");
    assert!(
        !a.buffs()
            .iter()
            .any(|buff| buff.key.starts_with("tocka:s2:shot"))
    );
}

// This S2 aims its ball at the spell, not at the cast's start. With no enemy in range then, it throws
// nothing and its SP comes back.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn greyy2_s2_with_no_target_at_its_spell_gives_its_sp_back() {
    let pack = support::pack();
    let spec = &mut crate::base_spec();
    spec["players"][0]["units"] = json!([{"uid": 1, "kind": "chess", "chessId": "chess_char_2_14_a", "row": 10,
        "col": 7, "dir": "RIGHT", "items": [], "skillIndex": 1, "potential": 6}]);
    spec["spawns"] =
        json!([{"time": 30, "enemyKey": SLIME, "count": 1, "interval": 1, "routeIndex": 0}]);
    let mut data = pack.resolve(spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(spec, &data).unwrap();
    for _ in 0..3 {
        support::step(&mut b).unwrap();
    }
    b.gain_skill_points(0, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    let full = b.actors()[0].charges();
    assert!(b.activate_ready_skill(0, simcore_engine::engine::SkillActivation::StoredCharge));
    let cast = b.time();
    let mut spent = false;
    while b.time() < cast + 2.5 {
        support::step(&mut b).unwrap();
        spent |= b.actors()[0].charges() < full;
    }
    assert!(spent, "the skill was never cast");
    assert_eq!(b.actors()[0].charges(), full, "the SP did not come back");
}
