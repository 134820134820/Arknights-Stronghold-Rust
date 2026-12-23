use crate::equipment_field::{setup, start};
use crate::support;
use serde_json::json;
use simcore_engine::engine::{Battle, DamageEvent, SkillActivation};
use simcore_model::combat::DamageType;

fn accelerator_speed(b: &Battle) -> f64 {
    b.actors()[0]
        .buffs()
        .iter()
        .find(|buff| buff.key.ends_with(":kine"))
        .map_or(0., |buff| buff.mods()["aspd"].as_f64().unwrap())
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn accelerator_counts_actions_not_drain_ticks() {
    let item = "chess_item_6_07_e_a";
    for items in [vec![item], vec![item, "chess_item_4_14_e_a"]] {
        let mut b = start(&setup("chess_char_1_07_a", &items));
        for _ in 5..80 {
            support::step(&mut b).unwrap();
        }
        assert_eq!(b.actors()[0].attack_count(), 3);
        assert_eq!(b.actors()[0].hp(), b.actors()[0].max_hp());
        assert_eq!(accelerator_speed(&b), 6., "{items:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn accelerator_counts_a_medics_healing_attack_once() {
    let mut b = start(&setup("chess_char_4_22_a", &["chess_item_6_07_e_a"]));
    let hp = b.actors()[0].hp();
    b.deal_damage(0, DamageEvent::new(None, DamageType::True, 500.));
    for _ in 0..100 {
        support::step(&mut b).unwrap();
        if b.actors()[0].hp() > hp - 500. {
            break;
        }
    }
    assert!(b.actors()[0].hp() > hp - 500.);
    assert_eq!(b.actors()[0].attack_count(), 1);
    assert_eq!(accelerator_speed(&b), 2.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn accelerator_counts_one_healing_spell_before_it_reaches_two_patients() {
    let mut spec = setup("chess_char_5_17_b", &["chess_item_6_07_e_a"]);
    spec["players"][0]["units"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "uid":2,"kind":"chess","chessId":"chess_char_1_07_a","row":10,"col":4,
            "dir":"RIGHT","items":[],"skillIndex":0,"potential":6
        }));
    spec["players"][0]["units"][0]["skillIndex"] = json!(1);
    spec["routes"][0]["start"] = json!([10, 9]);
    let mut b = start(&spec);
    for unit in [0, 1] {
        b.lose_hp(unit, 500., None, &[]);
    }
    let before = [0, 1].map(|i| b.actors()[i].hp());
    b.add_skill_charge(0);
    assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
    for _ in 0..60 {
        if b.actors()[0].skill_casts() == 1 {
            break;
        }
        support::step(&mut b).unwrap();
    }
    assert_eq!(b.actors()[0].skill_casts(), 1);
    assert_eq!([0, 1].map(|i| b.actors()[i].hp()), before);
    assert_eq!(accelerator_speed(&b), 2.);
    for _ in 0..90 {
        support::step(&mut b).unwrap();
        if b.actors()[1].hp() > before[1] {
            break;
        }
    }
    for i in [0, 1] {
        assert!(b.actors()[i].hp() > before[i]);
    }
    assert_eq!(b.actors()[0].attack_count(), 0);
    assert_eq!(accelerator_speed(&b), 2.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn accelerator_does_not_count_the_chain_spell_again_at_launch() {
    let mut spec = setup("chess_char_3_03_b", &["chess_item_6_07_e_a"]);
    spec["players"][0]["units"][0]["skillIndex"] = json!(1);
    let mut b = start(&spec);
    b.add_skill_charge(0);
    assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
    for _ in 0..60 {
        if b.actors()[0].skill_casts() == 1 {
            break;
        }
        support::step(&mut b).unwrap();
    }
    assert_eq!(b.actors()[0].skill_casts(), 1);
    assert_eq!(b.actors()[0].attack_count(), 0);
    assert_eq!(accelerator_speed(&b), 2.);
    for _ in 0..90 {
        support::step(&mut b).unwrap();
        if b.actors()[0].attack_count() > 0 {
            break;
        }
    }
    assert_eq!(b.actors()[0].attack_count(), 1);
    assert_eq!(accelerator_speed(&b), 2.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn accelerator_counts_a_replacement_heal_only_once() {
    let mut spec = setup("chess_char_5_17_a", &["chess_item_6_07_e_a"]);
    spec["routes"][0]["start"] = json!([10, 9]);
    let mut b = start(&spec);
    let max = b.actors()[0].max_hp();
    b.lose_hp(0, max * 0.65, None, &[]);
    b.add_skill_charge(0);
    for _ in 0..120 {
        support::step(&mut b).unwrap();
        if b.actors()[0].attack_count() > 0 {
            break;
        }
    }
    assert_eq!(b.actors()[0].skill_casts(), 1);
    assert_eq!(b.actors()[0].attack_count(), 1);
    assert_eq!(accelerator_speed(&b), 2.);
}
