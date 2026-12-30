use crate::support;
use crate::trait_field::{advance, build, cast, enemies, spec, unit, wait_enemies};
use serde_json::{Value, json};
use simcore_engine::engine::{Attr, Battle, Buff, DEATH_IN_RANGE, DeathReason};
use simcore_model::combat::{DamageType, Status};

const MAGE: &str = "chess_char_2_08_a";
/// 黑键.
const REACH: &str = "chess_char_4_01_a";
/// 铸铁.
const SIDERO: &str = "chess_char_2_21_b";

fn worn(uid: u64, chess: &str, row: i64, col: i64, items: &[&str]) -> Value {
    let mut unit = unit(uid, chess, row, col, 0);
    unit["items"] = json!(items);
    unit
}

fn field(units: Value) -> Battle {
    let mut b = build(support::pack(), &spec(units, json!({})));
    wait_enemies(&mut b, 3);
    advance(&mut b, 0.2);
    b
}

fn near(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-5, "got {actual}, expected {expected}");
}

#[derive(Debug, Default)]
struct Count(usize);

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn each_bone_blade_adds_its_own_hits() {
    const A: &str = "chess_item_3_14_e_a";
    const B: &str = "chess_item_3_14_e_b";
    for (items, expected) in [(&[A][..], 1), (&[A, A], 2), (&[B], 2), (&[A, B], 3), (&[B, A], 3), (&[B, B], 4)] {
        let mut b = field(json!([worn(1, MAGE, 10, 3, items)]));
        b.hooks_mut().on_damage_hit.on(1000, false, |b, _, hit| {
            if hit.tags.contains(&"item:bone") {
                b.content_mut().get_or_default::<Count>().0 += 1;
            }
        });
        let foe = enemies(&b)[0];
        b.deal_damage(foe, crate::support::ordinary_damage(Some(0), DamageType::Arts, 100.));
        assert_eq!(b.content().get::<Count>().map_or(0, |c| c.0), expected, "{items:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn of_two_teas_the_stronger_counts() {
    const A: &str = "chess_item_2_04_e_a";
    const B: &str = "chess_item_2_04_e_b";
    for (items, expected) in [(&[A][..], 0.15), (&[A, A], 0.15), (&[A, B], 0.25), (&[B, A], 0.25), (&[B, B], 0.25)] {
        let mut b = field(json!([worn(1, MAGE, 10, 3, items)]));
        near(b.actors()[0].add(Attr::SpRecoveryFlat), expected);
        b.knock_out(0);
        near(b.actors()[0].add(Attr::SpRecoveryFlat), expected);
    }
}

/// Skill points units 0 and 1 gain when the foe in front of both falls.
fn drums(first: &[&str], second: &[&str]) -> [f64; 2] {
    let mut b = field(json!([worn(1, REACH, 10, 3, first), worn(2, REACH, 9, 3, second)]));
    let foe = enemies(&b)[0];
    assert!(b.in_current_range(0, foe) && b.in_current_range(1, foe));
    let before = [0, 1].map(|i| b.actors()[i].skill_points());
    b.lose_hp(foe, 1.0e12, None, &[]);
    assert!(!b.actors()[foe].alive);
    [0, 1].map(|i| b.actors()[i].skill_points() - before[i])
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn one_drum_answers_a_fall() {
    const A: &str = "chess_item_4_09_e_a";
    const B: &str = "chess_item_4_09_e_b";
    for (first, second, expected) in [
        (&[A][..], &[][..], [2., 0.]),
        (&[A, B], &[], [2., 0.]),
        (&[B, A], &[], [4., 0.]),
        (&[B, B], &[], [4., 0.]),
        (&[A], &[B], [2., 0.]),
        (&[], &[B], [0., 4.]),
    ] {
        let gained = drums(first, second);
        near(gained[0], expected[0]);
        near(gained[1], expected[1]);
    }
}

// A fall ends the block before it is reported, and the drum's buff is still on the fallen unit then.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_drum_answers_falls_in_a_block() {
    for blocker_falls in [false, true] {
        let drum = &["chess_item_4_09_e_a"][..];
        let mut b = field(json!([worn(1, REACH, 9, 6, drum), worn(2, SIDERO, 9, 8, &[])]));
        let foe = enemies(&b)[0];
        for i in 0..b.actors().len() {
            if b.actors()[i].is_device() {
                b.lose_hp(i, 1.0e12, None, &[]);
            }
        }
        while b.actors()[foe].blocker() != Some(1) {
            assert!(b.time() < 20., "never blocked");
            b.actor_mut(foe).set_position((8., 9.));
            support::step(&mut b).unwrap();
        }
        let before = b.actors()[0].skill_points();
        b.lose_hp(if blocker_falls { 1 } else { foe }, 1.0e12, None, &[]);
        near(b.actors()[0].skill_points() - before, 2.);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_change_of_mode_puts_the_drum_behind_the_others() {
    let units = [(1, 10), (2, 9)].map(|(uid, row)| {
        let mut unit = worn(uid, REACH, row, 3, &["chess_item_4_09_e_a"]);
        unit["skillIndex"] = json!(2);
        unit
    });
    let mut b = field(json!(units));
    let foe = enemies(&b)[0];
    let answers = |b: &Battle| {
        let drums = b.actors()[foe].buffs().iter().filter(|buff| buff.override_group == Some(DEATH_IN_RANGE));
        drums.min_by_key(|buff| buff.seq).and_then(|buff| buff.source)
    };
    assert_eq!(answers(&b), Some(0));
    cast(&mut b, 0);
    advance(&mut b, 0.1);
    assert_ne!(b.actors()[0].attack_mode(), 0);
    assert_eq!(answers(&b), Some(1));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_drum_reaches_as_far_as_the_mode() {
    let answered = |col: i64, live: bool, extended: bool| {
        let mut bearer = worn(1, "chess_char_6_11_a", 10, 3, &["chess_item_4_09_e_a"]);
        bearer["skillIndex"] = json!(2);
        let mut spec = spec(json!([bearer]), json!({}));
        spec["routes"][0]["start"] = json!([10, col]);
        let mut b = build(support::pack(), &spec);
        let foe = wait_enemies(&mut b, 1)[0];
        if extended {
            b.actor_mut(0).put(Buff::stats("range", [(Attr::RangeExtend, 1.)]));
        }
        if live {
            cast(&mut b, 0);
        }
        advance(&mut b, 1.5);
        assert_eq!(b.actors()[0].active, live);
        assert!(!extended || b.in_current_range(0, foe));
        b.actors()[foe].buffs().iter().any(|buff| buff.override_group == Some(DEATH_IN_RANGE))
    };
    assert_eq!([answered(5, false, false), answered(6, false, false), answered(6, false, true)], [true, false, false]);
    assert_eq!([answered(6, true, false), answered(7, true, false)], [true, false]);
}

// The drum of a bearer that has gone makes way for the next one's.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_next_drum_takes_over() {
    let drum = &["chess_item_4_09_e_a"][..];
    let mut b = field(json!([worn(1, REACH, 10, 3, drum), worn(2, REACH, 9, 3, drum)]));
    b.knock_out(0);
    advance(&mut b, 0.2);
    let foe = enemies(&b)[0];
    let before = b.actors()[1].skill_points();
    b.lose_hp(foe, 1.0e12, None, &[]);
    near(b.actors()[1].skill_points() - before, 2.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_next_drum_takes_over_before_another_fall_in_the_same_frame() {
    let drum = &["chess_item_4_09_e_a"][..];
    let mut b = field(json!([worn(1, REACH, 10, 3, drum), worn(2, REACH, 9, 3, drum)]));
    let foe = enemies(&b)[0];
    b.knock_out(0);
    let before = b.actors()[1].skill_points();
    b.lose_hp(foe, 1.0e12, None, &[]);
    near(b.actors()[1].skill_points() - before, 2.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn two_sets_of_riot_gear_pass_a_status_on_once() {
    const RIOT: &str = "chess_item_6_05_e_a";
    let passed = |first: &[&str], second: &[&str], source: usize, finish_first: bool| {
        let spec = spec(json!([worn(1, MAGE, 10, 3, first), worn(2, MAGE, 9, 3, second)]), json!({}));
        let mut data = support::pack().resolve(&spec).unwrap();
        data["effect"] = support::pack().effects().clone();
        for table in ["effect", "equipment"] {
            let item = if table == "effect" { &mut data["effect"]["equipment"][RIOT] } else { &mut data[table][RIOT] };
            for buff in item["buffs"].as_array_mut().into_iter().flatten() {
                if buff["p"]["prob"].is_number() {
                    buff["p"]["prob"] = json!(1.);
                }
            }
        }
        let mut b = support::build(&spec, &data).unwrap();
        wait_enemies(&mut b, 3);
        for i in [0, 1] {
            crate::trait_field::cast_when_able(&mut b, i);
            advance(&mut b, 0.1);
        }
        assert!(b.actors()[0].active && b.actors()[1].active);
        if finish_first {
            b.stop_skill(0);
            assert!(!b.actors()[0].active);
        }
        b.hooks_mut().on_status_applied.on(1000, false, |b, _, _, _, _| {
            b.content_mut().get_or_default::<Count>().0 += 1;
        });
        let foe = enemies(&b)[0];
        b.status(source, foe, Status::Stun, 3.);
        b.content().get::<Count>().map_or(0, |c| c.0) - 1
    };
    assert_eq!(passed(&[RIOT], &[], 0, false), 1);
    assert_eq!(passed(&[RIOT, RIOT], &[], 0, false), 1);
    assert_eq!(passed(&[RIOT], &[RIOT], 0, false), 1);
    assert_eq!(passed(&[RIOT], &[RIOT], 1, false), 0);
    assert_eq!(passed(&[RIOT], &[RIOT], 1, true), 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn each_electric_hammer_pierces() {
    const A: &str = "chess_item_5_07_e_a";
    const B: &str = "chess_item_5_07_e_b";
    for (items, def, res) in [(&[A][..], 650., 650.), (&[A, B], 800., 800.), (&[B, B], 800., 800.)] {
        let mut spec = spec(json!([worn(1, MAGE, 10, 3, items)]), json!({}));
        let stats = &mut spec["enemyOverrides"]["enemy_1007_slime"]["stats"];
        stats["def"] = json!(500);
        stats["res"] = json!(50);
        let mut b = build(support::pack(), &spec);
        let foe = wait_enemies(&mut b, 3)[0];
        b.apply_palsy(Some(0), foe, 1);
        for (kind, expected) in [(DamageType::Phys, def), (DamageType::Arts, res)] {
            let hp = b.actors()[foe].hp();
            b.deal_damage(foe, crate::support::ordinary_damage(Some(0), kind, 1000.));
            assert!((hp - b.actors()[foe].hp() - expected).abs() < 1e-2, "{items:?} {}", hp - b.actors()[foe].hp());
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_ultimate_hammer_adds_the_kinds_of_others_to_its_own() {
    const HASTE: &str = "chess_item_3_09_e_a";
    const ULTIMATE: &str = "chess_item_6_11_e_a";
    let speed = |own: &[&str], other: &[&str]| {
        let b = field(json!([worn(1, MAGE, 10, 3, own), worn(2, MAGE, 9, 3, other)]));
        b.actors()[0].add(Attr::Aspd)
    };
    let plain = speed(&[], &[]);
    near(speed(&[ULTIMATE], &[]) - plain, 0.);
    near(speed(&[ULTIMATE, HASTE], &[]) - plain, 30.);
    near(speed(&[ULTIMATE], &[HASTE]) - plain, 30.);
    near(speed(&[ULTIMATE], &[HASTE, HASTE]) - plain, 30.);
    near(speed(&[ULTIMATE, HASTE], &[HASTE]) - plain, 60.);
    near(speed(&[ULTIMATE, ULTIMATE], &[HASTE]) - plain, 30.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn suits_on_both_sides_add_up() {
    const A: &str = "chess_item_3_01_e_a";
    const B: &str = "chess_item_3_01_e_b";
    let speed = |left: &[&str], right: &[&str]| {
        let units = json!([
            worn(1, MAGE, 10, 3, &[]),
            worn(2, MAGE, 9, 3, left),
            worn(3, MAGE, 11, 3, right)
        ]);
        field(units).actors()[0].add(Attr::Aspd)
    };
    let plain = speed(&[], &[]);
    near(speed(&[A], &[]) - plain, 10.);
    near(speed(&[A, B], &[]) - plain, 25.);
    near(speed(&[A], &[A]) - plain, 20.);
    near(speed(&[A], &[B]) - plain, 25.);
}

/// Two 维多利亚 sharers of `items` and a 近卫 (unit 2) between them.
fn sharers(items: [&str; 2]) -> Battle {
    const VICTORIAN: &str = "chess_char_1_05_a";
    let units = json!([worn(1, VICTORIAN, 9, 4, &[items[0]]), worn(2, VICTORIAN, 11, 4, &[items[1]]), worn(3, REACH, 10, 4, &[])]);
    let mut spec = spec(units, json!({"victoriaShip": {"active": true, "tier": 2, "count": 6, "layers": 0}}));
    spec["players"][0]["bondEffectOverrides"]["bondeffect_victoria"] = json!("bondeffect_victoria_2");
    let mut b = build(support::pack(), &spec);
    wait_enemies(&mut b, 1);
    advance(&mut b, 1.);
    b
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lent_copies_queue_with_the_others() {
    let mut b = sharers(["chess_item_2_04_e_a", "chess_item_2_04_e_b"]);
    let speed = |b: &Battle| b.actors()[2].add(Attr::SpRecoveryFlat);
    near(speed(&b), 0.);
    crate::trait_field::cast_when_able(&mut b, 1);
    near(speed(&b), 0.25);
    crate::trait_field::cast_when_able(&mut b, 0);
    near(speed(&b), 0.25);
    b.retreat(1, DeathReason::Retreat, false, false);
    near(speed(&b), 0.15);
    b.retreat(0, DeathReason::Retreat, false, false);
    near(speed(&b), 0.);

    let mut b = sharers(["chess_item_4_09_e_a", "chess_item_4_09_e_b"]);
    let foe = enemies(&b)[0];
    assert!(b.in_current_range(2, foe) && !b.in_current_range(0, foe) && !b.in_current_range(1, foe));
    let drums = |b: &Battle| b.actors()[foe].buffs().iter().filter(|buff| buff.override_group == Some(DEATH_IN_RANGE)).count();
    assert_eq!(drums(&b), 0);
    for (i, count) in [(0, 1), (1, 2)] {
        crate::trait_field::cast_when_able(&mut b, i);
        advance(&mut b, 0.1);
        assert_eq!(drums(&b), count);
    }
    b.retreat(0, DeathReason::Retreat, false, false);
    advance(&mut b, 0.1);
    assert_eq!(drums(&b), 1);
    b.retreat(1, DeathReason::Retreat, false, false);
    advance(&mut b, 0.1);
    assert_eq!(drums(&b), 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn loan_does_not_join_active_skill() {
    let mut receiver = worn(3, "chess_char_1_07_b", 10, 4, &[]);
    receiver["skillIndex"] = json!(1);
    let units = json!([
        worn(1, "chess_char_1_05_a", 9, 4, &["chess_item_6_10_e_a"]),
        worn(2, "chess_char_1_05_a", 11, 4, &["chess_item_6_05_e_a"]),
        receiver,
    ]);
    let mut spec = spec(units, json!({"victoriaShip": {"active": true, "tier": 2, "count": 6, "layers": 0}}));
    spec["players"][0]["bondEffectOverrides"]["bondeffect_victoria"] = json!("bondeffect_victoria_2");
    let mut b = build(support::pack(), &spec);
    wait_enemies(&mut b, 1);
    advance(&mut b, 1.);
    let foe = enemies(&b)[0];
    let listening = |b: &Battle| b.actors()[foe]
        .buff("act3autochess_equip_acarm145_buff[enemy]").is_some_and(|f| f.source == Some(2));
    let speed = |b: &Battle| b.actors()[2].add(Attr::Aspd);
    cast(&mut b, 2);
    advance(&mut b, 0.3);
    assert!(b.actors()[2].active);
    let base = speed(&b);
    cast(&mut b, 0);
    cast(&mut b, 1);
    advance(&mut b, 0.1);
    assert!(b.actors()[2].active);
    near(speed(&b) - base, 30.);
    assert!(!listening(&b));
    b.end_skill(1);
    let casts = b.actors()[2].skill_casts();
    cast(&mut b, 2);
    advance(&mut b, 0.5);
    assert_eq!(b.actors()[2].skill_casts(), casts + 1);
    assert!(b.actors()[2].active);
    near(speed(&b) - base, 60.);
    assert!(listening(&b));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn returning_scythe_preserves_own_healing_ban() {
    let scythe = "chess_item_6_10_e_a";
    let mut receiver = worn(2, "chess_char_1_07_b", 10, 4, &[scythe]);
    receiver["skillIndex"] = json!(1);
    let units = json!([worn(1, "chess_char_1_05_a", 9, 4, &[scythe]), receiver]);
    let mut spec = spec(units, json!({"victoriaShip": {"active": true, "tier": 2, "count": 6, "layers": 0}}));
    spec["players"][0]["bondEffectOverrides"]["bondeffect_victoria"] = json!("bondeffect_victoria_2");
    let mut b = build(support::pack(), &spec);
    wait_enemies(&mut b, 1);
    advance(&mut b, 1.);
    cast(&mut b, 0);
    cast(&mut b, 1);
    advance(&mut b, 0.5);
    let banned = |b: &Battle| b.actors()[1].buff("item:scythe:heal_free").is_some();
    assert!(banned(&b));
    b.retreat(0, DeathReason::Retreat, false, false);
    assert!(banned(&b));
    b.end_skill(1);
    assert!(!banned(&b));
}

fn sharing_field(units: Value) -> Battle {
    let mut row = spec(units, json!({"victoriaShip": {"active": true, "tier": 2, "count": 6, "layers": 0}}));
    row["players"][0]["bondEffectOverrides"]["bondeffect_victoria"] = json!("bondeffect_victoria_2");
    let mut b = build(support::pack(), &row);
    wait_enemies(&mut b, 1);
    advance(&mut b, 1.);
    b
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn all_other_pieces_in_the_square_borrow() {
    let mut b = sharing_field(json!([
        worn(1, "chess_char_1_05_a", 9, 4, &["chess_item_2_04_e_a"]),
        worn(2, REACH, 9, 3, &[]), worn(3, REACH, 10, 4, &[]),
        worn(4, REACH, 10, 5, &[]), worn(5, REACH, 11, 4, &[]),
    ]));
    for (i, other) in [(1, 0), (3, 2)] {
        let pos = b.actors()[other].position();
        b.actor_mut(i).set_position(pos);
        assert_eq!(b.actors()[i].tile(), b.actors()[other].tile());
    }
    assert_eq!(b.seat_pieces(Some(0)).count(), 5);
    crate::trait_field::cast_when_able(&mut b, 0);
    for i in [1, 2, 3] {
        near(b.actors()[i].add(Attr::SpRecoveryFlat), 0.15);
    }
    near(b.actors()[4].add(Attr::SpRecoveryFlat), 0.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn identical_gear_without_uids_returns_independently() {
    let mut units = json!([
        worn(1, "chess_char_1_05_a", 9, 4, &["chess_item_2_04_e_a"]),
        worn(2, "chess_char_1_05_a", 11, 4, &["chess_item_2_04_e_a"]),
        worn(3, REACH, 10, 4, &[]),
    ]);
    for i in [0, 1] {
        units[i].as_object_mut().unwrap().remove("uid");
    }
    let mut b = sharing_field(units);
    for i in [0, 1] {
        crate::trait_field::cast_when_able(&mut b, i);
    }
    b.retreat(0, DeathReason::Retreat, false, false);
    near(b.actors()[2].add(Attr::SpRecoveryFlat), 0.15);
    b.retreat(1, DeathReason::Retreat, false, false);
    near(b.actors()[2].add(Attr::SpRecoveryFlat), 0.);
}
