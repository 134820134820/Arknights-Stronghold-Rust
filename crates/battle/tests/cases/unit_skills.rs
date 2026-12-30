use super::enemy_ability_rules::duel;
use crate::operator_field::{advance, cast, field, scenario};
use serde_json::json;
use simcore_engine::engine::{Battle, Buff};
use simcore_model::combat::{DamageType, Status};

#[derive(Default, Debug)]
struct Hits(Vec<(u32, usize)>);

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn jakill_pierces_one_input_target_twice() {
    let (mut b, enemies) = duel(
        &[(9, 9), (9, 8)],
        &[("enemy_1516_jakill", (9., 9.))],
        |_| {},
    );
    let boss = enemies[0];
    b.lose_hp(boss, 1e9, Some(0), &[]);
    b.hooks_mut()
        .on_damage_taken
        .on(0, false, move |b, j, d, _| {
            if d.source == Some(boss) && d.tags.contains(&"armorPiercing") && j < 2 {
                let tick = b.tick;
                b.content_mut().get_or_default::<Hits>().0.push((tick, j));
            }
        });
    advance(&mut b, 900);
    let hits = &b.content().get::<Hits>().unwrap().0;
    assert!(
        hits.len() >= 2 && hits[0].0 < hits[1].0 && hits[0].1 == hits[1].1,
        "{hits:?}"
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn silence_does_not_pause_an_ongoing_spin() {
    let (mut b, enemies) = duel(&[(9, 9)], &[("enemy_10116_ymgtop", (9., 9.))], |_| {});
    let ninja = enemies[0];
    b.hooks_mut()
        .on_damage_taken
        .on(0, false, move |b, j, d, _| {
            if d.source == Some(ninja) && !d.is_attack() {
                let tick = b.tick;
                b.content_mut().get_or_default::<Hits>().0.push((tick, j));
            }
        });
    for _ in 0..600 {
        advance(&mut b, 1);
        if b.content().get::<Hits>().is_some() {
            break;
        }
    }
    b.status(0, ninja, Status::Silence, 5.);
    advance(&mut b, 36);
    assert!(b.content().get::<Hits>().unwrap().0.len() >= 2);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn chalices_never_share_each_others_damage_even_when_ground_bound() {
    let (mut b, e) = duel(
        &[(9, 5)],
        &[("enemy_1430_lrrook", (9., 9.)), ("enemy_1430_lrrook", (8., 9.))],
        |_| {},
    );
    assert!(e.iter().all(|&j| b.actors()[j].is_flying()));
    assert!(b.status(0, e[1], Status::Groundbind, 10.));
    assert!(!b.actors()[e[1]].is_flying());
    let before = b.actors()[e[0]].hp();
    let dealt = b.deal_damage(e[1], crate::support::ordinary_damage(Some(0), DamageType::True, 100.));
    assert_eq!(b.actors()[e[0]].hp(), before);
    assert!(dealt > 0.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn chalice_is_its_own_damage_source() {
    let (mut b, e) = duel(
        &[(9, 5)],
        &[
            ("enemy_1430_lrrook", (9., 9.)),
            ("enemy_1007_slime", (9., 9.)),
        ],
        |_| {},
    );
    let cup = e[0];
    b.hooks_mut()
        .on_damage_taken
        .on(0, false, move |b, j, d, _| {
            if j == cup {
                assert_eq!(d.source, Some(cup));
                assert!(d.no_sp);
                b.content_mut().get_or_default::<Hits>().0.push((0, j));
            }
        });
    b.deal_damage(e[1], crate::support::ordinary_damage(Some(0), DamageType::True, 100.));
    assert!(b.content().get::<Hits>().is_some());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn eyja_second_skill_protects_and_mists_a_full_patient() {
    let mut b = field("chess_char_5_01_b", 1, 1);
    cast(&mut b);
    advance(&mut b, 45);
    let mut hit = crate::support::ordinary_damage(None, DamageType::Element, 100.);
    hit.element = Some("neural");
    b.deal_damage(0, hit);
    assert_eq!(b.actors()[0].element_gauge("neural"), 0.);
    assert!(b.actors()[0].buffs().iter().any(|f| f.key == "agoat2:mist"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn covenant_counts_exusiai_herself_as_laterano() {
    let b = field("char_1041_angel2", 1, 1);
    let f = b.actors()[0]
        .buffs()
        .iter()
        .find(|f| f.key.starts_with("angel2:covenant"))
        .unwrap();
    assert!(
        f.mods()["atkPct"].as_f64().unwrap() >= 0.18,
        "{:?}",
        f.mods()
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn kaltsit_counts_secondary_rhodes_membership() {
    let b = scenario("char_1052_kalts2", 1, 1, None, 45, |s| {
        s["players"][0]["units"].as_array_mut().unwrap().push(
            json!({"uid":2,"kind":"chess","chessId":"chess_char_6_diy1_a",
            "diy":{"charId":"char_1050_chen3","skillIndex":1},"skillIndex":1,"potential":6,
            "row":9,"col":7,"dir":"RIGHT","items":[]}),
        );
    });
    let f = b.actors()[1]
        .buffs()
        .iter()
        .find(|f| f.key.starts_with("talent:kalts2:regen"))
        .unwrap();
    assert!(
        f.mods()["hpRegen"].as_f64().unwrap() >= 100.,
        "{:?}",
        f.mods()
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn magallan_laser_targets_air() {
    let mut b = crate::attack_field::field(
        vec![
            crate::attack_field::op("char_248_mgllan", 1, 6),
            crate::summon_field::token("token_10005_mgllan_drone2", 7),
        ],
        7,
        1,
    );
    let j = crate::operator_field::enemy(&b);
    assert!(b.unsorted_range_targets(1).contains(&j));
    b.actor_mut(j).set_enemy_flight(true);
    assert!(b.unsorted_range_targets(1).contains(&j));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wisadel_dawn_shocks_flying_targets() {
    let mut b = field("char_1035_wisdel", 2, 1);
    let j = crate::operator_field::enemy(&b);
    b.actor_mut(j).set_enemy_flight(true);
    cast(&mut b);
    b.hooks_mut()
        .on_damage_taken
        .on(0, false, move |b, t, d, _| {
            if t == j && d.is_skill && d.tags.contains(&"wisdel:shock") {
                b.content_mut().get_or_default::<Hits>().0.push((0, t));
            }
        });
    advance(&mut b, 220);
    assert!(b.content().get::<Hits>().is_some());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cetsyr_rebalances_on_first_tick() {
    let mut b = crate::attack_field::field(
        vec![
            crate::attack_field::op("chess_char_6_12_b", 2, 6),
            crate::attack_field::defender(7),
        ],
        8,
        1,
    );
    b.actor_mut(1).set_current_hp(100.);
    cast(&mut b);
    advance(&mut b, 25);
    assert!(b.actors()[0].hp_ratio() < 0.9 && b.actors()[1].hp_ratio() > 0.1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn first_block_adds_an_axe_layer() {
    let mut b = field("char_1026_gvial2", 0, 1);
    let j = crate::operator_field::enemy(&b);
    let before = b.actors()[0].defense();
    b.actor_mut(j).set_position((6., 9.));
    advance(&mut b, 10);
    assert_eq!(b.actors()[0].blocked_count(), 1);
    assert!(b.actors()[0].defense() > before);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn andreana_skips_wounded_low_defense_enemy() {
    let mut b = field("chess_char_2_23_b", 1, 2);
    let foes = crate::summon_field::enemies(&b);
    b.actor_mut(foes[0]).set_current_hp(25000.);
    b.actor_mut(foes[1]).put(simcore_engine::engine::Buff::new(
        "test:def",
        json!({"defFlat":50}),
    ));
    let hp = b.actors()[foes[1]].hp();
    cast(&mut b);
    advance(&mut b, 180);
    assert!(b.actors()[foes[1]].hp() < hp);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gnosis_prioritizes_cold_over_plain() {
    let mut b = field("chess_char_4_09_b", 2, 3);
    let foes = crate::summon_field::enemies(&b);
    let last = *foes.last().unwrap();
    b.status(0, last, Status::Cold, 10.);
    cast(&mut b);
    b.hooks_mut()
        .on_select_attack_targets
        .on(-100, false, move |b, i, ts| {
            if i == 0 && b.actors()[0].active && !ts.is_empty() {
                b.content_mut().get_or_default::<Hits>().0.push((0, ts[0]));
            }
        });
    advance(&mut b, 100);
    assert_eq!(b.content().get::<Hits>().unwrap().0[0].1, last);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn alga_picks_strongest_ordinary_enemy() {
    let mut b = field("chess_char_3_25_b", 1, 2);
    let foes = crate::summon_field::enemies(&b);
    let strong = foes[1];
    b.reposition_enemy(foes[0], (7., 9.));
    b.reposition_enemy(strong, (8., 9.));
    b.actor_mut(strong).put(simcore_engine::engine::Buff::new(
        "test:atk",
        json!({"atkFlat":100}),
    ));
    b.hooks_mut()
        .on_before_attack
        .on(-100, false, |b, i, ts, _, _| {
            if i == 0 && !ts.is_empty() {
                b.content_mut().get_or_default::<Hits>().0.push((0, ts[0]));
            }
        });
    advance(&mut b, 150);
    assert_eq!(b.content().get::<Hits>().unwrap().0[0].1, strong);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn reed_normal_scorch_expires_during_skill() {
    let mut b = field("char_1020_reed2", 0, 1);
    cast(&mut b);
    for _ in 0..300 {
        advance(&mut b, 1);
        let enemy = &b.actors()[crate::operator_field::enemy(&b)];
        if let Some(f) = enemy.buffs().iter().find(|f| f.key == "reed2:scorch") {
            assert!(f.left <= 8., "{}", f.left);
            return;
        }
    }
    panic!("no scorch");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn rebirth_clears_ordinary_buffs_even_from_enemies_and_keeps_refraction() {
    for key in ["enemy_1172_dugago", "enemy_1104_lfkght", "enemy_1288_duskls", "enemy_9010_acpupp"] {
        let (mut b, e) = duel(
            &[(9, 5)],
            &[("enemy_1017_defdrn", (9., 9.)), (key, (8., 9.))],
            |_| {},
        );
        advance(&mut b, 30);
        let target = e[1];
        let actor = b.actor_mut(target);
        assert!(actor.buff("ab:defdrn").is_some(), "{key}");
        let mut durable = Buff::new("test:durable", json!({"defFlat": 25.}));
        durable.source = Some(e[0]);
        durable.persist = true;
        actor.put(durable);
        actor.put(Buff::new("test:permanent", json!({"defFlat": 50.})));
        let mut ordinary = Buff::new("test:own", json!({"defFlat": 10.}));
        ordinary.source = Some(target);
        actor.put(ordinary);
        b.lose_hp(target, 1e9, Some(0), &[]);
        let actor = &b.actors()[target];
        assert!(actor.is_alive(), "{key}");
        for removed in ["ab:defdrn", "test:permanent", "test:own"] {
            assert!(actor.buff(removed).is_none(), "{key} kept {removed}");
        }
        assert!(actor.buff("test:durable").is_some(), "{key}");
        if key == "enemy_1172_dugago" {
            assert!(actor.buff("ab:refraction").is_some());
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_drone_grants_defense_again_only_on_new_contact_after_rebirth() {
    let (mut b, e) = duel(
        &[(9, 5)],
        &[("enemy_1017_defdrn", (9., 9.)), ("enemy_1172_dugago", (8., 9.))],
        |_| {},
    );
    let protected = |b: &Battle| b.actors()[e[1]].buff("ab:defdrn").is_some();
    advance(&mut b, 30);
    assert!(protected(&b));
    b.lose_hp(e[1], 1e9, Some(0), &[]);
    advance(&mut b, 40);
    assert!(!protected(&b));
    b.actor_mut(e[0]).set_position((14., 9.));
    advance(&mut b, 2);
    b.actor_mut(e[0]).set_position((9., 9.));
    advance(&mut b, 2);
    assert!(protected(&b));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_veil_ends_when_its_source_reaches_the_exit() {
    let (mut b, e) = duel(
        &[(9, 1)],
        &[("enemy_1209_sfden", (9., 9.)), ("enemy_1172_dugago", (8., 9.))],
        |_| {},
    );
    super::enemy_ability_rules::wait(&mut b, 12., |b| b.actors()[e[1]].stealthed());
    // Give the source a route ending under it, without moving either enemy out of the aura.
    assert!(b.carry_enemy(e[1], e[0]));
    b.unload_enemy_to(e[0], (9., 9.), (9, 9));
    b.actor_mut(e[0]).remove("test:hold");
    super::enemy_ability_rules::wait(&mut b, 3., |b| !b.actors()[e[0]].alive);
    assert_eq!(b.actors()[e[0]].last_exit_reason(), Some(simcore_engine::engine::DeathReason::Leak));
    assert!(b.actors()[e[1]].alive && !b.actors()[e[1]].stealthed());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_veil_does_not_reapply_in_place_after_rebirth() {
    let (mut b, e) = duel(
        &[(9, 1)],
        &[("enemy_1209_sfden", (9., 9.)), ("enemy_1172_dugago", (8., 9.))],
        |_| {},
    );
    let veiled = |b: &Battle| b.actors()[e[1]].stealthed();
    super::enemy_ability_rules::wait(&mut b, 12., veiled);
    b.lose_hp(e[1], 1e9, Some(0), &[]);
    advance(&mut b, 40);
    assert!(!veiled(&b));
    b.actor_mut(e[0]).set_position((14., 9.));
    advance(&mut b, 2);
    b.actor_mut(e[0]).set_position((9., 9.));
    advance(&mut b, 2);
    assert!(veiled(&b));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mirror_resistance_ends_at_rebirth() {
    for key in ["enemy_1172_dugago", "enemy_1104_lfkght", "enemy_9010_acpupp"] {
        let (mut b, e) = duel(
            &[(9, 5)],
            &[("enemy_9031_acrefd", (9., 9.)), (key, (8., 9.))],
            |_| {},
        );
        let reborn = e[1];
        let mirrored = |b: &Battle| {
            b.actors()[reborn].buffs().iter().any(|f| f.key == "reg:res")
        };
        b.lose_hp(e[0], 1e9, Some(0), &[]);
        advance(&mut b, 30);
        assert!(mirrored(&b), "{key}");
        b.lose_hp(reborn, 1e9, Some(0), &[]);
        assert!(b.actors()[reborn].is_alive(), "{key}");
        assert!(!mirrored(&b), "{key}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn spider_poison_keeps_its_clock() {
    let (mut b, _) = duel(&[(9, 8)], &[("enemy_9035_acspider_2", (9., 9.))], |_| {});
    b.hooks_mut().on_damage_taken.on(0, false, |b, j, d, _| {
        if d.tags.contains(&"poison") {
            let tick = b.tick;
            b.content_mut().get_or_default::<Hits>().0.push((tick, j));
        }
    });
    advance(&mut b, 360);
    let hits = &b.content().get::<Hits>().unwrap().0;
    assert!(hits.len() >= 5, "{hits:?}");
    for pair in hits[..5].windows(2) {
        assert!((29..=31).contains(&(pair[1].0 - pair[0].0)), "{hits:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn stormeye_extra_can_roll_wind_fall() {
    let mut b = field("char_611_acnipe", 2, 1);
    let j = crate::operator_field::enemy(&b);
    cast(&mut b);
    advance(&mut b, 20);
    b.hooks_mut().on_damage_landing.on(0, false, |b, j, d, _| {
        if d.tags.contains(&"acnipe:extra") && d.amount > 100. {
            b.content_mut().get_or_default::<Hits>().0.push((0, j));
        }
    });
    for _ in 0..64 {
        let mut extra = crate::support::ordinary_damage(Some(0), DamageType::Phys, 100.);
        extra.is_skill = true;
        extra.tags = vec!["skill", "acnipe:extra"];
        b.deal_damage(j, extra);
    }
    assert!(b.content().get::<Hits>().is_some());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn puppet_count_cannot_be_healed() {
    let (mut b, e) = duel(
        &[(9, 5)],
        &[
            ("enemy_9010_acpupp", (9., 9.)),
            ("enemy_1007_slime", (8., 9.)),
        ],
        |_| {},
    );
    let puppet = e[0];
    b.lose_hp(puppet, 1e9, Some(0), &[]);
    advance(&mut b, 40);
    assert_eq!(b.actors()[puppet].max_hp(), 15.);
    b.actor_mut(puppet).set_current_hp(1.);
    b.heal(e[1], puppet, 100., false);
    assert_eq!(b.actors()[puppet].hp(), 1.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn siege_gains_sp_during_skull_breaker() {
    let mut b = field("char_112_siege", 2, 2);
    cast(&mut b);
    advance(&mut b, 12);
    let j = crate::operator_field::enemy(&b);
    b.reposition_enemy(j, (6., 9.));
    let before = b.actors()[0].skill_points();
    b.lose_hp(j, 1e9, Some(0), &[]);
    assert!(b.actors()[0].active);
    assert!(b.actors()[0].skill_points() > before);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ignition_only_cuts_the_traced_enemy() {
    let mut b = field("chess_char_4_02_b", 1, 2);
    let foes = crate::summon_field::enemies(&b);
    for _ in 0..360 {
        advance(&mut b, 1);
        let cut = foes
            .iter()
            .filter(|&&j| {
                b.actors()[j]
                    .buffs()
                    .iter()
                    .any(|f| f.key.starts_with("amgoat:ignite"))
            })
            .count();
        if cut > 0 {
            assert_eq!(cut, 1);
            assert!(foes.iter().all(|&j| b.actors()[j].hp_ratio() < 1.));
            return;
        }
    }
    panic!("no ignition");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn titi_prefers_shorter_route_to_nearer_sleeper() {
    let mut b = field("char_4056_titi", 2, 3);
    let foes = crate::summon_field::enemies(&b);
    for (&j, x) in foes.iter().zip([4., 4.2, 3.]) {
        b.reposition_enemy(j, (x, 9.));
    }
    cast(&mut b);
    advance(&mut b, 12);
    b.status(0, foes[0], Status::Sleep, 1.);
    advance(&mut b, 36);
    assert!(b.actors()[foes[2]].flag(simcore_engine::engine::Flag::Sleep));
    assert!(!b.actors()[foes[1]].flag(simcore_engine::engine::Flag::Sleep));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn blaze_can_heal_from_a_burn_while_downed() {
    let mut b = field("chess_char_6_02_a", 0, 1);
    let j = crate::operator_field::enemy(&b);
    b.deal_damage(0, crate::support::ordinary_damage(Some(j), DamageType::True, 1e7));
    let before = b.actors()[0].hp();
    assert!(b.actors()[0].flag(simcore_engine::engine::Flag::NoHeal));
    let mut burn = crate::support::ordinary_damage(Some(0), DamageType::Element, 3000.);
    burn.element = Some("burn");
    b.deal_damage(j, burn);
    assert!(b.actors()[j].in_burn_burst());
    assert!(b.actors()[0].hp() > before);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn shu_heals_herself_and_only_attacks_in_melee() {
    for col in [6., 8.] {
        let mut b = field("chess_char_5_05_b", 2, 1);
        let j = crate::operator_field::enemy(&b);
        b.reposition_enemy(j, (col, 9.));
        b.actor_mut(0).set_current_hp(100.);
        cast(&mut b);
        advance(&mut b, 90);
        assert_eq!(b.actors()[j].hp_ratio() < 1., col == 6.);
        assert!(b.actors()[0].hp() > 200.);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lumen_only_removes_resistible_instances_including_titis_doze() {
    let mut b = crate::attack_field::field(
        vec![
            crate::attack_field::op("chess_char_4_06_b", 2, 6),
            crate::attack_field::op("char_4056_titi", 1, 7),
            crate::attack_field::defender(8),
        ],
        9,
        1,
    );
    let j = crate::operator_field::enemy(&b);
    b.actor_mut(2).set_current_hp(100.);
    b.gain_skill_points(
        1,
        150.,
        simcore_engine::engine::SpSource::Init,
        simcore_engine::engine::SpGainOptions::IGNORE_LOCK,
    );
    assert!(b.activate_ready_skill(1, simcore_engine::engine::SkillActivation::StoredCharge));
    advance(&mut b, 20);
    assert!(b.actors()[2].flag(simcore_engine::engine::Flag::Sleep));
    b.status(j, 2, Status::Silence, 30.);
    b.status(j, 2, Status::Disarm, 30.);
    b.actor_mut(2).set_current_hp(100.);
    cast(&mut b);
    for _ in 0..120 {
        advance(&mut b, 1);
        if !b.actors()[2].flag(simcore_engine::engine::Flag::Sleep) {
            break;
        }
    }
    assert!(!b.actors()[2].flag(simcore_engine::engine::Flag::Sleep));
    assert!(b.actors()[2].flag(simcore_engine::engine::Flag::Silence));
    assert!(b.actors()[2].flag(simcore_engine::engine::Flag::Disarm));
}
