// Replacement skills that register by themselves on the tick, once their SP is full and their target condition holds.
use crate::support;

use serde_json::{Value, json};
use simcore::pack::Pack;
use simcore_engine::engine::{Battle, DamageEvent, SpGainOptions, SpSource};
use simcore_model::combat::DamageType;

/// crate.json (one walk route along row 10 from col 9) with the given units and one harmless, unkillable slime.
fn battle(pack: &Pack, units: Value) -> Battle {
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = units;
    spec["players"][0]["bonds"] = json!({});
    spec["spawns"] = json!([{
        "time": 0.1, "enemyKey": "enemy_1007_slime", "count": 1, "interval": 0.1, "routeIndex": 0
    }]);
    spec["enemyOverrides"] = json!({"enemy_1007_slime": {"stats": {
        "atk": 0, "maxHp": 1.0e9, "def": 0, "res": 0, "moveSpeed": 0.01
    }}});
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(&spec, &data).unwrap();
    support::step(&mut b).unwrap();
    b
}

fn unit(uid: u64, chess: &str, row: i64, col: i64, skill: usize) -> Value {
    json!({
        "uid": uid, "kind": "chess", "chessId": chess, "row": row, "col": col,
        "dir": "RIGHT", "items": [], "skillIndex": skill, "potential": 6
    })
}

fn step(b: &mut Battle) {
    assert!(b.fault().is_none(), "{:?}", b.fault());
    support::step(b).unwrap();
}

fn skill_id(b: &Battle) -> String {
    b.actors()[0]
        .unit_content()
        .unwrap()
        .skill
        .as_ref()
        .unwrap()
        .id
        .clone()
}

fn wound(b: &mut Battle, j: usize, ratio: f64) {
    let a = &b.actors()[j];
    let loss = a.hp() - a.max_hp() * ratio;
    if loss > 0. {
        b.deal_damage(j, DamageEvent::new(None, DamageType::True, loss));
    }
}

fn fill_sp(b: &mut Battle) {
    b.gain_skill_points(0, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
}

#[derive(Debug, Default)]
struct Starts(Vec<u32>);

/// Record the ticks at which unit 0 announces a skill use.
fn record_starts(b: &mut Battle) {
    b.hooks_mut().on_skill_start.on(1000, false, |b, i, _| {
        if i == 0 {
            let tick = b.tick;
            b.content_mut().get_or_default::<Starts>().0.push(tick);
        }
    });
}

fn starts(b: &Battle) -> Vec<u32> {
    b.content().get::<Starts>().map_or(vec![], |s| s.0.clone())
}

/// Step until unit 0 has just started an attack cycle (its cooldown a full interval).
fn after_cycle_start(b: &mut Battle) {
    while b.actors()[0].attack_cooldown() < b.actors()[0].interval() - 2. / 30. {
        assert!(b.time() < 30., "no attack cycle");
        step(b);
    }
}

/// Step until unit 0 registers its replacement or `frames` pass; the frames taken.
fn frames_to_register(b: &mut Battle, frames: u32) -> Option<u32> {
    for k in 1..=frames {
        step(b);
        if b.actors()[0].replacing() {
            return Some(k);
        }
    }
    None
}

// skchr_bldsk_1 looks for an ally in range at half HP or less every 3 ticks. With its SP full it registers
// within one search period of such an ally appearing, not before, spending the SP and announcing its use.
// The attack cooldown keeps running, and the skill takes the next attack when it is out.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn bldsk_s1_registers_once_an_ally_in_range_is_at_half_hp() {
    let pack = support::pack();
    let mut b = battle(
        pack,
        json!([
            unit(1, "chess_char_4_26_a", 10, 4, 0),
            unit(2, "chess_char_5_25_a", 10, 5, 0)
        ]),
    );
    assert_eq!(skill_id(&b), "skchr_bldsk_1");
    wound(&mut b, 1, 0.9);
    after_cycle_start(&mut b);
    record_starts(&mut b);
    fill_sp(&mut b);
    wound(&mut b, 1, 0.6);
    assert_eq!(
        frames_to_register(&mut b, 6),
        None,
        "registered with the ally at 60%"
    );
    wound(&mut b, 1, 0.4);
    let frames = frames_to_register(&mut b, 3).expect("no registration within a search period");
    assert!(frames <= 3);
    assert!(
        b.actors()[0].attack_cooldown() > 0.,
        "the attack was not cooling down"
    );
    // (the tick counter moves on at the end of a step)
    assert_eq!(
        starts(&b),
        [b.tick - 1],
        "the use is announced when it registers"
    );
    while b.actors()[0].replacing() {
        step(&mut b);
    }
    assert_eq!(starts(&b).len(), 1, "announced again at the strike");
}

