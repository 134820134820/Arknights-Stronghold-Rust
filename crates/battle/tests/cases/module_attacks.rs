use crate::operator_field::{advance, cast, close, enemy, losses, scenario, setup};
use crate::support;
use serde_json::{Value, json};
use simcore_engine::engine::{AttackType, DamagePath, Battle, Buff, DamageEvent};
use simcore_engine::unit_content::DamageType;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_clemnt_s2_splash_keeps_primary_scale_and_target_cap() {
    let mut b = setup("chess_char_6_04_b", 1, 7, None, 30);
    cast(&mut b);
    for _ in 0..160 {
        let hp: Vec<_> = b.actors().iter().map(|a| a.hp()).collect();
        support::step(&mut b).unwrap();
        let damage: Vec<_> = b
            .actors()
            .iter()
            .enumerate()
            .filter(|(_, a)| a.is_enemy())
            .map(|(j, a)| hp[j] - a.hp())
            .filter(|&d| d > 0.)
            .collect();
        if damage.len() > 1 {
            let expected = b.actors()[0].attack() * 2.3;
            eprintln!("clemnt {damage:?} normal={expected}");
            assert_eq!(damage.len(), 5);
            assert!(
                damage
                    .iter()
                    .all(|d| (d - expected).abs() < 0.01 || (d - expected * 1.5).abs() < 0.01)
            );
            return;
        }
    }
    panic!("missing splash");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_executor_followup_pierces_only_on_the_second_shot() {
    let mut b = scenario(
        "char_1032_excu2",
        1,
        1,
        Some("uniequip_002_excu2"),
        20,
        |s| s["enemyOverrides"]["enemy_1007_slime"]["stats"]["def"] = json!(300),
    );
    let j = enemy(&b);
    cast(&mut b);
    advance(&mut b, 35);
    let atk = b.actors()[0].attack();
    let hits = losses(&mut b, j, 270);
    eprintln!("executor atk={atk} {hits:?}");
    let pair = hits.windows(2).find(|p| p[1].0 == p[0].0 + 3).unwrap();
    close(pair[0].1, atk - 300.);
    close(pair[1].1, atk);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_executor_skill_attack_is_additive_and_expires() {
    for (skill, bonus) in [0.3, 0.6, 1.5].into_iter().enumerate() {
        let mut b = setup("char_1032_excu2", skill, 1, Some("uniequip_003_excu2"), 20);
        let base = b.actors()[0].attack();
        cast(&mut b);
        // Check the module at activation, before S3 spends ammo and gains ATK.
        for _ in 0..35 {
            if b.actors()[0].active {
                break;
            }
            support::step(&mut b).unwrap();
        }
        assert!(b.actors()[0].active);
        let opening = base * (1. + bonus + 0.12);
        close(b.actors()[0].attack(), opening);

        let full = b.actors()[0].skill_rounds();
        assert!(full > 0);
        for _ in 0..60 {
            if b.actors()[0].skill_rounds() < full {
                break;
            }
            support::step(&mut b).unwrap();
        }
        assert_eq!(b.actors()[0].skill_rounds(), full - 1);
        let per_round = if skill == 2 { 0.05 } else { 0. };
        close(b.actors()[0].attack(), opening + base * per_round);
        b.end_skill(0);
        // S3 keeps its own ATK and stacks through the ending clip; the module's share goes with the skill.
        let held = if skill == 2 { bonus + per_round } else { 0. };
        close(b.actors()[0].attack(), base * (1. + held));
        advance(&mut b, 32);
        close(b.actors()[0].attack(), base);
    }
}

fn rain_arrow(module: &str, mass: usize, dist: usize) -> (f64, f64, f64) {
    let mut b = scenario("char_2012_typhon", 2, 1, Some(module), 20, |s| {
        s["routes"][0]["start"] = json!([9, 6 + dist]);
        s["enemyOverrides"]["enemy_1007_slime"]["stats"]["massLevel"] = json!(mass);
    });
    let j = enemy(&b);
    assert_eq!(b.actors()[j].mass(), mass as f64);
    cast(&mut b);
    let mut hits = Vec::new();
    for frame in 1..=180 {
        let hp = b.actors()[j].hp();
        support::step(&mut b).unwrap();
        let damage = hp - b.actors()[j].hp();
        if damage > 0. {
            let (x, y) = b.actors()[0].position();
            let (tx, ty) = b.actors()[j].position();
            hits.push((frame, damage, (tx - x).hypot(ty - y)));
        }
    }
    eprintln!("{module} {mass} {dist} {hits:?}");
    let rain = hits.windows(4).find(|p| p[3].0 == p[0].0 + 9).unwrap();
    (rain[3].1, b.actors()[0].attack(), rain[3].2)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_typhon_rain_scales_starting_at_weight_three() {
    for (mass, ratio) in [(2, 1.), (3, 1.15)] {
        let (amount, atk, _) = rain_arrow("uniequip_002_typhon", mass, 3);
        close(amount, atk * 1.6 * ratio);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_typhon_rain_scales_with_distance() {
    for dist in [3, 4] {
        let (amount, atk, distance) = rain_arrow("uniequip_003_typhon", 2, dist);
        close(amount / atk, 1.6 * (1. + 0.12 * (distance - 1.) / 3.5));
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_angel_penetration_stacks_per_hit_then_expires() {
    let mut b = scenario(
        "char_103_angel",
        0,
        2,
        Some("uniequip_003_angel"),
        10,
        |s| {
            s["routes"][0]["start"] = json!([9, 10]);
            s["enemyOverrides"]["enemy_1007_slime"]["stats"]["def"] = json!(400);
        },
    );
    let j = enemy(&b);
    let shoot = |b: &mut Battle, j| {
        let mut hit = crate::support::ordinary_damage(Some(0), DamageType::Phys, 1000.);
        hit = b.unit_attack(0).bind(hit);
        b.deal_damage(j, hit)
    };
    let amounts: Vec<_> = (0..28).map(|n| shoot(&mut b, j + n % 2)).collect();
    eprintln!("angel {amounts:?}");
    for (n, amount) in amounts.into_iter().enumerate() {
        close(amount, 600. + n.min(25) as f64 * 10.);
    }
    b.reposition_enemy(j, (1., 9.));
    b.reposition_enemy(j + 1, (1., 9.));
    advance(&mut b, 155);
    close(shoot(&mut b, j), 600.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_mixer_full_stacks_floor_laterano_attack_speed() {
    let mut b = scenario(
        "char_4194_rmixer",
        0,
        1,
        Some("uniequip_002_rmixer"),
        8,
        |s| {
            s["players"][0]["units"].as_array_mut().unwrap().push(json!({"uid":2,"kind":"chess","chessId":"chess_char_6_diy1_b","diy":{"charId":"char_1032_excu2","skillIndex":0},"row":9,"col":3,"dir":"RIGHT","items":[],"skillIndex":0,"potential":6}));
            s["players"][0]["units"].as_array_mut().unwrap().push(json!({"uid":3,"kind":"chess","chessId":"chess_char_6_diy1_b","diy":{"charId":"char_103_angel","skillIndex":0},"row":9,"col":4,"dir":"RIGHT","items":[],"skillIndex":0,"potential":6}));
        },
    );
    assert_eq!(b.actors()[2].nation(), Some("lungmen"));
    assert_eq!(b.actors()[1].nation(), Some("laterano"));
    let mut disarm = simcore_engine::engine::Buff::new("test:disarm", Value::Null);
    disarm.flags = json!({"disarm":true});
    // Start from zero stacks even if deployment already dealt damage.
    b.actor_mut(0).remove("rmixer:t1");
    b.actor_mut(0).put(disarm);
    let j = enemy(&b);
    b.reposition_enemy(j, (1., 9.));
    b.actor_mut(1).put(simcore_engine::engine::Buff::new(
        "test:slow",
        json!({"aspd":-50.}),
    ));
    b.actor_mut(2).put(simcore_engine::engine::Buff::new(
        "test:slow",
        json!({"aspd":-50.}),
    ));
    let other = b.actors()[2].interval();
    let slowed = b.actors()[1].interval();
    assert!(slowed > 1.4);
    for n in 1..=3 {
        b.deal_damage(j, crate::support::ordinary_damage(Some(0), DamageType::True, 1.));
        advance(&mut b, 5);
        eprintln!(
            "hit={n} interval={} stacks={:?}",
            b.actors()[1].interval(),
            b.actors()[0]
                .buffs()
                .iter()
                .find(|f| f.key == "rmixer:t1")
                .map(|f| f.stacks)
        );
        close(b.actors()[2].interval(), other);
        close(b.actors()[1].interval(), if n == 3 { 1.3 } else { slowed });
    }
    advance(&mut b, 310);
    assert!(!b.actors()[0].buffs().iter().any(|f| f.key == "rmixer:t1"));
    close(b.actors()[1].interval(), slowed);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn trait_blocked_scales_non_attack_before_defence_only_when_calculated() {
    for (id, module, scale) in [
        ("chess_char_1_03_b", "uniequip_002_ghost", 1.10),
        ("char_4011_lessng", "uniequip_002_lessng", 1.15),
        ("char_017_huang", "uniequip_002_huang", 1.10),
        ("char_1026_gvial2", "uniequip_002_gvial2", 1.10),
        ("char_4039_horn", "uniequip_002_horn", 1.10),
        ("char_300_phenxi", "uniequip_003_phenxi", 1.10),
        ("chess_char_4_17_b", "uniequip_002_cqbw", 1.10),
    ] {
        let mut b = scenario(id, 0, 1, Some(module), 20, |s| {
            s["enemyOverrides"]["enemy_1007_slime"]["stats"]["def"] = json!(300);
            s["players"][0]["units"].as_array_mut().unwrap().push(json!({
                "uid":2, "kind":"chess", "chessId":"chess_char_4_02_a", "row":9, "col":7,
                "dir":"RIGHT", "items":[], "skillIndex":0, "potential":1
            }));
        });
        let j = enemy(&b);
        assert_eq!(b.actors()[j].blocker(), Some(1), "{id}");
        let hit = crate::support::ordinary_damage(Some(0), DamageType::Phys, 1000.);
        close(b.deal_damage(j, hit), 1000. * scale - 300.);
        let fixed = DamageEvent::from_value(
            0, DamageType::Phys, 1000., DamagePath::NotApplicable, AttackType::Normal,
        );
        close(b.deal_damage(j, fixed), 1000. - 300.);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn trait_reinforcement_scales_the_commanders_extra_hit() {
    let mut b = setup("chess_char_3_14_b", 2, 1, Some("uniequip_003_vigil"), 20);
    let j = enemy(&b);
    while b.actors()[j].blocker().is_none() {
        advance(&mut b, 1);
        assert!(b.time() < 10.);
    }
    let wolf = b.actors()[j].blocker().unwrap();
    assert_eq!(b.actors()[wolf].summon_owner(), Some(0));
    for (source, expected) in [(wolf, 1000.), (0, 1650.)] {
        let mut hit = crate::support::ordinary_damage(Some(source), DamageType::True, 1000.);
        hit.off_target = true;
        close(b.deal_damage(j, hit), expected);
    }
    close(b.deal_damage(j, DamageEvent::periodic(1000., Some(0), DamagePath::NotApplicable, AttackType::Buff)), 1000.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn trait_bagpipe_checks_current_hp_for_non_attack_damage() {
    let mut b = setup("char_222_bpipe", 0, 1, Some("uniequip_003_bpipe"), 20);
    let j = enemy(&b);
    for (ratio, expected) in [(0.41, 1000.), (0.40, 1150.)] {
        let hp = b.actors()[j].max_hp() * ratio;
        b.actor_mut(j).set_current_hp(hp);
        close(b.deal_damage(j, crate::support::ordinary_damage(Some(0), DamageType::True, 1000.)), expected);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn trait_loopshooter_checks_the_near_square_for_extra_damage() {
    for (id, module) in [
        ("chess_char_3_15_b", "uniequip_002_brigid"),
        ("char_4138_narant", "uniequip_002_narant"),
    ] {
        let mut b = setup(id, 0, 1, Some(module), 20);
        let j = enemy(&b);
        for (x, expected) in [(7., 1100.), (8., 1000.)] {
            b.reposition_enemy(j, (x, 10.));
            close(b.deal_damage(j, crate::support::ordinary_damage(Some(0), DamageType::True, 1000.)), expected);
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn fartooth_rolls_ignored_physical_dodge_during_skill() {
    check_physical_dodge_protection(|| {
        let mut b = crate::operator_field::field("chess_char_4_12_b", 1, 1);
        cast(&mut b);
        advance(&mut b, 2);
        assert!(b.actors()[0].active);
        b
    });
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn focus_rolls_ignored_physical_dodge_on_marked_targets() {
    for (id, module) in [
        ("char_340_shwaz", "uniequip_003_shwaz"),
        ("chess_char_5_23_b", "uniequip_002_bgsnow"),
    ] {
        check_physical_dodge_protection(|| setup(id, 0, 1, Some(module), 20));
    }
}

fn check_physical_dodge_protection(build: impl Fn() -> Battle) {
    let mut b = build();
    let j = enemy(&b);
    b.actor_mut(j).put(Buff::new("test:dodge", json!({"dodgePhys": 1., "dodgeArts": 1.})));
    let mut control = build();
    control.rng_draw();
    assert!(b.deal_damage(j, crate::support::ordinary_damage(Some(0), DamageType::Phys, 1000.)) > 0.);
    assert_eq!(b.rng_draw(), control.rng_draw(), "physical dodge must roll once");
    assert_eq!(b.deal_damage(j, crate::support::ordinary_damage(Some(0), DamageType::Arts, 1000.)), 0.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn trait_focus_scales_extra_damage_within_the_six_tile_line() {
    for (id, module) in [
        ("char_340_shwaz", "uniequip_003_shwaz"),
        ("chess_char_5_23_b", "uniequip_002_bgsnow"),
    ] {
        for (col, expected) in [(8, 1050.), (9, 1000.)] {
            let mut b = scenario(id, 0, 1, Some(module), 20, |s| {
                s["players"][0]["units"][0]["col"] = json!(3);
                s["routes"][0]["start"] = json!([9, col]);
            });
            let j = enemy(&b);
            assert_eq!(b.actors()[j].tile(), (9, col));
            close(b.deal_damage(j, crate::support::ordinary_damage(Some(0), DamageType::True, 1000.)), expected);
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn trait_distance_scales_non_attack_output_after_defence() {
    for (id, module, bonus) in [
        ("char_197_poca", "uniequip_003_poca", 0.12),
        ("chess_char_4_12_b", "uniequip_002_fartth", 0.15),
    ] {
        let mut b = scenario(id, 0, 1, Some(module), 20, |s| {
            s["enemyOverrides"]["enemy_1007_slime"]["stats"]["def"] = json!(300);
        });
        let j = enemy(&b);
        for (x, fraction) in [(7., 0.), (8.75, 0.5), (11., 1.)] {
            b.reposition_enemy(j, (x, 9.));
            let hit = crate::support::ordinary_damage(Some(0), DamageType::Phys, 1000.);
            close(b.deal_damage(j, hit), 700. * (1. + bonus * fraction));
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn trait_sword_skill_bonus_excludes_unrelated_damage_during_a_skill() {
    let mut b = setup("char_010_chen", 2, 1, Some("uniequip_002_chen"), 20);
    let j = enemy(&b);
    cast(&mut b);
    advance(&mut b, 1);
    assert!(b.actors()[0].active);
    let mut hit = crate::support::ordinary_damage(Some(0), DamageType::True, 1000.);
    close(b.deal_damage(j, hit.clone()), 1000.);
    hit.is_skill = true;
    close(b.deal_damage(j, hit.clone()), 1100.);
    hit.is_skill = false;
    hit = b.unit_attack(0).bind(hit);
    close(b.deal_damage(j, hit.clone()), 1100.);
    b.end_skill(0);
    close(b.deal_damage(j, hit), 1000.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn trait_heavy_target_scales_live_damage_even_when_output_is_skipped() {
    for (id, module) in [
        ("char_197_poca", "uniequip_002_poca"),
        ("char_2012_typhon", "uniequip_002_typhon"),
    ] {
        let mut b = scenario(id, 0, 1, Some(module), 20, |s| {
            s["enemyOverrides"]["enemy_1007_slime"]["stats"]["massLevel"] = json!(3);
        });
        let j = enemy(&b);
        let hit = crate::support::ordinary_damage(Some(0), DamageType::Arts, 1000.);
        close(b.deal_skipped_damage(j, hit.clone()), 1150.);
        close(b.deal_damage(j, hit), 1150.);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn trait_crusher_scales_output_after_defence_when_an_ally_blocks() {
    for (id, module) in [
        ("chess_char_4_21_b", "uniequip_003_hodrer"),
        ("chess_char_5_10_b", "uniequip_003_ulpia"),
    ] {
        let mut b = scenario(id, 0, 1, Some(module), 20, |s| {
            s["enemyOverrides"]["enemy_1007_slime"]["stats"]["def"] = json!(300);
            s["players"][0]["units"].as_array_mut().unwrap().push(json!({
                "uid":2, "kind":"chess", "chessId":"chess_char_4_02_a", "row":9, "col":7,
                "dir":"RIGHT", "items":[], "skillIndex":0, "potential":1
            }));
        });
        let j = enemy(&b);
        assert_eq!(b.actors()[j].blocker(), Some(1), "{id}");
        let hit = crate::support::ordinary_damage(Some(0), DamageType::Phys, 1000.);
        close(b.deal_damage(j, hit.clone()), 770.);
        close(b.deal_skipped_damage(j, hit), 700.);
    }
}
