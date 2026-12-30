// A manual skill activates automatically
// when any of its configured conditions
// is met. Check the operator and skill
// first, then the subclass and profession
// defaults. An attack-range condition
// uses ordinary attack reach. A
// skill-specific grid can also reach
// targets outside it. Healing conditions
// require an injured ally that can receive
// healing. These tests distinguish
// polling after unit actions from activation
// on a hit or immediately before an
// attack, and track when the opening
// animation ends and the skill spends SP.
use crate::support;

use serde_json::{Value, json};
use simcore_engine::engine::{Battle, SpGainOptions, SpSource};
use simcore_model::combat::DamageType;

const UNIT: (i32, i32) = (10, 3);
fn grid(v: &Value) -> Vec<(i32, i32)> {
    v.as_array()
        .into_iter()
        .flatten()
        .map(|p| (p[0].as_i64().unwrap() as i32, p[1].as_i64().unwrap() as i32))
        .collect()
}

fn attack_grid(def: &Value) -> Vec<(i32, i32)> {
    grid(&def["rangeGrid"])
}

fn skill_grid(def: &Value) -> Vec<(i32, i32)> {
    grid(&def["skill"]["rangeGrid"])
}

/// Absolute tile of a facing-RIGHT offset from UNIT.
fn at((dr, dc): (i32, i32)) -> (i32, i32) {
    (UNIT.0 + dr, UNIT.1 + dc)
}

fn fill_sp(b: &mut Battle, i: usize) {
    b.gain_skill_points(
        i,
        1000.0,
        SpSource::Init,
        SpGainOptions {
            ignore_lock: true,
            silent: true,
        },
    );
}

fn enemy(b: &Battle) -> Option<usize> {
    b.actors().iter().position(|a| a.is_enemy() && a.alive)
}

/// Start counting down on the tick after entry. The skill
/// activates on the first tick that covers its full opening
/// duration, allowing for floating-point precision at the boundary.
fn begin_ticks(seconds: f64) -> u32 {
    if seconds > 0. {
        (seconds / simcore_engine::engine::Frame::FIELD.seconds - 1e-9).ceil() as u32
    } else {
        0
    }
}

/// Run `ticks` ticks with the slime held on `tile` (None: at the field's corner) and full SP; the tick (the battle
/// tick the step ran with) the first cast was triggered on, if any. `each` runs before every tick.
/// A skill with a begin animation enters it on the trigger and casts begin_ticks later: the run then
/// goes on (past `ticks` if need be) to that cast, checks it came on trigger + begin_ticks, and returns the trigger —
/// what these tests pin is the trigger rule; the begin's own timing is autocast_begin_*.
fn run(
    b: &mut Battle,
    tile: Option<(i32, i32)>,
    ticks: u32,
    mut each: impl FnMut(&mut Battle, u32),
) -> Option<u32> {
    let begin = b.actors()[0]
        .skill_definition()
        .map_or(0., |k| k.begin_anim);
    let mut entered: Option<u32> = None;
    let mut t = 0;
    while t < ticks || entered.is_some_and(|e| b.tick <= e + begin_ticks(begin) + 1) {
        if !b.actors()[0].active {
            fill_sp(b, 0);
        }
        if let Some(j) = enemy(b) {
            let (r, c) = tile.unwrap_or((12, 0));
            b.reposition_enemy(j, (c as f64, r as f64));
        }
        each(b, t);
        t += 1;
        let tick = b.tick;
        if entered.is_none() && b.actors()[0].skill_begin_left() > 0. {
            entered = Some(tick);
        }
        let before = if tick > 0 { b.actors()[0].charges() } else { 0 };
        support::step(b).unwrap();
        if entered.is_none() && b.actors()[0].skill_begin_left() > 0. {
            entered = Some(tick);
        }
        // running, or a charge spent (an instant cast spent on the attack of the same step)
        if b.actors()[0].active || b.actors()[0].charges() < before {
            let Some(e) = entered else { return Some(tick) };
            assert_eq!(
                tick,
                e + begin_ticks(begin),
                "the cast {begin} s of begin animation after its trigger"
            );
            return Some(e);
        }
    }
    if let Some(e) = entered {
        panic!("triggered on {e}, no cast after its {begin} s begin animation");
    }
    None
}

