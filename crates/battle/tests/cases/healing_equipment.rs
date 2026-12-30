use crate::damage_field::{check, field, hit, start, step, ursus};
use serde_json::json;
use simcore_engine::engine::{Battle};
use simcore_model::combat::DamageType;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn aid_is_applied_between_two_hits_in_the_same_frame() {
    for equipped in [false, true] {
        let mut spec = field(&["1_10", "1_12"]);
        if equipped {
            spec["players"][0]["units"][0]["items"] = json!(["chess_item_2_09_e_a"]);
        }
        let (mut b, enemy) = start(&spec);
        assert!(b.in_current_range(0, 1));
        let max = b.actors()[1].max_hp();
        let hit = |amount| crate::support::ordinary_damage(Some(enemy), DamageType::True, amount);
        b.deal_damage(1, hit(max * 0.5));
        check(b.actors()[1].hp(), max * 0.5);
        b.deal_damage(1, hit(max * 0.3));
        check(b.actors()[1].hp(), max * if equipped { 0.55 } else { 0.2 });
        b.deal_damage(1, hit(max * 0.25));
        assert_eq!(b.actors()[1].alive, equipped);
        if equipped {
            check(b.actors()[1].hp(), max * 0.30);
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn aid_marks_each_kit_before_its_own_heal_event() {
    for copies in [1, 2] {
        let mut spec = field(&["1_10", "1_12"]);
        spec["players"][0]["units"][0]["items"] = json!(vec!["chess_item_2_09_e_a"; copies]);
        let (mut b, enemy) = start(&spec);
        let max = b.actors()[1].max_hp();
        b.deal_damage(
            1,
            crate::support::ordinary_damage(Some(enemy), DamageType::True, max * 0.9),
        );
        check(b.actors()[1].hp(), max * (0.1 + 0.35 * copies as f64));
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn supplements_each_have_their_own_cap() {
    let a = "chess_item_3_13_e_a";
    let z = "chess_item_3_13_e_b";
    for (items, expected) in [
        (vec![a], 12.),
        (vec![a, z], 36.),
        (vec![z, a], 36.),
        (vec![a, a], 24.),
        (vec![z, z], 48.),
    ] {
        let (mut b, t) = ursus(3, &items);
        let layers = |b: &Battle| b.field_effects(0).layers.live("ursusShip");
        let base = layers(&b);
        for _ in 0..14 {
            hit(&mut b, 0, t);
            step(&mut b, 2);
        }
        check(layers(&b) - base, expected);
    }
}
