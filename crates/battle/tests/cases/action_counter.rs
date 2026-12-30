use crate::equipment_field::{setup, start};
use crate::support;
use serde_json::json;
use simcore_engine::engine::{Battle, SkillActivation, SpGainOptions, SpSource, StatusEvent};
use simcore_model::combat::{DamageType, Status};

fn accelerator_speed(b: &Battle) -> f64 {
    b.actors()[0]
        .buffs()
        .iter()
        .find(|buff| buff.key.ends_with(":kine"))
        .map_or(0., |buff| buff.mods()["aspd"].as_f64().unwrap())
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn accelerator_counts_attacks() {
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
    b.deal_damage(0, crate::support::ordinary_damage(None, DamageType::True, 500.));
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
fn accelerator_counts_the_chain_spell_only_at_its_cast() {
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

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn accelerator_counts_an_attack_as_it_starts() {
    let mut b = start(&setup("chess_char_1_07_a", &["chess_item_6_07_e_a"]));
    for _ in 0..200 {
        if accelerator_speed(&b) > 0. {
            break;
        }
        support::step(&mut b).unwrap();
    }
    assert_eq!((accelerator_speed(&b), b.actors()[0].attack_count()), (2., 0));
    b.apply_status(None, 0, StatusEvent::new(Status::Stun, 1.));
    for _ in 0..25 {
        support::step(&mut b).unwrap();
    }
    assert_eq!((accelerator_speed(&b), b.actors()[0].attack_count()), (2., 0));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn accelerator_counts_a_skill_that_only_buffs() {
    let mut spec = setup("chess_char_1_16_a", &["chess_item_6_07_e_a"]);
    spec["routes"][0]["start"] = json!([10, 9]);
    let mut b = start(&spec);
    let skill = b.actors()[0].skill_definition().unwrap();
    assert!(skill.replacement.is_none(), "{}", skill.id);
    let before = (accelerator_speed(&b), b.actors()[0].skill_casts());
    b.gain_skill_points(0, 200., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
    assert_eq!(b.actors()[0].skill_casts(), before.1 + 1);
    assert_eq!(accelerator_speed(&b), before.0 + 2.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_blast_crossbow_blasts_flyers_for_a_ground_only_carrier() {
    const FLYER: &str = "enemy_1005_yokai";
    let mut spec = setup("chess_char_1_10_a", &["chess_item_6_08_e_a"]);
    spec["spawns"].as_array_mut().unwrap().push(json!({"time":0.1,"enemyKey":FLYER,"count":1,"routeIndex":0}));
    spec["enemyOverrides"][FLYER] = json!({"stats":{"atk":0,"maxHp":1.0e9,"def":0,"res":0,"moveSpeed":0.01}});
    let mut b = start(&spec);
    let find = |b: &Battle, key: &str| b.actors().iter().position(|a| a.key() == key).unwrap();
    let (ground, flyer) = (find(&b, "enemy_1007_slime"), find(&b, FLYER));
    let run = |b: &mut Battle, done: &dyn Fn(&Battle) -> bool| {
        for _ in 0..2400 {
            // Both in the range, further apart than the blast reaches.
            b.actor_mut(ground).set_position((6.49, 10.));
            b.actor_mut(flyer).set_position((4.51, 10.));
            support::step(b).unwrap();
            if done(b) {
                return true;
            }
        }
        false
    };
    let full = b.actors()[flyer].hp();
    assert!(run(&mut b, &|b| accelerator_speed(b) == 120.));
    assert_eq!(b.actors()[flyer].hp(), full);
    assert!(run(&mut b, &|b| b.actors()[flyer].hp() < full));
}
