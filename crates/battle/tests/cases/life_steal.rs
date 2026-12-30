use crate::equipment_field::{enemy, setup, start};
use crate::support;
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff, HealOptions, SkillActivation};
use simcore_model::combat::DamageType;

const BEAK: &str = "chess_item_4_14_e_a";

const SCYTHE: &str = "chess_item_6_10_e_a";

fn wounded(items: &[&str]) -> Battle {
    let mut b = start(&setup("chess_char_1_07_a", items));
    assert_eq!(b.lose_hp(0, 500., None, &[]), 500.);
    b
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn drain_reads_applied_damage_even_on_a_killing_blow() {
    for item in [BEAK, SCYTHE] {
        for hp in [2000., 1000., 100.] {
            let mut b = wounded(&[item]);
            let target = enemy(&b);
            let excess = b.actors()[target].hp() - hp;
            b.lose_hp(target, excess, None, &[]);
            let before = b.actors()[0].hp();
            let removed = b.deal_damage(target, crate::support::ordinary_damage(Some(0), DamageType::True, 1000.));
            assert_eq!(removed, hp.min(1000.));
            assert_eq!(b.actors()[0].hp() - before, 50., "{item} target hp={hp}");
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn drain_includes_bone_knife_riders_but_ignores_cancelled_hits() {
    for knife in ["chess_item_3_14_e_a", "chess_item_3_14_e_b"] {
        let mut b = wounded(&[BEAK, knife]);
        let target = enemy(&b);
        let before = b.actors()[0].hp();
        let mut hit = crate::support::ordinary_damage(Some(0), DamageType::True, 1000.);
        hit.cancel = true;
        b.deal_damage(target, hit);
        assert_eq!(b.actors()[0].hp(), before);
        let hp = b.actors()[target].hp();
        b.deal_damage(target, crate::support::ordinary_damage(Some(0), DamageType::True, 1000.));
        let damage = hp - b.actors()[target].hp();
        assert!(damage > 1000.);
        assert!((b.actors()[0].hp() - before - damage * 0.05).abs() < 1e-6);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn direct_hp_loss_is_not_a_damage_modifier_for_drain() {
    let mut b = wounded(&[BEAK]);
    let target = enemy(&b);
    let before = b.actors()[0].hp();
    assert_eq!(b.lose_hp(target, 1000., Some(0), &[]), 1000.);
    assert_eq!(b.actors()[0].hp(), before);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn only_equipment_drain_bypasses_heal_free() {
    for item in [BEAK, SCYTHE] {
        for flag in ["noHeal", "healFree"] {
            let mut b = wounded(&[item]);
            let mut buff = Buff::new("test:healing", Value::Null);
            buff.flags = json!({(flag):true});
            b.actor_mut(0).put(buff);
            let expected = if flag == "noHeal" { 50. } else { 0. };
            assert_eq!(b.heal_with_options(0, 0, 50., HealOptions::SELF), expected);
            let before = b.actors()[0].hp();
            let target = enemy(&b);
            b.deal_damage(target, crate::support::ordinary_damage(Some(0), DamageType::True, 1000.));
            assert_eq!(b.actors()[0].hp() - before, 50., "{item} {flag}");
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn scythe_blocks_ordinary_self_healing_only_during_the_skill() {
    for (item, ordinary, drain) in [("chess_item_6_09_e_a", 50., 0.), (SCYTHE, 0., 100.)] {
        let mut spec = setup("chess_char_1_07_b", &[item]);
        spec["players"][0]["units"][0]["skillIndex"] = json!(1);
        let mut b = start(&spec);
        b.lose_hp(0, 500., None, &[]);
        assert_eq!(b.heal_with_options(0, 0, 50., HealOptions::SELF), 50.);
        b.add_skill_charge(0);
        assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
        for _ in 0..60 {
            if b.actors()[0].active {
                break;
            }
            support::step(&mut b).unwrap();
        }
        assert!(b.actors()[0].active);
        assert_eq!(
            b.heal_with_options(0, 0, 50., HealOptions::SELF),
            ordinary,
            "{item}"
        );
        let before = b.actors()[0].hp();
        let target = enemy(&b);
        b.deal_damage(target, crate::support::ordinary_damage(Some(0), DamageType::True, 1000.));
        assert_eq!(b.actors()[0].hp() - before, drain);
        b.end_skill(0);
        assert!(!b.actors()[0].active);
        assert_eq!(b.heal_with_options(0, 0, 50., HealOptions::SELF), 50.);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn scythe_follows_the_replacement_cast() {
    use simcore_engine::engine::Flag;

    for cancel in [true, false] {
        let mut spec = setup("chess_char_5_17_a", &[SCYTHE]);
        spec["routes"][0]["start"] = json!([10, 5]);
        let mut b = start(&spec);
        // Saria S1 registers on an ally below half HP, then searches again
        // when the current normal attack's cooldown expires.
        for _ in 0..120 {
            if b.actors()[0].attack_cooldown() > 0.8 {
                break;
            }
            support::step(&mut b).unwrap();
        }
        assert!(b.actors()[0].attack_cooldown() > 0.8);
        b.add_skill_charge(0);
        let max = b.actors()[0].max_hp();
        b.lose_hp(0, max * 0.65, None, &[]);
        for _ in 0..6 {
            support::step(&mut b).unwrap();
            if b.actors()[0].replacing() {
                break;
            }
        }
        assert!(b.actors()[0].replacing());
        let blocked_while_waiting = b.actors()[0].flag(Flag::HealFree);
        if cancel {
            let options = HealOptions {
                ignore_heal_free: true,
                ..HealOptions::SELF
            };
            b.heal_with_options(0, 0, max * 0.4, options);
            assert!(b.actors()[0].hp_ratio() > 0.5);
        }
        for _ in 0..120 {
            support::step(&mut b).unwrap();
            if !b.actors()[0].replacing() {
                break;
            }
        }
        assert!(!b.actors()[0].replacing());
        assert_eq!(b.actors()[0].skill_casts(), u32::from(!cancel));
        if !cancel {
            assert!(b.actors()[0].flag(Flag::HealFree));
            for _ in 0..120 {
                support::step(&mut b).unwrap();
                if !b.actors()[0].active {
                    break;
                }
            }
            assert!(!b.actors()[0].active);
        }
        assert_eq!(b.heal_with_options(0, 0, 50., HealOptions::SELF), 50.);
        assert!(!blocked_while_waiting);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn heal_free_still_allows_passive_hp_recovery() {
    let mut b = wounded(&[]);
    let mut recovery = Buff::new("test:regen", json!({"hpRegen":30.}));
    recovery.flags = json!({"healFree":true});
    b.actor_mut(0).put(recovery);
    assert_eq!(b.heal_with_options(0, 0, 50., HealOptions::SELF), 0.);
    let before = b.actors()[0].hp();
    for _ in 0..30 {
        support::step(&mut b).unwrap();
    }
    assert_eq!(b.actors()[0].hp() - before, 30.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_passive_skill_neither_doubles_the_scythe_nor_bans_healing() {
    let mut spec = setup("chess_char_4_08_a", &[SCYTHE]);
    spec["players"][0]["units"][0]["skillIndex"] = json!(0);
    let mut b = start(&spec);
    for _ in 0..35 {
        support::step(&mut b).unwrap();
    }
    assert!(b.actors()[0].active);
    let core = b.actors()[0].buffs().iter().find(|buff| buff.key.ends_with(":core")).unwrap();
    assert_eq!(core.mods()["aspd"], json!(30.));
    b.lose_hp(0, 500., None, &[]);
    assert_eq!(b.heal_with_options(0, 0, 50., HealOptions::SELF), 50.);
    let before = b.actors()[0].hp();
    let target = enemy(&b);
    b.deal_damage(target, crate::support::ordinary_damage(Some(0), DamageType::True, 1000.));
    assert_eq!(b.actors()[0].hp() - before, 50.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_scythe_doubles_its_stats_the_moment_the_skill_starts_and_ends() {
    let mut spec = setup("chess_char_1_07_b", &[SCYTHE]);
    spec["players"][0]["units"][0]["skillIndex"] = json!(1);
    let mut b = start(&spec);
    let speed = |b: &Battle| {
        b.actors()[0].buffs().iter().find(|buff| buff.key.ends_with(":core")).unwrap().mods()["aspd"].clone()
    };
    assert_eq!(speed(&b), json!(30.));
    b.add_skill_charge(0);
    assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
    while !b.actors()[0].active {
        support::step(&mut b).unwrap();
    }
    assert_eq!(speed(&b), json!(60.));
    b.end_skill(0);
    assert_eq!(speed(&b), json!(30.));
}