// skchr_demkni_1 registers once an ally in range is at half HP or less. Saria counts in her own range:
// she registers within a search period of dropping to half HP, and the use is announced then.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn demkni_s1_registers_once_an_ally_is_at_half_hp() {
    let pack = support::pack();
    let mut b = battle(pack, json!([unit(1, "chess_char_5_17_a", 10, 4, 0)]));
    assert_eq!(skill_id(&b), "skchr_demkni_1");
    record_starts(&mut b);
    for _ in 0..3 {
        step(&mut b);
    }
    fill_sp(&mut b);
    let sp = b.actors()[0].skill_points();
    for _ in 0..6 {
        step(&mut b);
    }
    assert!(starts(&b).is_empty(), "used at full HP");
    wound(&mut b, 0, 0.45);
    let from = b.tick;
    while starts(&b).is_empty() {
        assert!(b.tick <= from + 3, "not used within a search period");
        step(&mut b);
    }
    assert!(
        b.actors()[0].skill_points() < sp - 1e-9,
        "SP {} kept",
        b.actors()[0].skill_points()
    );
}

// skchr_bluep_1 registers on any enemy in range. With the SP full it does so while the attack cools down, and
// the next attack is the skill's. SP recovers while registered; it is locked only during the skill's own cast.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn bluep_s1_registers_on_an_enemy_in_range_and_takes_the_next_attack() {
    let pack = support::pack();
    let mut b = battle(pack, json!([unit(1, "chess_char_2_02_a", 10, 6, 0)]));
    assert_eq!(skill_id(&b), "skchr_bluep_1");
    b.hooks_mut()
        .on_attack
        .on(1000, false, |b, i, _, is_skill, _| {
            if i == 0 {
                let tick = b.tick;
                b.content_mut()
                    .get_or_default::<Starts>()
                    .0
                    .push(tick * 2 + u32::from(is_skill));
            }
        });
    while b.content().get::<Starts>().is_none() {
        assert!(b.time() < 30., "no attack");
        step(&mut b);
    }
    after_cycle_start(&mut b);
    fill_sp(&mut b);
    let frames = frames_to_register(&mut b, 3).expect("no registration within a search period");
    assert!(frames <= 3);
    assert!(b.actors()[0].skill_points() < 1e-9);
    // (the attack whose wind-up was running when it registered strikes as it was)
    while b.actors()[0].replacing() {
        step(&mut b);
    }
    assert!(
        b.actors()[0].skill_points() > 1e-9,
        "no SP recovered while registered"
    );
    let attacks = starts(&b).len();
    while starts(&b).len() == attacks {
        step(&mut b);
    }
    assert_eq!(
        starts(&b)[attacks] % 2,
        1,
        "the attack after registering is not the skill's"
    );
}

// S2 searches for a tile every 5 frames whatever the SP: filled on any of 5 consecutive frames, the SP
// registers on frames of one phase.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_tile_trigger_searches_every_fifth_frame() {
    let pack = support::pack();
    let mut ticks = vec![];
    for k in 0..5 {
        let mut b = battle(pack, json!([unit(1, "chess_char_4_01_a", 10, 4, 1)]));
        while b.tick < 60 + k {
            step(&mut b);
        }
        fill_sp(&mut b);
        frames_to_register(&mut b, 5).expect("no registration within 5 frames");
        ticks.push(b.tick);
    }
    assert!(ticks.iter().all(|t| (t - ticks[0]) % 5 == 0), "{ticks:?}");
    assert!(ticks.windows(2).any(|w| w[0] == w[1]), "{ticks:?}");
}
