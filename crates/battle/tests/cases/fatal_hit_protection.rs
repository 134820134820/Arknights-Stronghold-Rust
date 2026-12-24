use crate::damage_field::{field, start, step};
use serde_json::json;
use simcore_engine::engine::{Battle, DamageEvent};
use simcore_model::combat::DamageType;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn sturdy_hammers_share_the_first_fatal_hit_window() {
    let plain = "chess_item_3_08_e_a";
    let gold = "chess_item_3_08_e_b";
    for items in [vec![plain], vec![gold], vec![plain, gold], vec![gold, gold]] {
        let mut spec = field(&["1_08"]);
        spec["players"][0]["units"][0]["items"] = json!(items);
        let (mut b, enemy) = start(&spec);
        let lethal = || DamageEvent::new(Some(enemy), DamageType::True, 100000.);
        b.deal_damage(0, lethal());
        assert!(b.actors()[0].alive, "{items:?} first hit");
        step(&mut b, 7 * 30);
        b.deal_damage(0, lethal());
        assert!(b.actors()[0].alive, "{items:?} at 7 seconds");
        step(&mut b, 2 * 30);
        b.deal_damage(0, lethal());
        assert!(!b.actors()[0].alive, "{items:?} at 9 seconds");
    }
}

fn overlapping_graves(first: usize) -> (Battle, usize) {
    let mut spec = field(&["4_20", "4_20", "1_08"]);
    for i in 0..2 {
        spec["players"][0]["units"][i]["skillIndex"] = json!(2);
    }
    let (mut b, enemy) = start(&spec);
    for i in [first, 1 - first] {
        assert!(b.in_current_range(i, 2));
        b.add_skill_charge(i);
        assert!(b.activate_ready_skill(i, simcore_engine::engine::SkillActivation::StoredCharge));
        step(&mut b, 5);
    }
    let lethal = || DamageEvent::new(Some(enemy), DamageType::True, 100000.);
    b.deal_damage(2, lethal());
    assert!(b.actors()[2].alive);
    step(&mut b, 5 * 30);
    b.deal_damage(2, lethal());
    assert!(b.actors()[2].alive);
    step(&mut b, 2 * 30);
    assert!(b.actors()[0].active && b.actors()[1].active);
    (b, enemy)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn overlapping_graves_cannot_chain_while_first_aura_remains() {
    let (mut b, enemy) = overlapping_graves(1);
    b.deal_damage(2, DamageEvent::new(Some(enemy), DamageType::True, 100000.));
    assert!(!b.actors()[2].alive);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn overlapping_graves_promote_the_waiting_aura_after_first_ends() {
    for first in [0, 1] {
        let (mut b, enemy) = overlapping_graves(first);
        b.end_skill(first);
        b.deal_damage(2, DamageEvent::new(Some(enemy), DamageType::True, 100000.));
        assert!(b.actors()[2].alive);
    }
}

/// The kinds of hammer held are counted twice a second, so one that falls between two counts shows at the next.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_ultimate_hammer_loses_the_kinds_of_fallen_holders_at_the_next_count() {
    let items = ["chess_item_6_11_e_a", "chess_item_3_08_e_a", "chess_item_4_05_e_a"];
    let mut spec = field(&["1_08", "1_08", "1_08"]);
    for (i, item) in items.into_iter().enumerate() {
        spec["players"][0]["units"][i]["items"] = json!([item]);
    }
    let (mut b, _) = start(&spec);
    step(&mut b, 31);
    let attack = |b: &Battle| b.actors()[0].attack();
    let mut seen = vec![attack(&b)];
    for holder in [1, 2] {
        b.retreat(holder, simcore_engine::engine::DeathReason::Killed, true, false);
        step(&mut b, 4);
    }
    for _ in 0..3 {
        seen.push(attack(&b));
        step(&mut b, 8);
    }
    let kind = (seen[0] - seen[3]) / 2.;
    assert!(kind > 1., "{seen:?}");
    assert!((seen[1] - seen[0]).abs() < 1e-6, "before the next count: {seen:?}");
}
