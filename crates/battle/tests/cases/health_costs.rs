use crate::health_field::{Notices, observe, setup, setup_extra, step, with_mon3tr};
use simcore_engine::engine::{Battle, DamageEvent};
use simcore_model::combat::DamageType;

fn notices(b: &Battle) -> usize {
    b.content().get::<Notices>().map_or(0, |v| v.0)
}

fn activate(b: &mut Battle) {
    use simcore_engine::engine::{SkillActivation, SpGainOptions, SpSource};
    b.gain_skill_points(0, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
}

fn check_cost(b: &mut Battle, target: usize) {
    assert!(b.actors()[target].hp_ratio() < 0.999, "no HP cost");
    assert_eq!(notices(b), 0, "self cost dispatched a hit");
    b.deal_damage(target, DamageEvent::new(Some(target), DamageType::True, 1.));
    assert_eq!(notices(b), 1, "normal damage still notifies");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cost_zuole_s2() {
    let (mut b, e) = setup("char_4121_zuole", 1, None, "enemy_1007_slime");
    observe(&mut b, 0);
    b.reposition_enemy(e, (3., 9.));
    activate(&mut b);
    step(&mut b, 32);
    let boost = |b: &Battle| {
        let buff = b.actors()[0]
            .buffs()
            .iter()
            .find(|v| v.key == "talent:zuole:berserk")
            .unwrap();
        (
            buff.mods()["aspd"].as_f64().unwrap(),
            buff.mods()["spRecoveryFlat"].as_f64().unwrap(),
        )
    };
    let (aspd, sp) = boost(&b);
    assert!(aspd > 0. && sp > 0.);
    check_cost(&mut b, 0);
    let max = b.actors()[0].max_hp();
    b.actor_mut(0).set_current_hp(max * 0.85);
    step(&mut b, 2);
    let (less_aspd, less_sp) = boost(&b);
    assert!(less_aspd < aspd && less_sp < sp);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cost_huang_s3() {
    let (mut b, e) = setup("char_017_huang", 2, None, "enemy_1007_slime");
    observe(&mut b, 0);
    b.reposition_enemy(e, (3., 9.));
    activate(&mut b);
    step(&mut b, 70);
    b.end_skill(0);
    check_cost(&mut b, 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cost_kazema_s2() {
    let (mut b, e) = setup("chess_char_3_23_a", 1, None, "enemy_1007_slime");
    observe(&mut b, 0);
    b.reposition_enemy(e, (3., 9.));
    activate(&mut b);
    step(&mut b, 4);
    check_cost(&mut b, 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cost_kazema_s1() {
    let (mut b, e) = setup("chess_char_3_23_a", 0, None, "enemy_1007_slime");
    observe(&mut b, 0);
    b.reposition_enemy(e, (3., 9.));
    activate(&mut b);
    step(&mut b, 105);
    check_cost(&mut b, 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cost_meltdown() {
    let (mut b, m, _) = with_mon3tr();
    observe(&mut b, m);
    activate(&mut b);
    step(&mut b, 30);
    b.end_skill(0);
    check_cost(&mut b, m);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cost_blaze2_s2() {
    let (mut b, e) = setup("chess_char_6_02_a", 1, None, "enemy_1007_slime");
    observe(&mut b, 0);
    b.reposition_enemy(e, (3., 9.));
    activate(&mut b);
    step(&mut b, 105);
    check_cost(&mut b, 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cost_blaze2_s3() {
    let (mut b, e) = setup("chess_char_6_02_a", 2, None, "enemy_1007_slime");
    observe(&mut b, 0);
    b.reposition_enemy(e, (3., 9.));
    activate(&mut b);
    step(&mut b, 105);
    check_cost(&mut b, 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cost_phenxi_s1() {
    let (mut b, e) = setup("char_300_phenxi", 0, None, "enemy_1007_slime");
    observe(&mut b, 0);
    b.reposition_enemy(e, (3., 9.));
    step(&mut b, 60);
    check_cost(&mut b, 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cost_surtr_s3() {
    let (mut b, e) = setup("chess_char_6_13_a", 2, None, "enemy_1007_slime");
    observe(&mut b, 0);
    b.reposition_enemy(e, (3., 9.));
    activate(&mut b);
    step(&mut b, 140);
    check_cost(&mut b, 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cost_horn_s3() {
    let (mut b, e) = setup("char_4039_horn", 2, None, "enemy_1007_slime");
    observe(&mut b, 0);
    b.reposition_enemy(e, (6., 9.));
    activate(&mut b);
    step(&mut b, 500);
    check_cost(&mut b, 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cost_mizuki_s3() {
    let (mut b, e) = setup("chess_char_4_11_a", 2, None, "enemy_1007_slime");
    observe(&mut b, 0);
    b.reposition_enemy(e, (3., 9.));
    activate(&mut b);
    step(&mut b, 105);
    check_cost(&mut b, 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cost_ghost2_s3() {
    let (mut b, e) = setup("chess_char_4_10_a", 2, None, "enemy_1007_slime");
    observe(&mut b, 0);
    b.reposition_enemy(e, (3., 9.));
    activate(&mut b);
    step(&mut b, 105);
    check_cost(&mut b, 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cost_utage_s2() {
    let (mut b, _) = setup_extra("chess_char_2_16_a", 1, None, "enemy_1007_slime", None, true);
    step(&mut b, 36);
    check_cost(&mut b, 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cost_bldsk_s2() {
    let (mut b, e) = setup("chess_char_4_26_a", 1, None, "enemy_1007_slime");
    observe(&mut b, 0);
    b.reposition_enemy(e, (3., 9.));
    activate(&mut b);
    step(&mut b, 75);
    check_cost(&mut b, 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cost_skadi2_s3() {
    let (mut b, e) = setup("chess_char_6_03_a", 2, None, "enemy_1007_slime");
    observe(&mut b, 0);
    b.reposition_enemy(e, (3., 9.));
    activate(&mut b);
    step(&mut b, 75);
    check_cost(&mut b, 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cost_ifrit_s3() {
    let (mut b, e) = setup("char_134_ifrit", 2, None, "enemy_1007_slime");
    observe(&mut b, 0);
    b.reposition_enemy(e, (3., 9.));
    activate(&mut b);
    step(&mut b, 75);
    check_cost(&mut b, 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cost_hodrer_s3() {
    let (mut b, _) = setup("chess_char_4_21_a", 2, None, "enemy_1007_slime");
    observe(&mut b, 0);
    activate(&mut b);
    step(&mut b, 150);
    assert_eq!(b.actors()[0].max_hp() - b.actors()[0].hp(), 300.);
    check_cost(&mut b, 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cost_monstr_s3() {
    let (mut b, _) = setup_extra(
        "chess_char_5_20_a",
        2,
        None,
        "enemy_1007_slime",
        Some("token_10050_monstr_prosts"),
        false,
    );
    observe(&mut b, 0);
    step(&mut b, 40);
    activate(&mut b);
    step(&mut b, 75);
    check_cost(&mut b, 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cost_prosts() {
    let (mut b, _) = setup_extra(
        "chess_char_5_20_a",
        0,
        None,
        "enemy_1007_slime",
        Some("token_10050_monstr_prosts"),
        false,
    );
    observe(&mut b, 1);
    step(&mut b, 120);
    check_cost(&mut b, 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cost_phantom() {
    let (mut b, _) = setup_extra(
        "chess_char_4_22_a",
        2,
        None,
        "enemy_1007_slime",
        Some("token_10003_cgbird_bird"),
        false,
    );
    observe(&mut b, 1);
    step(&mut b, 120);
    check_cost(&mut b, 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cost_pile() {
    let (mut b, _) = setup_extra(
        "chess_char_4_15_a",
        1,
        None,
        "enemy_1007_slime",
        Some("token_10027_ironmn_pile2"),
        false,
    );
    observe(&mut b, 1);
    step(&mut b, 120);
    let hp = b.actors()[1].hp();
    assert!(hp > 0. && hp < b.actors()[1].max_hp());
    assert_eq!(notices(&b), 0);
    // Unlike its own upkeep, ordinary damage is blocked by the platform's invulnerability.
    b.deal_damage(1, DamageEvent::new(Some(0), DamageType::True, 10.));
    assert_eq!(b.actors()[1].hp(), hp);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cost_crab() {
    let (mut b, _) = setup_extra(
        "chess_char_4_15_a",
        2,
        None,
        "enemy_1007_slime",
        Some("token_10027_ironmn_pile3"),
        false,
    );
    observe(&mut b, 1);
    use simcore_engine::engine::{SkillActivation, SpGainOptions, SpSource};
    b.gain_skill_points(1, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!(b.activate_ready_skill(1, SkillActivation::StoredCharge));
    step(&mut b, 30);
    assert!(b.actors()[1].hp_ratio() < 0.999, "no HP cost");
    assert_eq!(notices(&b), 0);
    let hp = b.actors()[1].hp();
    b.deal_damage(1, DamageEvent::new(Some(0), DamageType::True, 10.));
    assert!(b.actors()[1].hp() >= hp);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cost_geek_trait() {
    for id in ["char_225_haak", "char_1041_angel2"] {
        let (mut b, _) = setup(id, 0, None, "enemy_1007_slime");
        observe(&mut b, 0);
        step(&mut b, 35);
        check_cost(&mut b, 0);
        b.actor_mut(0).set_current_hp(2.);
        step(&mut b, 35);
        assert_eq!(b.actors()[0].hp(), 1.);
        assert_eq!(notices(&b), 1);
    }
}
