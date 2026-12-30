use super::bench_entry::{foe, joined, kazimierz_spec, knock_out, start};
use crate::support;
use crate::trait_field::{advance, build, enemies, record_tag, slime_speed, spec, tagged, unit, wait_enemies};
use serde_json::{Value, json};
use simcore_engine::engine::{AttackType, Battle, DamageEvent, DamagePath, DeathReason, HealOptions, SkillActivation, SpGainOptions, SpSource, StatusEvent};
use simcore_model::combat::{DamageType, Status};

const DOC: &str = "chess_char_1_15_a";
const GUARD: &str = "chess_char_1_04_a";
const MAGE: &str = "chess_char_2_08_a";
const VICTORIAN: &str = "chess_char_1_05_a";

fn hurt(b: &mut Battle, unit: usize, kind: DamageType) -> f64 {
    b.actors_mut()[unit].set_full();
    let before = b.actors()[unit].hp();
    let foe = enemies(b)[0];
    b.deal_skill_damage(
        foe, unit, kind, 100.,
        simcore_engine::engine::DamagePath::NotApplicable,
        simcore_engine::engine::AttackType::Normal,
    );
    before - b.actors()[unit].hp()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn medical_shelter_competes_with_other_shelters_and_lets_true_damage_through() {
    let field = |bonds: Value| {
        let mut b = build(support::pack(), &spec(json!([unit(1, DOC, 10, 3, 0), unit(2, GUARD, 10, 4, 0)]), bonds));
        wait_enemies(&mut b, 1);
        b
    };
    let mut plain = field(json!({}));
    let mut b = field(json!({"docShip": {"active": true, "tier": 2, "count": 3, "layers": 100}}));
    let [arts, whole] = [DamageType::Arts, DamageType::True].map(|kind| hurt(&mut plain, 1, kind));
    let shelter = 0.15 + 0.0008 * 100.;
    assert!((hurt(&mut b, 1, DamageType::Arts) / arts - (1. - shelter)).abs() < 1e-6);
    assert_eq!(hurt(&mut b, 1, DamageType::True), whole);
    for (other, counts) in [(0.5, 0.5), (0.1, shelter)] {
        b.lease_protect([1], 0, |_, _| Some(other));
        assert!((hurt(&mut b, 1, DamageType::Arts) / arts - (1. - counts)).abs() < 1e-6, "{other}");
    }
    b.lease_protect([1], 0, |_, _| None);
    b.retreat(0, DeathReason::Retreat, false, false);
    advance(&mut b, 0.2);
    assert_eq!(hurt(&mut b, 1, DamageType::Arts), arts);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_raid_jump_moves_the_piece_and_its_successor_to_the_new_tile() {
    let jumped = |bench: bool| {
        let mut spec = spec(
            json!([unit(1, "chess_char_4_03_a", 10, 3, 1)]),
            json!({"raidShip": {"active": true, "tier": 1, "count": 2, "layers": 0}}),
        );
        if bench {
            spec["players"][0]["bench"] = json!([{"uid": 9, "kind": "chess", "chessId": GUARD, "items": [], "idx": 0,
                "bonds": ["raidShip"]}]);
        }
        slime_speed(&mut spec, 0., 0.);
        let mut b = build(support::pack(), &spec);
        let home = b.actors()[0].tile();
        while b.actors()[0].tile() == home || !b.actors()[0].alive {
            for j in enemies(&b) {
                b.reposition_enemy(j, (7., 10.));
            }
            support::step(&mut b).unwrap();
            assert!(b.time() < 20., "no jump");
        }
        (b, home)
    };
    let (mut b, home) = jumped(false);
    let landed = b.actors()[0].tile();
    assert_ne!(landed, home);
    knock_out(&mut b, 0);
    b.grant_reborn_card(0);
    while !b.actors()[0].alive {
        support::step(&mut b).unwrap();
        assert!(b.time() < 30., "it never came back");
    }
    assert_eq!(b.actors()[0].tile(), landed);

    let (mut b, _) = jumped(true);
    let landed = b.actors()[0].tile();
    b.mark_bench_switch(0, &["raidShip".into()]);
    knock_out(&mut b, 0);
    assert_eq!(b.actors()[joined(&b, 9).unwrap()].tile(), landed);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_siracusan_pulse_counts_the_abnormal_kinds_of_its_template() {
    for (kinds, pulses) in [
        ([Status::Stun, Status::Cold], true),
        ([Status::Stun, Status::Freeze], true),
        ([Status::Fear, Status::Stun], true),
        ([Status::Cold, Status::Freeze], false),
        ([Status::Levitate, Status::Stun], false),
        ([Status::Silence, Status::Stun], false),
    ] {
        let mut spec = spec(
            json!([unit(1, MAGE, 10, 3, 0)]),
            json!({"siracusaShip": {"active": true, "tier": 2, "count": 6, "layers": 0}}),
        );
        spec["players"][0]["bondEffectOverrides"]["bondeffect_siracusa"] = json!("bondeffect_siracusa_2");
        let mut b = build(support::pack(), &spec);
        let foes = wait_enemies(&mut b, 3);
        record_tag(&mut b, "bond:siracusa");
        for kind in kinds {
            b.apply_status(None, foes[0], StatusEvent::new(kind, 5.));
        }
        advance(&mut b, 1.1);
        assert_eq!(tagged(&b).iter().any(|hit| hit.0 == foes[0]), pulses, "{kinds:?}");
    }
}

// Six Victorians grant 40% ATK per item and another 40% per golden item.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn six_victorians_gain_attack_from_each_item_and_twice_from_golden_ones() {
    let attack = |items: &[&str], active: bool| {
        let mut wearer = unit(1, VICTORIAN, 10, 4, 0);
        wearer["items"] = json!(items);
        let bonds = json!({"victoriaShip": {"active": active, "tier": 2, "count": 6, "layers": 0}});
        let b = build(support::pack(), &spec(json!([wearer]), bonds));
        b.actors()[0].attack() / b.actors()[0].unit_content().unwrap().stats.atk
    };
    for (items, bonus) in [
        (&["chess_item_6_05_e_a"][..], 0.8),
        (&["chess_item_6_06_e_a"], 0.8),
        (&["chess_item_6_08_e_a"], 0.8),
        (&["chess_item_6_10_e_a"], 0.8),
        (&["chess_item_6_12_e_a"], 0.8),
        (&["chess_item_6_01_e_a"], 0.4),
        (&["chess_item_6_11_e_a"], 0.4),
        (&["chess_item_5_07_e_a"], 0.4),
        (&["chess_item_5_07_e_b"], 0.8),
        (&["chess_item_6_05_e_a", "chess_item_6_01_e_a"], 1.2),
    ] {
        let gain = attack(items, true) - attack(items, false);
        assert!((gain - bonus).abs() < 1e-6, "{items:?} {gain}");
    }
}

fn victorians(items: [&[&str]; 2]) -> Battle {
    let mut units = json!([
        unit(1, VICTORIAN, 9, 4, 0), unit(2, VICTORIAN, 11, 4, 0), unit(3, GUARD, 10, 4, 0)
    ]);
    for (i, items) in items.iter().enumerate() {
        units[i]["items"] = json!(items);
    }
    let mut spec = spec(units, json!({"victoriaShip": {"active": true, "tier": 2, "count": 6, "layers": 0}}));
    spec["players"][0]["bondEffectOverrides"]["bondeffect_victoria"] = json!("bondeffect_victoria_2");
    let mut b = build(support::pack(), &spec);
    wait_enemies(&mut b, 1);
    advance(&mut b, 1.);
    b
}

fn cast(b: &mut Battle, i: usize) {
    b.stop_skill(i);
    b.gain_skill_points(i, 1000., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    for _ in 0..300 {
        if b.activate_ready_skill(i, SkillActivation::StoredCharge) {
            return;
        }
        support::step(b).unwrap();
    }
    panic!("{i} could not cast");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn victorian_gear_is_lent_per_sharer_and_taken_back_when_he_leaves() {
    const CROWN: &str = "chess_item_6_01_e_a"; // ATK +50 %
    let mut b = victorians([&[CROWN], &[CROWN]]);
    let base = b.actors()[2].attack();
    let own = b.actors()[2].unit_content().unwrap().stats.atk;
    let gain = |b: &Battle| (b.actors()[2].attack() - base) / own;
    cast(&mut b, 0);
    assert!((gain(&b) - 0.5).abs() < 0.01, "{}", gain(&b));
    cast(&mut b, 1);
    assert!((gain(&b) - 1.).abs() < 0.01, "{}", gain(&b));
    b.retreat(0, DeathReason::Retreat, false, false);
    assert!((gain(&b) - 0.5).abs() < 0.01, "{}", gain(&b));
    advance(&mut b, 29.);
    cast(&mut b, 1);
    assert!((gain(&b) - 0.5).abs() < 0.01, "{}", gain(&b));
    advance(&mut b, 20.);
    assert!((gain(&b) - 0.5).abs() < 0.01, "a second cast extends the share: {}", gain(&b));
    advance(&mut b, 11.);
    assert!(gain(&b).abs() < 0.01, "{}", gain(&b));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_borrowed_beak_drains_only_while_the_sharer_is_present() {
    let mut b = victorians([&["chess_item_4_14_e_a"], &[]]);
    b.audit(true);
    let j = enemies(&b)[0];
    let drain = |b: &mut Battle| {
        b.lose_hp(2, 100., None, &[]);
        let before = b.actors()[2].hp();
        b.deal_damage(j, DamageEvent::classified(Some(2), DamageType::True, 100., DamagePath::NotApplicable, AttackType::Normal));
        assert_eq!(b.fault(), None);
        b.actors()[2].hp() - before
    };
    assert_eq!(drain(&mut b), 0.);
    cast(&mut b, 0);
    assert_eq!(drain(&mut b), 5.);
    b.retreat(0, DeathReason::Retreat, false, false);
    assert_eq!(drain(&mut b), 0.);
}

fn marked(bench: Value, items: &[&str]) -> Battle {
    let mut spec = kazimierz_spec(bench);
    let player = &mut spec["players"][0];
    player["bonds"] = json!({});
    player["units"][0]["items"] = json!(items);
    player["commandMarks"] = json!([{"uid": 1, "tag": "eff_band22"}]);
    start(&spec)
}

fn scratch(b: &mut Battle, unit: usize) {
    super::bench_entry::enter_fully(b, unit);
    let foe = foe(b).unwrap();
    b.deal_skill_damage(
        foe, unit, DamageType::True, 1.,
        simcore_engine::engine::DamagePath::NotApplicable,
        simcore_engine::engine::AttackType::Normal,
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn dissolution_calls_whoever_is_in_the_hand_when_the_operator_is_hurt() {
    let piece = |uid, idx, id| json!({"uid": uid, "kind": "chess", "chessId": id, "items": [], "idx": idx, "bonds": []});
    const COCOON: &str = "chess_item_4_08_e_a"; // revives once

    let mut b = marked(json!([piece(8, 0, GUARD), piece(9, 5, VICTORIAN)]), &[COCOON]);
    scratch(&mut b, 0);
    let arrived = joined(&b, 9).expect("the rightmost piece comes in");
    assert!(!b.actors()[0].alive && !b.actors()[0].has_reborn_card(), "the counted revives stay silent");
    assert!(b.bench_uids(0).contains(&json!(1)), "the operator waits in the freed slot");
    // The mark is the first operator's alone.
    scratch(&mut b, arrived);
    assert!(b.actors()[arrived].alive && joined(&b, 8).is_none());

    // The piece another rule called in first is no longer there to take over.
    let mut b = marked(json!([piece(9, 5, VICTORIAN)]), &[COCOON]);
    b.mark_bench_switch(1, &[]);
    knock_out(&mut b, 1);
    assert!(joined(&b, 9).is_some());
    scratch(&mut b, 0);
    assert!(b.actors()[0].alive, "the hand holds only a piece that waits to redeploy");
    knock_out(&mut b, 0);
    assert!(b.actors()[0].has_reborn_card(), "an ordinary fall still revives");

    let mut b = marked(json!([]), &[]);
    scratch(&mut b, 0);
    assert!(b.actors()[0].alive);
}

fn wearer(items: &[&str]) -> (Battle, usize) {
    let mut owner = unit(1, MAGE, 10, 3, 0);
    owner["items"] = json!(items);
    let mut spec = spec(json!([owner]), json!({}));
    spec["spawns"][0]["time"] = json!(3);
    let mut b = build(support::pack(), &spec);
    let foe = wait_enemies(&mut b, 1)[0];
    b.reposition_enemy(foe, (9., 10.));
    (b, foe)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn control_gear_answers_every_damage_the_wearer_deals() {
    let hits = |b: &mut Battle, foe: usize, count: usize| {
        for _ in 0..count {
            b.deal_damage(foe, crate::support::ordinary_damage(Some(0), DamageType::Arts, 10.));
        }
    };
    for (item, key, count) in [
        ("chess_item_3_07_e_a", "silence", 1),
        ("chess_item_3_10_e_a", "stun", 1),
        ("chess_item_2_03_e_a", "tremble", 200),
    ] {
        let (mut b, foe) = wearer(&[item]);
        if key == "tremble" {
            let mut owner = unit(1, GUARD, 10, 3, 0);
            owner["items"] = json!([item]);
            b = build(support::pack(), &spec(json!([owner]), json!({})));
            wait_enemies(&mut b, 1);
        }
        let foe = if key == "tremble" { enemies(&b)[0] } else { foe };
        let has = |b: &Battle| b.actors()[foe].buffs().iter().any(|buff| buff.status_key() == key);
        assert!(!has(&b), "{key}");
        let mut gauge = crate::support::ordinary_damage(Some(0), DamageType::Element, 10.);
        gauge.element = Some("burn");
        b.deal_damage(foe, gauge);
        assert!(!has(&b), "{key} from an elemental gauge");
        hits(&mut b, foe, count);
        assert!(has(&b), "{key}");
    }
    let (mut b, foe) = wearer(&["chess_item_3_10_e_a"]);
    advance(&mut b, 10.);
    hits(&mut b, foe, 1);
    assert!(!b.actors()[foe].buffs().iter().any(|buff| buff.status_key() == "stun"), "the window is over");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_shield_drone_answers_healing_the_wearer_gives_itself() {
    let (mut b, _) = wearer(&["chess_item_4_07_e_a"]);
    let shield = |b: &Battle| b.actors()[0].buffs().iter().any(|buff| buff.key == "item:shield_drone");
    for _ in 0..200 {
        b.lose_hp(0, 10., None, &[]);
        b.heal_with_options(0, 0, 10., HealOptions { regen: true, ..HealOptions::SELF });
    }
    assert!(!shield(&b), "recovery over time is no heal");
    for _ in 0..200 {
        b.lose_hp(0, 10., None, &[]);
        b.heal_with_options(0, 0, 10., HealOptions::SELF);
    }
    assert!(shield(&b));
}

fn both_seats(left: Value, right: Value) -> Battle {
    let mut spec = spec(json!([left]), json!({}));
    spec["kind"] = json!("unite");
    spec["rect"]["c1"] = json!(18);
    spec["flags"]["layerGainsEnabled"] = json!(false);
    let mut other = spec["players"][0].clone();
    other["playerId"] = json!("ai_1");
    other["seat"] = json!(1);
    other["colOffset"] = json!(8);
    other["units"] = json!([right]);
    spec["players"].as_array_mut().unwrap().push(other);
    let mut b = build(support::pack(), &spec);
    advance(&mut b, 1.);
    b
}

fn diy(uid: u64, char: &str, col: i64) -> Value {
    let mut unit = unit(uid, "chess_char_6_diy1_b", 10, col, 0);
    unit["diy"] = json!({"charId": char, "skillIndex": 0});
    unit
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn talents_over_the_whole_field_reach_the_partner() {
    const TANK_AURA: &str = "hsguma:def";
    let sniper = "chess_char_3_16_a"; // 空弦
    let mut other = unit(2, "chess_char_1_01_a", 10, 3, 0);
    other["chessId"] = json!(attack_sniper());
    let sp = |b: &mut Battle| {
        let before = b.actors()[1].skill_points();
        advance(b, 2.6);
        b.actors()[1].skill_points() - before
    };
    let mut b = both_seats(unit(1, sniper, 10, 3, 0), other.clone());
    assert_eq!(sp(&mut b), 1.);
    // Two of her still give one point at a time.
    let mut b = both_seats(unit(1, sniper, 10, 3, 0), unit(2, sniper, 10, 3, 0));
    let archets = sp(&mut b);
    assert!(archets <= 2., "{archets}");
    b.retreat(0, DeathReason::Retreat, false, false);
    let mut alone = both_seats(unit(1, GUARD, 10, 3, 0), other);
    assert_eq!(sp(&mut alone), 0.);

    let b = both_seats(diy(1, "char_136_hsguma", 3), diy(2, "char_136_hsguma", 3));
    for i in [0, 1] {
        assert_eq!(b.actors()[i].buffs().iter().filter(|buff| buff.key == TANK_AURA).count(), 1, "{i}");
    }
    let b = both_seats(diy(1, "char_136_hsguma", 3), unit(2, tank(), 10, 3, 0));
    assert!(b.actors()[1].buffs().iter().any(|buff| buff.key == TANK_AURA));

    let b = both_seats(diy(1, "char_103_angel", 3), unit(2, GUARD, 10, 3, 0));
    assert!(b.actors()[1].buffs().iter().any(|buff| buff.source == Some(0) && buff.mods()["hpPct"].is_number()));
}

fn attack_sniper() -> &'static str {
    find(|b| b.actors()[0].profession() == Some("SNIPER") && b.actors()[0].skill_sp_type() == Some(simcore_model::unit_content::SpType::Attack))
}

fn tank() -> &'static str {
    find(|b| b.actors()[0].profession() == Some("TANK"))
}

fn find(wanted: impl Fn(&Battle) -> bool) -> &'static str {
    let units = support::pack().effects()["units"].as_object().unwrap();
    units
        .iter()
        .filter(|(id, row)| id.ends_with("_a") && !id.contains("diy") && row["position"].is_string() && *id != "chess_char_3_16_a")
        .find(|(id, _)| wanted(&build(support::pack(), &spec(json!([unit(1, id, 10, 3, 0)]), json!({})))))
        .map(|(id, _)| id.as_str())
        .unwrap()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn five_elites_on_the_field_discount_skills_whatever_the_board_counted() {
    let cost = |elites: usize| {
        let units: Vec<_> = (0..5)
            .map(|i| unit(i as u64 + 1, if i < elites { "chess_char_1_07_b" } else { "chess_char_1_07_a" }, 10, i as i64 + 3, 0))
            .collect();
        let mut b = build(
            support::pack(),
            &spec(json!(units), json!({"suntShip": {"active": true, "tier": 1, "count": 4, "layers": 0}})),
        );
        advance(&mut b, 1.);
        b.actors()[0].current_sp_cost().unwrap()
    };
    assert!(cost(5) < cost(4));
}
