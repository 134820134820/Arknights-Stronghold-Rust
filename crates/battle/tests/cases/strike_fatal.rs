use crate::attack_field::{board_spec, build_board, cast, defender, exit, field, op, step};
use crate::health_field::setup_extra;
use crate::operator_field::enemy;
use serde_json::json;
use simcore_engine::engine::{Battle, Flag};
use simcore_model::combat::{DamageType, Status};

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ironhides_equipment_responds_to_damage_dealt_to_an_ally() {
    let mut robot = op("chess_char_5_22_b", 0, 6);
    robot["items"] = json!([
        "chess_item_3_14_e_a",
        "chess_item_6_12_e_a",
        "chess_item_4_14_e_a"
    ]);
    let mut b = field(vec![robot, defender(7)], 10, 1);
    b.lose_hp(0, 500., None, &[]);
    let before = b.actors()[0].hp();
    let hp = b.actors()[1].hp();
    b.deal_damage(1, crate::support::ordinary_damage(Some(0), DamageType::True, 500.));
    let loss = hp - b.actors()[1].hp();
    assert!(loss > 650., "{loss}");
    assert!((b.actors()[0].hp() - before - (loss - 150.) * 0.05).abs() < 1e-6);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn matterhorns_max_hp_waits_for_the_spell_even_after_the_first_hit_has_settled() {
    use simcore_engine::engine::{SpGainOptions, SpSource};
    let mut b = crate::operator_field::setup("chess_char_1_06_b", 1, 1, None, 60);
    b.gain_skill_points(0, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    let j = enemy(&b);
    let max = b.actors()[0].max_hp();
    b.deal_damage(0, crate::support::ordinary_damage(Some(j), DamageType::True, 10.));
    assert!(b.actors()[0].active);
    assert!(b.actors()[0].spell_pending());
    assert_eq!(b.actors()[0].max_hp(), max);
    step(&mut b, 2);
    assert!(b.actors()[0].max_hp() > max);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn meteorite_bomb_reduces_defense_before_its_own_damage() {
    let mut b = field(vec![op("chess_char_1_17_b", 1, 6)], 9, 2);
    b.hooks_mut().on_damage_calculate.on(0, false, |b, j, hit| {
        if hit.source == Some(0) && hit.is_skill {
            assert!(b.actors()[j].buffs().iter().any(|v| v.key == "meteo:def:1"));
            b.content_mut().get_or_default::<Count>().0 += 1;
        }
    });
    cast(&mut b);
    step(&mut b, 60);
    assert_eq!(b.content().get::<Count>().unwrap().0, 2);
}

#[derive(Default, Debug)]
struct Count(usize);

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_cloudbeast_chills_before_dealing_damage() {
    let mut b = field(vec![op("chess_char_2_05_a", 1, 6)], 8, 1);
    b.hooks_mut().on_damage_calculate.on(0, false, |b, j, hit| {
        if hit.tags.contains(&"cloudbeast") {
            assert!(b.actors()[j].flag(Flag::Cold));
            b.content_mut().get_or_default::<Count>().0 += 1;
        }
    });
    cast(&mut b);
    step(&mut b, 60);
    assert_eq!(b.content().get::<Count>().unwrap().0, 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gnosis_module_weakens_on_damage_output_but_not_credit() {
    let mut b = field(vec![op("chess_char_4_09_b", 1, 6)], 8, 1);
    let j = enemy(&b);
    b.deal_damage(
        j,
        crate::support::sourceless_damage(DamageType::Arts, 100., Some(0), Some(0)),
    );
    assert!(b.actors()[j].buff("weaken").is_none());
    b.deal_damage(j, crate::support::ordinary_damage(Some(0), DamageType::Arts, 100.));
    assert!(b.actors()[j].buff("weaken").is_some());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn typhons_sluggish_ends_with_her_skill_but_another_sources_continues() {
    for other in [false, true] {
        let mut b = crate::operator_field::scenario(
            "char_2012_typhon",
            2,
            1,
            Some("uniequip_003_typhon"),
            20,
            |s| {
                s["routes"][0]["start"] = serde_json::json!([9, 9]);
            },
        );
        let j = enemy(&b);
        cast(&mut b);
        crate::cast_field::open(&mut b);
        b.deal_damage(j, crate::support::ordinary_damage(Some(0), DamageType::Phys, 100.));
        assert!(b.actors()[j].buff("sluggish").is_some());
        if other {
            b.status(j, j, Status::Sluggish, 5.);
        }
        b.end_skill(0);
        assert_eq!(b.actors()[j].buff("sluggish").is_some(), other);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn typhons_first_rain_arrow_damages_before_the_stun() {
    #[derive(Debug)]
    struct Selected(u32);
    let mut b = crate::operator_field::scenario("char_2012_typhon", 2, 1, None, 20, |s| {
        s["routes"][0]["start"] = json!([9, 9]);
    });
    let j = enemy(&b);
    b.hooks_mut().on_attack_hit.on(100, false, |b, i, _, impact| {
        if i == 0 && impact.is_skill() && b.content().get::<Selected>().is_none() {
            let tick = b.tick;
            b.content_mut().insert(Selected(tick));
        }
    });
    b.hooks_mut().on_damage_calculate.on(0, false, |b, j, hit| {
        if hit.tags.contains(&"typhon:rain") && b.content().get::<Count>().is_none() {
            assert_eq!(b.tick - b.content().get::<Selected>().unwrap().0, 7);
            assert!(!b.actors()[j].flag(Flag::Stun));
            b.content_mut().insert(Count(1));
        }
    });
    cast(&mut b);
    for _ in 0..180 {
        step(&mut b, 1);
        if b.content().get::<Count>().is_some() {
            assert!(b.actors()[j].flag(Flag::Stun));
            return;
        }
    }
    panic!("no rain arrow");
}

fn enemy_strikes(foe: &str, status: Flag) -> Vec<bool> {
    #[derive(Debug)]
    struct Seen(Flag, Vec<bool>);
    let mut spec = board_spec(vec![defender(6)], foe, 7, 1);
    spec["enemyOverrides"][foe]["stats"]["atk"] = 100.into();
    spec["enemyOverrides"][foe]["stats"]["moveSpeed"] = 1.into();
    let mut b = build_board(spec);
    b.content_mut().insert(Seen(status, Vec::new()));
    b.hooks_mut().on_damage_calculate.on(0, false, |b, j, hit| {
        if j == 0 && hit.is_attack() && hit.source.is_some_and(|i| b.actors()[i].is_enemy()) {
            let present = b.actors()[j].flag(b.content().get::<Seen>().unwrap().0);
            b.content_mut().get_mut::<Seen>().unwrap().1.push(present);
        }
    });
    step(&mut b, 900);
    b.content().get::<Seen>().unwrap().1.clone()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn sythef_stuns_before_the_first_blow() {
    assert!(enemy_strikes("enemy_2034_sythef", Flag::Stun)[0]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn smgia_stuns_on_the_charged_blow() {
    let hits = enemy_strikes("enemy_2052_smgia", Flag::Stun);
    assert_eq!(&hits[..3], &[false, false, true]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn smsha_chills_before_the_first_bolt() {
    assert!(enemy_strikes("enemy_2050_smsha", Flag::Cold)[0]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_catapult_losing_its_target_during_windup_still_shells_that_position() {
    let foe = "enemy_10162_mnctpt";
    let mut spec = board_spec(vec![defender(4), defender(8)], foe, 10, 1);
    spec["enemyOverrides"][foe]["stats"]["atk"] = 100.into();
    let mut b = build_board(spec);
    step(&mut b, 16);
    let i = enemy(&b);
    for _ in 0..300 {
        if b.actors()[i].in_attack_state(b.time()) {
            break;
        }
        step(&mut b, 1);
    }
    assert!(b.actors()[i].in_attack_state(b.time()));
    b.actor_mut(0).set_position((7., 9.));
    exit(&mut b, 1, true);
    b.hooks_mut().on_damage_hit.on(0, false, |b, target, hit| {
        if target == 0 && hit.tags.contains(&"catapult:stone") && hit.off_target {
            b.content_mut().get_or_default::<Count>().0 += 1;
        }
    });
    step(&mut b, 120);
    assert_eq!(b.content_mut().get_or_default::<Count>().0, 3);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn medic_amiya_waits_for_the_opening_attack_and_can_be_interrupted() {
    for interrupt in [false, true] {
        let mut b = field(vec![op("chess_char_5_26_a", 1, 6)], 8, 1);
        let j = enemy(&b);
        b.hooks_mut().on_damage_hit.on(0, false, |b, _, hit| {
            if hit.tags.contains(&"amiya3:open") {
                b.content_mut().get_or_default::<Count>().0 += 1;
            }
        });
        cast(&mut b);
        crate::cast_field::open(&mut b);
        step(&mut b, 30);
        assert_eq!(b.content_mut().get_or_default::<Count>().0, 0);
        if interrupt {
            assert!(b.status(j, 0, Status::Stun, 1.));
        }
        step(&mut b, 10);
        assert_eq!(
            b.content_mut().get_or_default::<Count>().0,
            usize::from(!interrupt)
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn monstr_has_one_second_of_protection_on_return() {
    for fatal in [false, true] {
        let (mut b, _) = setup_extra(
            "chess_char_5_20_a",
            2,
            None,
            "enemy_1007_slime",
            Some("token_10050_monstr_prosts"),
            false,
        );
        step(&mut b, 40);
        let home = b.actors()[0].tile();
        cast(&mut b);
        step(&mut b, 35);
        assert_ne!(b.actors()[0].tile(), home);
        if fatal {
            b.lose_hp(0, 1e7, None, &[]);
            step(&mut b, 2);
        } else {
            b.end_skill(0);
        }
        assert_eq!(b.actors()[0].tile(), home);
        let lethal = |b: &mut Battle| {
            b.lose_hp(0, 1e7, None, &[]);
        };
        lethal(&mut b);
        assert!(b.actors()[0].is_alive(), "fatal={fatal}");
        step(&mut b, 32);
        lethal(&mut b);
        assert!(!b.actors()[0].is_alive());
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_hammer_holds_hoshigumas_negative_hp_one_short_of_the_limit() {
    for already_negative in [false, true] {
        let mut b = crate::operator_field::scenario("char_1044_hsgma2", 0, 1, None, 20, |s| {
            s["players"][0]["units"][0]["items"] = json!(["chess_item_3_08_e_a"]);
        });
        let j = enemy(&b);
        let strike = |b: &mut Battle, amount| {
            b.deal_damage(0, crate::support::ordinary_damage(Some(j), DamageType::True, amount));
        };
        if already_negative {
            let hp = b.actors()[0].hp();
            strike(&mut b, hp + 100.);
            assert!(!b.actors()[0].flag(Flag::Undeadable));
        }
        strike(&mut b, 1e7);
        assert!(b.actors()[0].flag(Flag::Undeadable));
        assert!(b.actors()[0].buff("talent:hsgma2:ego").is_some());
        // End only the window, without giving her time to regenerate the missing HP.
        b.actor_mut(0).remove("item:hammer:undeadable");
        strike(&mut b, 2.);
        assert!(!b.actors()[0].is_alive());
    }
}

fn two_seats(unit: serde_json::Value) -> Battle {
    let mut spec = board_spec(vec![unit], "enemy_1007_slime", 9, 1);
    spec["kind"] = json!("unite");
    spec["rect"]["c1"] = json!(18);
    spec["flags"]["layerGainsEnabled"] = json!(false);
    let mut other = spec["players"][0].clone();
    other["playerId"] = json!("ai_1");
    other["seat"] = json!(1);
    other["colOffset"] = json!(8);
    other["units"][0]["col"] = json!(8);
    spec["players"].as_array_mut().unwrap().push(other);
    let mut b = build_board(spec);
    step(&mut b, 40);
    b
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn same_uid_in_two_seats_spends_two_independent_hammers() {
    let mut unit = defender(6);
    unit["items"] = json!(["chess_item_3_08_e_a"]);
    let mut b = two_seats(unit);
    let j = enemy(&b);
    let lethal = |b: &mut Battle, i| {
        b.deal_damage(i, crate::support::ordinary_damage(Some(j), DamageType::True, 1e7));
    };
    lethal(&mut b, 0);
    assert!(b.actors()[0].flag(Flag::Undeadable));
    assert!(!b.actors()[1].flag(Flag::Undeadable));
    lethal(&mut b, 1);
    assert!(b.actors()[1].flag(Flag::Undeadable));
    step(&mut b, 270);
    for i in [0, 1] {
        assert!(b.actors()[i].is_alive());
        lethal(&mut b, i);
        assert!(!b.actors()[i].is_alive());
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_front_mark_from_the_other_seat_works_only_for_the_same_trait() {
    let mut b = two_seats(op("chess_char_2_08_a", 0, 4));
    let j = enemy(&b);
    let (x, y) = b.actors()[1].position();
    b.reposition_enemy(j, (x + 1., y));
    step(&mut b, 1);
    let damage =
        |b: &mut Battle| b.deal_damage(j, crate::support::ordinary_damage(Some(0), DamageType::True, 1000.));
    assert_eq!(damage(&mut b), 1500.);
    exit(&mut b, 1, true);
    assert_eq!(damage(&mut b), 1000.);
    let mut b = field(
        vec![op("chess_char_2_08_a", 0, 4), op("char_1013_chen2", 0, 8)],
        9,
        1,
    );
    let j = enemy(&b);
    assert_eq!(
        b.deal_damage(j, crate::support::ordinary_damage(Some(0), DamageType::True, 1000.)),
        1000.
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn front_marks_scale_non_attack_damage_for_chen_and_kichi() {
    for (id, skill) in [("char_1013_chen2", 0), ("chess_char_3_17_a", 1)] {
        let mut b = crate::operator_field::field(id, skill, 1);
        let j = enemy(&b);
        let hit = crate::support::ordinary_damage(Some(0), DamageType::True, 1000.);
        assert_eq!(b.deal_damage(j, hit), 1500., "{id}");
        let hit = crate::support::sourceless_damage(DamageType::True, 1000., Some(0), Some(0));
        assert_eq!(b.deal_damage(j, hit), 1000., "{id}");
    }
}
