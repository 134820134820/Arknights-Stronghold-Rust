use crate::operator_field::{advance, cast, close, enemy, field, scenario, setup};
use crate::support;
use serde_json::json;
use simcore_engine::unit_content::DamageType;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_executor_dodges_both_types_through_half_ammo() {
    let mut b = setup("char_1032_excu2", 0, 1, Some("uniequip_003_excu2"), 20);
    let j = enemy(&b);
    cast(&mut b);
    for _ in 0..60 {
        if b.actors()[0].active {
            break;
        }
        support::step(&mut b).unwrap();
    }
    assert!(b.actors()[0].active);
    b.reposition_enemy(j, (1., 9.));
    let full = b.actors()[0].skill_rounds();
    let half = full.div_ceil(2);
    for (rounds, enabled) in [(full, true), (half, true), (half - 1, false)] {
        b.spend_skill_ammo(0, b.actors()[0].skill_rounds() - rounds, None);
        assert_eq!(b.actors()[0].skill_rounds(), rounds);
        let dodge = |b: &simcore_engine::engine::Battle| {
            b.actors()[0].buffs().iter().any(|x| x.key == "excu2:ammoDodge")
        };
        assert!(dodge(&b));
        advance(&mut b, 6);
        assert_eq!(dodge(&b), enabled);
        for kind in [DamageType::Phys, DamageType::Arts] {
            let dodges = (0..60)
                .filter(|_| b.deal_damage(0, crate::support::ordinary_damage(Some(j), kind, 10.)) == 0.)
                .count();
            eprintln!("{kind:?} {rounds}/{full} dodged {dodges}");
            assert_eq!(dodges > 0, enabled);
            assert!(dodges < 60);
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_mudrock_scales_non_sarkaz_damage_after_defense() {
    let mut b = scenario(
        "char_311_mudrok",
        0,
        1,
        Some("uniequip_003_mudrok"),
        15,
        |s| s["enemyOverrides"]["enemy_1007_slime"]["stats"]["def"] = json!(200),
    );
    let j = enemy(&b);
    for (kind, expected) in [
        (DamageType::True, 1000.),
        (DamageType::Phys, 960.),
        (DamageType::Arts, 1200.),
    ] {
        close(
            b.deal_damage(j, crate::support::ordinary_damage(Some(0), kind, 1000.)),
            expected,
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_mudrock_awake_scales_base_interval() {
    let mut b = field("char_311_mudrok", 2, 1);
    let base = b.actors()[0].interval();
    close(base, 1.6);
    cast(&mut b);
    advance(&mut b, 360);
    close(b.actors()[0].interval(), base * 0.7);
    advance(&mut b, 600);
    close(b.actors()[0].interval(), base);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_gavial_phys_resistance_also_works_with_s2() {
    for skill in [0, 1, 2] {
        let mut b = setup(
            "char_1026_gvial2",
            skill,
            1,
            Some("uniequip_003_gvial2"),
            20,
        );
        let j = enemy(&b);
        let amount = b.actors()[0].defense() + 500.;
        close(
            b.deal_damage(0, crate::support::ordinary_damage(Some(j), DamageType::Phys, amount)),
            400.,
        );
        let hp = b.actors()[0].effective_max_hp();
        b.actor_mut(0).set_current_hp(hp * 0.4);
        advance(&mut b, 1);
        close(
            b.deal_damage(0, crate::support::ordinary_damage(Some(j), DamageType::Phys, amount)),
            500.,
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_gavial_exposes_blocked_foes_to_all_physical_damage() {
    let mut b = scenario(
        "char_1026_gvial2",
        1,
        4,
        Some("uniequip_003_gvial2"),
        30,
        |s| {
            s["routes"][0]["start"] = json!([9, 6]);
        },
    );
    let enemies: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter(|(_, a)| a.is_enemy())
        .map(|(j, a)| (j, a.blocker()))
        .collect();
    assert_eq!(enemies.iter().filter(|x| x.1 == Some(0)).count(), 3);
    for (j, blocker) in enemies {
        close(
            b.deal_damage(j, crate::support::ordinary_damage(None, DamageType::Arts, 1000.)),
            1000.,
        );
        close(
            b.deal_damage(j, crate::support::ordinary_damage(None, DamageType::Phys, 1000.)),
            if blocker == Some(0) { 1100. } else { 1000. },
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_horn_switches_bonuses_on_revival() {
    let mut b = setup("char_4039_horn", 0, 1, Some("uniequip_003_horn"), 25);
    let before = (b.actors()[0].defense(), b.actors()[0].interval());
    b.deal_damage(0, crate::support::ordinary_damage(None, DamageType::True, 100000.));
    advance(&mut b, 15);
    let a = &b.actors()[0];
    eprintln!(
        "horn before={before:?} after={:?}",
        (a.defense(), a.interval())
    );
    assert!(a.is_alive());
    close(a.defense(), 563. * 1.25);
    close(before.0, 563. * 1.08);
    close(before.1 / a.interval(), 135. / 118.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_hoshiguma_only_successful_blocks_grant_attack() {
    let mut b = setup("char_136_hsguma", 0, 1, Some("uniequip_002_hsguma"), 10);
    let j = enemy(&b);
    let base = b.actors()[0].attack();
    let mut blocked = 0;
    for _ in 0..32 {
        if b.deal_damage(0, crate::support::ordinary_damage(Some(j), DamageType::True, 1.)) == 0. {
            blocked += 1;
        }
        close(
            b.actors()[0].attack(),
            if blocked > 0 { base * 1.35 } else { base },
        );
    }
    assert!(blocked > 1 && blocked < 32);
    advance(&mut b, 145);
    close(b.actors()[0].attack(), base * 1.35);
    advance(&mut b, 10);
    close(b.actors()[0].attack(), base);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_hoshiguma_personal_defense_stacks_with_blocking() {
    for (x, ratio) in [(8, 1.19), (6, 1.39)] {
        let b = scenario(
            "char_136_hsguma",
            0,
            1,
            Some("uniequip_003_hsguma"),
            25,
            |s| s["routes"][0]["start"] = json!([9, x]),
        );
        assert_eq!(b.actors()[enemy(&b)].blocker().is_some(), x == 6);
        close(b.actors()[0].defense(), 827. * ratio);
    }
}
