use super::bench_entry::{enter_fully, foe, joined, kazimierz_spec, knock_out};
use crate::support;
use crate::trait_field::{advance, build, spec, unit};
use serde_json::{Value, json};
use simcore_engine::engine::Battle;
use simcore_model::combat::DamageType;

fn hand(uid: u64, idx: u64, id: &str) -> Value {
    json!({"uid":uid,"kind":"chess","chessId":id,"idx":idx,"items":[],"bonds":[]})
}

// The replacement must be deployable on the source tile.
fn dissolve(bench: Value) -> Battle {
    let mut spec = kazimierz_spec(bench);
    let p = &mut spec["players"][0];
    p["bonds"] = json!({});
    p["units"][0]["items"] = json!(["chess_item_4_08_e_a"]);
    p["commandMarks"] = json!([{"uid":1,"tag":"eff_band22"}]);
    let mut data = crate::resolve(&spec);
    data["cells"] = json!(vec![87 & !16; 19 * 21]);
    let mut b = support::build(&spec, &data).unwrap();
    while foe(&b).is_none() {
        support::step(&mut b).unwrap();
        assert!(b.time() < 5.);
    }
    enter_fully(&mut b, 0);
    b.deal_skill_damage(
        foe(&b).unwrap(), 0, DamageType::True, 1.,
        simcore_engine::engine::DamagePath::NotApplicable,
        simcore_engine::engine::AttackType::Normal,
    );
    b
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn dissolution_needs_a_ready_piece_that_fits_before_killing() {
    let ranged = hand(9, 5, "chess_char_2_08_a");
    let mut b = dissolve(json!([ranged]));
    assert!(
        b.actors()[0].alive,
        "a ranged card alone cannot trigger the kill"
    );
    assert_eq!(b.bench_uids(0), [json!(9)]);
    knock_out(&mut b, 0);
    assert!(
        b.actors()[0].has_reborn_card(),
        "ordinary lethal damage still triggers M3"
    );

    let b = dissolve(json!([hand(8, 2, "chess_char_1_05_a"), ranged]));
    assert!(joined(&b, 8).is_some());
    assert!(!b.actors()[0].has_reborn_card());
    assert_eq!(b.bench_uids(0), [json!(1), json!(9)]);
}

fn unite(units: Value, right: &str) -> Battle {
    let mut spec = spec(units, json!({}));
    spec["kind"] = json!("unite");
    spec["flags"]["layerGainsEnabled"] = json!(false);
    spec["rect"]["c1"] = json!(18);
    let mut other = spec["players"][0].clone();
    other["seat"] = json!(1);
    other["playerId"] = json!("ai_1");
    other["colOffset"] = json!(8);
    other["units"] = json!([unit(9, right, 10, 3, 0)]);
    spec["players"].as_array_mut().unwrap().push(other);
    build(support::pack(), &spec)
}

fn partners(left: &str, right: &str) -> Battle {
    let mut b = unite(json!([unit(1, left, 10, 3, 0)]), right);
    advance(&mut b, 12.);
    b
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gnosis_resists_for_kjerag_on_both_seats() {
    let b = partners("chess_char_4_09_b", "chess_char_1_06_a");
    for i in [0, 1] {
        assert!(
            b.actors()[i]
                .buffs()
                .iter()
                .any(|f| f.status_key() == "resist"),
            "{i}"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn flametail_dodge_reaches_kazimierz_on_both_seats() {
    let b = partners("chess_char_5_24_b", "chess_char_1_04_a");
    for i in [0, 1] {
        assert!(
            b.actors()[i]
                .buffs()
                .iter()
                .any(|f| f.key == "flamtl:dodge"),
            "{i}"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn yu_counts_her_own_seat_but_shares_s3_recovery_across_seats() {
    for count in [3, 4] {
        let mut units = vec![unit(1, "chess_char_4_07_b", 10, 3, 2)];
        for i in 1..count {
            units.push(unit(i as u64 + 1, "chess_char_4_02_a", 10, i as i64 + 3, 0));
        }
        let mut b = unite(json!(units), "chess_char_1_04_a");
        advance(&mut b, 2.);
        let has = |b: &Battle, i: usize| {
            b.actors()[i]
                .buffs()
                .iter()
                .any(|f| f.key == "talent:yu:shelter")
        };
        assert_eq!(has(&b, 0), count == 4);
        assert!(!has(&b, count));
        crate::operator_field::cast(&mut b);
        advance(&mut b, 2.);
        assert_eq!(has(&b, count), count == 4, "own count {count}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn in_hand_lowers_the_floor_once_at_the_potential_threshold() {
    for (potentials, floor) in [
        (vec![], 0.),
        (vec![2], -3.),
        (vec![3], -4.),
        (vec![3, 2], -3.),
    ] {
        let mut spec = spec(json!([unit(1, "chess_char_1_04_a", 10, 3, 0)]), json!({}));
        spec["players"][0]["bench"] = potentials
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let mut card = hand(8 + i as u64, i as u64, "chess_char_5_21_a");
                card["potential"] = json!(p);
                card
            })
            .collect();
        let mut b = build(support::pack(), &spec);
        advance(&mut b, 1.);
        b.add_dp(0, -1000.);
        assert_eq!(b.available_dp(0), floor, "{potentials:?}");
        assert!(!b.spend_dp(0, 1., 0.));
        b.add_dp(0, 1.);
        assert!(b.spend_dp(0, 1., 0.));
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn egir_saves_all_three_switches_after_an_incompatible_fall() {
    let bench: Vec<_> = (0..3)
        .map(|i| {
            let mut card = hand(10 + i, i, "chess_char_1_03_a");
            card["bonds"] = json!(["egirShip"]);
            card
        })
        .collect();
    let mut spec = kazimierz_spec(json!(bench));
    let p = &mut spec["players"][0];
    p["bonds"] = json!({"egirShip":{"active":true,"tier":2,"count":6,"layers":0}});
    p["bondEffectOverrides"] = json!({"bondeffect_egir":"bondeffect_egir_2"});
    p["units"] = json!([
        unit(1, "chess_char_2_23_a", 9, 3, 0),
        unit(2, "chess_char_1_03_a", 9, 5, 0),
        unit(3, "chess_char_1_03_a", 9, 7, 0),
        unit(4, "chess_char_1_03_a", 9, 9, 0)
    ]);
    let mut data = crate::resolve(&spec);
    data["cells"] = json!(vec![87; 19 * 21]);
    data["cells"][9 * 21 + 3] = json!(87 & !4);
    let mut b = support::build(&spec, &data).unwrap();
    while foe(&b).is_none() {
        support::step(&mut b).unwrap();
        assert!(b.time() < 5.);
    }
    knock_out(&mut b, 0);
    assert!(joined(&b, 12).is_none());
    for i in 1..=3 {
        knock_out(&mut b, i);
        assert!(joined(&b, 13 - i).is_some(), "switch {i}");
    }
}