/// A rect tile on none of the grids (offsets from UNIT).
fn outside(grids: &[&[(i32, i32)]]) -> (i32, i32) {
    for r in [12, 9, 11, 10] {
        for c in 0..=10 {
            let off = (r - UNIT.0, c - UNIT.1);
            if grids.iter().all(|g| !g.contains(&off)) {
                return (r, c);
            }
        }
    }
    panic!("no tile outside the grids");
}

/// Warm-up past the battle start with the slime out of every range: nothing casts.
fn quiet(b: &mut Battle, grids: &[&[(i32, i32)]]) {
    assert_eq!(run(b, Some(outside(grids)), LONG, |_, _| {}), None);
}

const LONG: u32 = 200;
const RANGED_ROW: &[&str] = &["ATTACK_RANGE_ENEMY", "SKILL_RANGE_ENEMY"]; // SNIPER / CASTER rows
const MEDIC_ROW: &[&str] = &["ATTACK_RANGE_ALLY", "SKILL_RANGE_ALLY"];
const TANK_ROW: &[&str] = &["ON_TAKE_DAMAGE", "SKILL_RANGE_ENEMY"];
const DEFAULT_TRIGGERS: &[&str] = &["COMBAT_OR_ATTACK", "SKILL_RANGE_ENEMY"];

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn v3_default_skills_use_their_exported_ordered_triggers() {
    let pack = support::pack();
    let field = |id: &str, conditions: &[&str]| {
        let mut spec = crate::base_spec();
        spec["players"][0]["units"][0]["chessId"] = json!(id);
        spec["players"][0]["units"][0]["skillIndex"] = Value::Null;
        spec["spawns"][0]["time"] = json!(0);
        spec["spawns"][0]["count"] = json!(1);
        spec["spawns"][0]["mods"] = json!({"atkMul":0});
        spec["enemyOverrides"] = json!({"enemy_1007_slime":{"stats":{"maxHp":100_000}}});
        let mut data = pack.resolve(&spec).unwrap();
        let rule = &data["unit"]["units"][0][0]["definition"]["skill"]["trigger"];
        assert_eq!(rule["rule"], "OFFICIAL", "{id}");
        assert_eq!(rule["conditions"], json!(conditions), "{id}");
        data["effect"] = pack.effects().clone();
        support::build(&spec, &data).unwrap()
    };
    let mut caledo = field("chess_char_1_20_a", TANK_ROW);
    assert_eq!(run(&mut caledo, Some(at((0, 0))), 24, |_, _| {}), Some(6));
    let mut hit = field("chess_char_1_20_a", TANK_ROW);
    assert_eq!(
        run(&mut hit, Some((12, 0)), 24, |battle, tick| {
            if tick == 3 {
                battle.deal_damage(0, crate::support::ordinary_damage(None, DamageType::Phys, 100.));
            }
        }),
        Some(3)
    );
    let mut jieyun = field("chess_char_2_24_a", RANGED_ROW);
    assert_eq!(run(&mut jieyun, Some(at((0, 4))), 24, |_, _| {}), Some(6));
    let mut swire = field("chess_char_3_27_a", DEFAULT_TRIGGERS);
    assert_eq!(run(&mut swire, Some(at((2, 0))), 24, |_, _| {}), Some(6));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn v3_every_manual_skill_follows_its_record() {
    // Every manually cast skill has its own auto-cast rule. 塞雷娅 S3, for one, starts 钙质化 once an enemy
    // is in its range.
    let pack = support::pack();
    let field = |id: &str, skill: usize| {
        let mut spec = crate::base_spec();
        spec["players"][0]["units"][0]["chessId"] = json!(id);
        spec["players"][0]["units"][0]["skillIndex"] = json!(skill);
        spec["spawns"][0]["time"] = json!(0);
        spec["spawns"][0]["count"] = json!(1);
        spec["spawns"][0]["mods"] = json!({"atkMul":0});
        spec["enemyOverrides"] = json!({"enemy_1007_slime":{"stats":{"maxHp":100_000}}});
        let mut data = pack.resolve(&spec).unwrap();
        let def = data["unit"]["units"][0][0]["definition"].clone();
        data["effect"] = pack.effects().clone();
        (support::build(&spec, &data).unwrap(), def)
    };
    let (mut saria, def) = field("chess_char_5_17_a", 2);
    assert_eq!(def["skill"]["id"], "skchr_demkni_3");
    assert_eq!(def["skill"]["trigger"]["conditions"], json!(TANK_ROW));
    let (atk, sk) = (attack_grid(&def), skill_grid(&def));
    let off = *sk.iter().find(|o| !atk.contains(o) && o.1 > 0).unwrap();
    quiet(&mut saria, &[&atk, &sk]);
    let t =
        run(&mut saria, Some(at(off)), 20, |_, _| {}).expect("an enemy in the x-3 range starts S3");
    assert_eq!(t % 6, 0, "on a poll tick");
    assert_eq!(saria.actors()[0].hp_ratio(), 1., "without being hit");
    let (mut nurse, nightingale) = field("chess_char_4_22_a", 2);
    assert_eq!(
        nightingale["skill"]["trigger"]["conditions"],
        json!(MEDIC_ROW)
    );
    assert_eq!(run(&mut nurse, None, 18, |_, _| {}), None);
    let tick = run(&mut nurse, None, 24, |battle, tick| {
        if tick == 0 {
            battle.deal_damage(0, crate::support::ordinary_damage(None, DamageType::True, 300.));
        }
    })
    .expect("Nightingale starts S3 with an injured ally");
    assert_eq!(tick % 6, 0);
    // 异客 S3 may be auto-cast at any time, but a skill's own target check comes before its auto-cast rule.
    // With no enemy in the skill range he keeps his SP; one in it starts S3 on a poll tick.
    let (mut passenger, def) = field("chess_char_4_24_a", 2);
    assert_eq!(def["skill"]["trigger"]["conditions"], json!(["ALWAYS"]));
    let (atk, sk) = (attack_grid(&def), skill_grid(&def));
    quiet(&mut passenger, &[&atk, &sk]);
    let off = *sk.iter().find(|o| o.1 > 0).unwrap();
    let t = run(&mut passenger, Some(at(off)), 20, |_, _| {})
        .expect("an enemy in the skill range starts S3");
    assert_eq!(t % 6, 0, "on a poll tick");

    let (_, snow) = field("chess_char_5_07_a", 2);
    assert_eq!(
        snow["skill"]["trigger"]["conditions"],
        json!(["CUSTOM_RANGE_ENEMY"])
    );
    assert_eq!(
        grid(&snow["skill"]["trigger"]["customRangeGrid"]).len(),
        21,
        "the custom range grid"
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn v3_skill_range_enemy_counts_the_enemy_grid_position() {
    // An enemy is on a range tile by its rounded grid position. One blocked by a neighbour 0.6 tiles away, on
    // the next tile, does not trigger the skill.
    let pack = support::pack();
    let mut spec = crate::base_spec();
    spec["players"][0]["units"][0]["chessId"] = json!("chess_char_1_01_a");
    spec["players"][0]["units"][0]["skillIndex"] = json!(1);
    spec["spawns"][0]["time"] = json!(0);
    spec["spawns"][0]["count"] = json!(1);
    spec["spawns"][0]["mods"] = json!({"atkMul":0});
    spec["enemyOverrides"] = json!({"enemy_1007_slime":{"stats":{"maxHp":100_000}}});
    let mut data = pack.resolve(&spec).unwrap();
    let def = data["unit"]["units"][0][0]["definition"].clone();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(&spec, &data).unwrap();
    assert_eq!(def["skill"]["trigger"]["conditions"], json!(TANK_ROW));
    let (atk, sk) = (attack_grid(&def), skill_grid(&def));
    let edge = sk.iter().map(|o| o.1).max().unwrap();
    quiet(&mut b, &[&atk, &sk]);
    let hold = |dx: f64| {
        move |b: &mut Battle, _: u32| {
            let j = enemy(b).unwrap();
            b.reposition_enemy(j, (f64::from(UNIT.1 + edge) + dx, f64::from(UNIT.0)));
        }
    };
    // collider over her skill range's edge tile, grid position on the next one: no cast
    assert_eq!(run(&mut b, None, 60, hold(0.55)), None);
    // grid position on the edge tile: a cast on a poll tick
    assert_eq!(run(&mut b, None, 20, hold(0.45)).unwrap() % 6, 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn v3_explicit_skill_grid_checks_root_and_subtiles() {
    let pack = support::pack();
    let mut spec = crate::base_spec();
    spec["players"][0]["units"][0]["chessId"] = json!("chess_char_5_17_a");
    spec["players"][0]["units"][0]["skillIndex"] = json!(2);
    spec["spawns"][0]["time"] = json!(0);
    spec["spawns"][0]["count"] = json!(1);
    spec["enemyOverrides"] =
        json!({"enemy_1007_slime":{"stats":{"maxHp":100_000,"atk":0,"moveSpeed":0}}});
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    data["unit"]["units"][0][0]["definition"]["skill"]["trigger"] =
        json!({"rule":"OFFICIAL","conditions":["CUSTOM_RANGE_ENEMY"],"customRangeGrid":[[0,3]]});
    data["wave"]["enemy_1007_slime"]["hitArea"] = json!({"w":0.95,"h":0.95,"dx":2.,"dy":0.});
    for (root_x, casts) in [
        (6., true),
        (4., true),
        (3.55, true),
        (3.5, true),
        (3.45, false),
        (4.5, true),
        (5., false),
        (5.5, true),
    ] {
        let mut battle = support::build(&spec, &data).unwrap();
        let result = run(&mut battle, None, 30, |b, _| {
            if let Some(j) = enemy(b) {
                b.reposition_enemy(j, (root_x, f64::from(UNIT.0)));
            }
        });
        assert_eq!(result.is_some(), casts, "root column {root_x}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_auto_skill_without_a_trigger_waits_for_no_target() {
    let mut b = crate::spell_field::setup(
        support::pack(), Some(("char_103_angel", 2)), &["enemy_1007_slime"], 11, |_| {},
    );
    crate::spell_field::step(&mut b, 60);
    let j = enemy(&b).unwrap();
    assert!(!b.in_current_range(0, j));
    assert!(!b.actors()[0].active);
    fill_sp(&mut b, 0);
    crate::spell_field::step(&mut b, 2);
    assert!(b.actors()[0].active);
}

/// 锏 S3 looks for its targets again when the begin animation ends: with nobody left it does not open, SP kept.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_target_gone_during_the_begin_animation_keeps_the_sp() {
    for leaves in [false, true] {
        let mut b = crate::spell_field::setup(
            support::pack(), Some(("chess_char_6_14_a", 2)), &["enemy_1007_slime"], 4, |_| {},
        );
        crate::spell_field::step(&mut b, 14);
        fill_sp(&mut b, 0);
        assert!(b.actors()[0].skill_begin_left() <= 0.);
        for _ in 0..60 {
            if b.actors()[0].skill_begin_left() > 0. {
                break;
            }
            crate::spell_field::step(&mut b, 1);
        }
        assert!(b.actors()[0].skill_begin_left() > 0.);
        if leaves {
            let j = enemy(&b).unwrap();
            b.actor_mut(j).set_position((18., 9.));
        }
        for _ in 0..60 {
            if b.actors()[0].skill_begin_left() <= 0. {
                break;
            }
            crate::spell_field::step(&mut b, 1);
        }
        crate::spell_field::step(&mut b, 1);
        assert_eq!((b.actors()[0].active, b.actors()[0].skill_casts()), (!leaves, u32::from(!leaves)));
    }
}
