use simcore_engine::engine::Cadence;
use super::enemy_ability_rules::duel;
use crate::operator_field::{advance, cast, field, scenario};
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, Flag};

fn has(b: &Battle, i: usize, key: &str) -> bool {
    b.actors()[i].buffs().iter().any(|v| v.key == key)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lion_wakes_shield_without_an_attack_target() {
    let (mut b, e) = duel(
        &[(9, 2)],
        &[
            ("enemy_9032_aclionk", (13., 9.)),
            ("enemy_10029_vtshld", (11., 9.)),
            ("enemy_10028_vtswd", (10., 9.)),
        ],
        |_| {},
    );
    advance(&mut b, 150);
    assert!(has(&b, e[0], "boss:vest"));
    assert!(b.actors()[e[2]].is_alive());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn web_ends_with_the_bound_deployment() {
    use super::v3_enemy_events::{build, field};
    let mut b = build(&field("enemy_9035_acspider"));
    advance(&mut b, 500);
    let web = b
        .actors()
        .iter()
        .position(|a| a.key() == "enemy_9036_acweb")
        .unwrap();
    let key = format!("reg:bind:{}", web + 1);
    assert!(has(&b, 0, &key));
    assert!(b.move_redeploy(0, (3, 8), false));
    advance(&mut b, 2);
    assert!(!has(&b, 0, &key));
    assert!(!b.actors()[web].is_alive());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cammou_dispatch_hits_before_a_full_attack_cycle() {
    let mut b = field("chess_char_1_09_b", 1, 1);
    cast(&mut b);
    let j = crate::operator_field::enemy(&b);
    let hits = crate::operator_field::losses(&mut b, j, 100);
    assert!(hits.len() >= 2 && hits[1].0 - hits[0].0 < 10, "{hits:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cammou_recalls_from_an_untargetable_enemy() {
    let mut b = field("chess_char_1_09_b", 1, 2);
    cast(&mut b);
    advance(&mut b, 70);
    let mut foes = b
        .actors()
        .iter()
        .enumerate()
        .filter(|(_, a)| a.is_enemy())
        .map(|(j, _)| j)
        .collect::<Vec<_>>();
    foes.sort_by(|&x, &y| b.actors()[x].hp().total_cmp(&b.actors()[y].hp()));
    let (old, new) = (foes[0], foes[1]);
    let mut buff = Buff::new("test:lost", json!({}));
    buff.flags = json!({"untargetable":true});
    b.actor_mut(old).put(buff);
    assert!(!b.actors()[old].is_selectable_foe());
    advance(&mut b, 45);
    let hits = crate::operator_field::losses(&mut b, new, 90);
    assert!(hits.len() >= 4, "{hits:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn brigid_returns_early_on_lost_target() {
    #[derive(Default, Debug)]
    struct Catch(Option<u32>);
    let caught = |lost: bool| {
        let mut b = field("chess_char_3_15_b", 1, 2);
        b.hooks_mut()
            .on_boomerang_caught
            .on(0, false, |b, _, flight, _| {
                if flight.is_skill() {
                    let tick = b.tick;
                    b.content_mut()
                        .get_or_default::<Catch>()
                        .0
                        .get_or_insert(tick);
                }
            });
        if lost {
            b.hooks_mut()
                .on_boomerang_onward
                .on(-100, false, |b, _, flight, target, _, _| {
                    if flight.is_skill()
                        && let Some(j) = target
                    {
                        b.lose_hp(j, 1e9, None, &[]);
                    }
                });
        }
        cast(&mut b);
        advance(&mut b, 130);
        b.content().get::<Catch>().unwrap().0.unwrap()
    };
    assert!(caught(true) + 10 < caught(false));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cello_tango_ranks_current_stats_without_its_own_bonus() {
    let mut b = scenario("char_245_cello", 2, 1, None, 55, |s| {
        for (uid, col) in [(2, 7), (3, 8)] {
            s["players"][0]["units"].as_array_mut().unwrap().push(json!({"uid":uid,"kind":"chess","chessId":"chess_char_1_10_a","row":9,"col":col,"dir":"RIGHT","items":[]}));
        }
    });
    cast(&mut b);
    advance(&mut b, 6);
    let key = "cello:tango:atk";
    let old = if has(&b, 1, key) { 1 } else { 2 };
    assert!(has(&b, old, key));
    b.actor_mut(3 - old)
        .put(Buff::new("test:rank", json!({"atkPct":0.01})));
    advance(&mut b, 1);
    assert!(has(&b, old, key));
    advance(&mut b, 6);
    assert!(has(&b, 3 - old, key));
    assert!(!has(&b, old, key));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn blaze_interruption_cancels_the_final_blast() {
    let mut b = field("char_017_huang", 2, 1);
    cast(&mut b);
    advance(&mut b, 60);
    let mut stun = Buff::new("test:stun", json!({}));
    stun.flags = json!({"stun":true});
    b.actor_mut(0).put(stun);
    let hp = b.actors()[0].hp();
    let j = crate::operator_field::enemy(&b);
    let enemy = b.actors()[j].hp();
    advance(&mut b, 2);
    assert!(!b.actors()[0].active);
    assert_eq!(b.actors()[0].hp(), hp);
    assert_eq!(b.actors()[j].hp(), enemy);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn nearl_uses_facing_when_the_enemy_is_outside_the_cross() {
    let mut b = scenario("chess_char_6_05_b", 2, 1, None, 45, |_| {});
    let j = crate::operator_field::enemy(&b);
    b.reposition_enemy(j, (3., 9.));
    advance(&mut b, 1);
    cast(&mut b);
    advance(&mut b, 10);
    let sun = b
        .actors()
        .iter()
        .find(|a| a.key() == "token_10019_nearl2_sword")
        .unwrap();
    assert_eq!(sun.tile(), b.actors()[0].front_tile());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn nearl_cannot_burst_without_a_free_tile() {
    let mut b = scenario("chess_char_6_05_b", 2, 1, None, 50, |s| {
        for (uid, (row, col)) in [(8, 6), (10, 6), (9, 5), (9, 7)].into_iter().enumerate() {
            s["players"][0]["units"].as_array_mut().unwrap().push(json!({"uid":uid+2,"kind":"chess","chessId":"chess_char_1_10_a","row":row,"col":col,"dir":"RIGHT","items":[]}));
        }
    });
    let j = crate::operator_field::enemy(&b);
    cast(&mut b);
    advance(&mut b, 10);
    assert!(
        !b.actors()
            .iter()
            .any(|a| a.key() == "token_10019_nearl2_sword")
    );
    assert!(!b.actors()[j].flag(Flag::Stun));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gavial_defers_only_damage_past_a_later_barrier() {
    let mut b = field("char_1026_gvial2", 2, 1);
    cast(&mut b);
    let mut shield = Buff::new("test:late", json!({}));
    shield.set_absorption(150.);
    b.actor_mut(0).put(shield);
    let j = crate::operator_field::enemy(&b);
    let lost = b.deal_damage(
        0,
        crate::support::ordinary_damage(
            Some(j),
            simcore_model::combat::DamageType::True,
            200.,
        ),
    );
    assert_eq!(lost, 25.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hoshi_throws_at_the_opening_spell_event() {
    let mut b = field("char_1044_hsgma2", 1, 1);
    let j = crate::operator_field::enemy(&b);
    cast(&mut b);
    advance(&mut b, 2);
    let hp = b.actors()[j].hp();
    advance(&mut b, 5);
    assert!(b.actors()[j].hp() < hp);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hoshi_repeats_the_three_hit_attack() {
    let mut b = field("char_1044_hsgma2", 1, 1);
    b.hooks_mut()
        .on_before_attack
        .on(-100, false, |_, i, _, _, profile| {
            if i == 0 {
                assert_eq!(profile.hits, 3);
            }
        });
    cast(&mut b);
    advance(&mut b, 110);
    assert!(b.actors()[0].attack_count() >= 2);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn chen_retargets_without_a_free_slash_before_the_first_hit() {
    let mut b = field("char_1050_chen3", 1, 2);
    let j = crate::operator_field::enemy(&b);
    b.reposition_enemy(j, (6.5, 9.));
    cast(&mut b);
    b.lose_hp(j, 1e9, None, &[]);
    #[derive(Debug, Default)]
    struct Slashes(usize);
    b.hooks_mut().on_damage_taken.on(0, false, |b, _, hit, _| {
        if hit.tags.contains(&"chen3:slash") {
            b.content_mut().get_or_default::<Slashes>().0 += 1;
        }
    });
    advance(&mut b, 180);
    assert_eq!(b.content().get::<Slashes>().unwrap().0, 10);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn periodic_extension_preserves_the_clock_and_only_replaces_the_snapshot_when_requested() {
    let (mut b, enemies) = duel(&[(9, 2), (9, 3)], &[("enemy_10028_vtswd", (11., 9.))], |_| {});
    let j = enemies[0];
    let dt = b.dt();
    let poison = |source, data, frames: u32| {
        let mut buff = Buff::new("test:poison", json!(null));
        buff.left = f64::from(frames) * dt;
        buff.source = Some(source);
        buff.ticker = Some(Cadence::delayed(1.).ticker(data, |_, _, _| {}));
        buff
    };
    let state = |b: &Battle| {
        let buff = b.actors()[j].buff("test:poison").unwrap();
        let clock = buff.ticker.unwrap();
        (buff.source, clock.data, clock.elapsed(), buff.left)
    };
    b.actor_mut(j).put_or_extend(poison(0, 10., 2));
    advance(&mut b, 1);
    b.actor_mut(j).put_or_extend(poison(1, 20., 4));
    b.actor_mut(j).put_or_extend(poison(1, 30., 2));
    assert_eq!(state(&b), (Some(0), 10., dt, 4. * dt));

    advance(&mut b, 4);
    assert!(!has(&b, j, "test:poison"));
    b.actor_mut(j).put_or_extend(poison(1, 40., 4));
    assert_eq!(state(&b), (Some(1), 40., 0., 4. * dt));

    advance(&mut b, 1);
    b.actor_mut(j).extend_periodic(poison(0, 50., 5));
    assert_eq!(state(&b), (Some(0), 50., dt, 5. * dt));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn blue_poison_keeps_the_first_skill_multiplier_on_refresh() {
    let mut b = field("chess_char_2_02_b", 0, 2);
    let enemies = b
        .actors()
        .iter()
        .enumerate()
        .filter(|(_, a)| a.is_enemy())
        .map(|(j, _)| j)
        .collect::<Vec<_>>();
    let scale = b.actors()[0]
        .skill_definition()
        .unwrap()
        .attack
        .attack_scale
        .unwrap();
    assert!(scale > 1.);
    for (j, skill) in [(enemies[0], true), (enemies[0], false), (enemies[1], false)] {
        let mut hit = crate::support::ordinary_damage(
            Some(0),
            simcore_model::combat::DamageType::Phys,
            100.,
        );
        hit = b.unit_attack(0).bind(hit);
        hit.is_skill = skill;
        b.deal_damage(j, hit);
    }
    let poison = |j: usize| {
        b.actors()[j]
            .buffs()
            .iter()
            .find(|v| v.key == "bluep:poison")
            .unwrap()
            .ticker
            .unwrap()
            .data
    };
    assert_eq!(poison(enemies[0]), poison(enemies[1]) * scale);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn typhon_aim_disarms_for_the_opening_second() {
    let mut b = field("char_2012_typhon", 2, 1);
    cast(&mut b);
    advance(&mut b, 5);
    assert!(b.actors()[0].flag(Flag::Disarm));
    advance(&mut b, 29);
    assert!(!b.actors()[0].flag(Flag::Disarm));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn typhon_stacks_fang_per_arrow() {
    let mut b = field("char_2012_typhon", 2, 1);
    let j = crate::operator_field::enemy(&b);
    for _ in 0..3 {
        let mut hit = crate::support::ordinary_damage(
            Some(0),
            simcore_model::combat::DamageType::Phys,
            100.,
        );
        hit.is_skill = true;
        hit.tags.push("typhon:rain");
        b.deal_damage(j, hit);
    }
    assert_eq!(
        b.actors()[0]
            .buffs()
            .iter()
            .find(|v| v.key == "talent:typhon:fang")
            .map(|v| v.stacks),
        Some(3)
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ling_sp_follows_the_soul_by_a_tenth_of_a_second() {
    let mut b = scenario("char_2023_ling", 1, 1, None, 60, |s| {
        s["players"][0]["units"].as_array_mut().unwrap().push(json!({"kind":"token","tokenId":"token_10020_ling_soul2","ownerUid":1,"row":9,"col":5,"dir":"RIGHT","items":[]}));
    });
    let j = b
        .actors()
        .iter()
        .position(|a| a.is_summon() && a.is_alive())
        .unwrap();
    let before = b.actors()[0].skill_sp_ratio();
    b.lose_hp(j, 1e9, None, &[]);
    assert!(has(&b, 0, "ling:t2"));
    assert_eq!(b.actors()[0].skill_sp_ratio(), before);
    advance(&mut b, 4);
    assert!(b.actors()[0].skill_sp_ratio() > before + 0.05);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn chongyue_first_segment_kill_refunds_sp_once() {
    let run = |kill: bool| {
        let mut b = field("char_2024_chyue", 1, 2);
        let j = crate::operator_field::enemy(&b);
        cast(&mut b);
        if kill {
            b.actor_mut(j).set_current_hp(1.);
        }
        advance(&mut b, 65);
        if kill {
            assert!(!b.actors()[j].alive);
        }
        b.actors()[0].skill_sp_ratio()
    };
    assert!(run(true) > run(false));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wang_redeploy_replenishes_the_stone_supply() {
    let mut b = field("char_2027_wang", 0, 1);
    let initial = b.summon_stock(0);
    assert!(initial > 0.);
    b.set_device_stock(0, initial, 0.);
    assert_eq!(b.summon_stock(0), 0.);
    assert!(b.move_redeploy(0, (9, 5), false));
    advance(&mut b, 45);
    assert_eq!(b.summon_stock(0), initial);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mostima_waits_for_the_next_pulse_on_entry() {
    let mut b = field("char_213_mostma", 1, 2);
    let j = crate::operator_field::enemy(&b);
    b.reposition_enemy(j, (14., 9.));
    cast(&mut b);
    advance(&mut b, 27);
    b.reposition_enemy(j, (7., 9.));
    advance(&mut b, 1);
    assert!(!b.actors()[j].flag(Flag::Stun));
    advance(&mut b, 30);
    assert!(b.actors()[j].flag(Flag::Stun));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn nearl_withdrawal_triggers_the_kazimierz_replacement() {
    use super::bench_entry::{joined, kazimierz_spec, start};
    let mut spec = kazimierz_spec(
        json!([{"uid":9,"idx":4,"kind":"chess","chessId":"chess_char_3_12_a","items":[],"bonds":["kazimierzShip"]}]),
    );
    spec["players"][0]["units"][1]["chessId"] = json!("chess_char_6_05_a");
    spec["players"][0]["units"][1]["skillIndex"] = json!(1);
    let mut b = start(&spec);
    assert_eq!(
        b.actors()[1].skill_definition().unwrap().id,
        "skchr_nearl2_2"
    );
    let mut protected = Buff::new("test:protected", json!({}));
    protected.flags = json!({"invulnerable":true,"noMove":true});
    b.actor_mut(crate::operator_field::enemy(&b)).put(protected);
    advance(&mut b, 60);
    assert!(
        b.actors()[1].active,
        "{:?}",
        (b.actors()[1].alive, b.actors()[1].time_left())
    );
    for _ in 0..1250 {
        advance(&mut b, 1);
        if !b.actors()[1].alive {
            break;
        }
    }
    advance(&mut b, 3);
    assert_eq!(
        b.actors()[1].last_exit_reason(),
        Some(simcore_engine::engine::DeathReason::Retreat),
        "{} {:?}",
        b.time(),
        joined(&b, 9)
    );
    assert!(joined(&b, 9).is_some());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wang_stone_reaches_the_adjacent_diagonal() {
    let mut b = scenario("char_2027_wang", 2, 1, None, 1, |s| {
        for col in [8, 9] {
            s["players"][0]["units"].as_array_mut().unwrap().push(json!({"kind":"token","tokenId":"token_10064_wang_stone1","ownerUid":1,"row":9,"col":col,"dir":"RIGHT","items":[]}));
        }
        s["routes"][0]["start"] = json!([11, 3]);
        s["routes"][0]["end"] = json!([11, 2]);
    });
    #[derive(Default, Debug)]
    struct Stone(bool);
    advance(&mut b, 25);
    let j = crate::operator_field::enemy(&b);
    b.reposition_enemy(j, (7., 10.));
    b.hooks_mut()
        .on_damage_taken
        .on(0, false, |b, target, d, _| {
            if b.actors()[target].tile() == (10, 7)
                && d.tags.contains(&"wang:stone")
                && d.source.is_some_and(|i| b.actors()[i].tile() == (9, 8))
            {
                b.content_mut().get_or_default::<Stone>().0 = true;
            }
        });
    advance(&mut b, 45);
    assert!(b.content().get::<Stone>().is_some_and(|s| s.0));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hp_write_hook_sees_skipped_loss_and_regeneration() {
    let mut b = field("char_017_huang", 0, 1);
    let hp = b.actors()[0].hp();
    b.hooks_mut().on_hp_delta.observe_all(0, false, |_, j, delta| {
        if j == 0 {
            *delta *= 0.5;
        }
    });
    b.apply_skipped_loss(0, 100., None, &[]);
    assert_eq!(b.actors()[0].hp(), hp - 50.);
    b.heal_with_options(
        0,
        0,
        30.,
        simcore_engine::engine::HealOptions {
            regen: true,
            ..simcore_engine::engine::HealOptions::SELF
        },
    );
    assert_eq!(b.actors()[0].hp(), hp - 35.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hoshi_only_carries_the_overkill_from_hp_loss() {
    let mut b = field("char_1044_hsgma2", 1, 1);
    let hp = b.actors()[0].max_hp();
    b.apply_skipped_loss(0, hp * 2.25, None, &[]);
    assert_eq!(b.actors()[0].hp(), 1.);
    assert!(b.actors()[0].alive);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hoshi_repays_negative_hp_before_the_next_hit_in_the_same_frame() {
    let mut b = field("char_1044_hsgma2", 1, 1);
    let hp = b.actors()[0].max_hp();
    b.deal_damage(
        0,
        crate::support::ordinary_damage(
            None,
            simcore_model::combat::DamageType::True,
            hp + 150.,
        ),
    );
    assert_eq!(b.actors()[0].hp(), 1.);
    b.heal_with_options(
        0,
        0,
        100.,
        simcore_engine::engine::HealOptions {
            ignore_heal_free: true,
            ..simcore_engine::engine::HealOptions::SELF
        },
    );
    assert_eq!(b.actors()[0].hp(), 1.);
    b.apply_skipped_loss(0, 2. * hp - 100., None, &[]);
    assert!(b.actors()[0].alive);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn shadow_killer_spends_the_mark_at_windup() {
    fn first(interrupt: bool) -> f64 {
        let (mut b, e) = duel(&[(9, 7)], &[("enemy_1299_ymkilr", (7., 9.))], |_| {});
        let j = e[0];
        b.release_held(0);
        b.reposition_enemy(j, (10., 9.));
        advance(&mut b, 135);
        b.reposition_enemy(j, (7., 9.));
        #[derive(Debug, Default)]
        struct Swing(f64);
        b.hooks_mut()
            .on_damage_taken
            .on(0, false, |b, target, d, _| {
                if target == 0 && d.is_attack() && b.content().get::<Swing>().is_none() {
                    b.content_mut().get_or_default::<Swing>().0 = d.amount;
                }
            });
        for _ in 0..120 {
            if b.actors()[j].in_attack_state(b.time()) {
                break;
            }
            advance(&mut b, 1);
        }
        assert!(b.actors()[j].in_attack_state(b.time()) && b.content().get::<Swing>().is_none());
        if interrupt {
            let mut v = Buff::new("test:stun", json!({}));
            v.flags = json!({"stun":true});
            v.left = 0.5;
            b.actor_mut(j).put(v);
        }
        advance(&mut b, 220);
        b.content().get::<Swing>().unwrap().0
    }
    assert_eq!(first(true) * 2., first(false));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn shadow_killer_grass_cannot_rearm_the_spent_mark() {
    let (mut b, e) = duel(&[(9, 7)], &[("enemy_1299_ymkilr", (7., 9.))], |_| {});
    let j = e[0];
    #[derive(Debug, Default)]
    struct Swings(Vec<f64>);
    b.hooks_mut()
        .on_damage_taken
        .on(0, false, |b, target, d, _| {
            if target == 0 && d.is_attack() {
                b.content_mut().get_or_default::<Swings>().0.push(d.amount);
            }
        });
    for _ in 0..150 {
        advance(&mut b, 1);
        if b.content().get::<Swings>().is_some() {
            break;
        }
    }
    assert!(b.content().get::<Swings>().is_some());
    b.release_held(0);
    b.actor_mut(j).suppress_stealth_on_release();
    let mut grass = Buff::new("test:grass", json!({}));
    grass.flags = json!({"stealth":true});
    b.actor_mut(j).put(grass);
    b.reposition_enemy(j, (10., 9.));
    advance(&mut b, 4);
    b.reposition_enemy(j, (7., 9.));
    advance(&mut b, 220);
    let hits = &b.content().get::<Swings>().unwrap().0;
    assert_eq!(hits[1], hits[2], "{hits:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn angel_fills_a_vacant_blessing_on_later_deploy() {
    let mut b = scenario("char_103_angel", 0, 1, None, 1, |s| {
        s["players"][0]["units"].as_array_mut().unwrap().push(json!({"uid":2,"kind":"chess","chessId":"chess_char_1_10_a","row":9,"col":5,"dir":"RIGHT","items":[]}));
    });
    advance(&mut b, 50);
    b.retreat(
        1,
        simcore_engine::engine::DeathReason::Retreat,
        false,
        false,
    );
    b.retreat(
        0,
        simcore_engine::engine::DeathReason::Retreat,
        false,
        false,
    );
    assert!(b.redeploy_operator(0, None, None));
    advance(&mut b, 12);
    assert!(!has(&b, 1, "talent:angel_bless_ally"));
    assert!(b.redeploy_operator(1, None, None));
    advance(&mut b, 3);
    assert!(has(&b, 1, "talent:angel_bless_ally"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn angel_overload_adds_both_base_interval_modifiers() {
    let mut b = field("char_103_angel", 2, 1);
    let before = b.actors()[0].interval();
    cast(&mut b);
    let ratio = b.actors()[0].interval() / before;
    assert!((ratio - 0.84).abs() < 1e-6, "{ratio}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn silverash_gives_initial_sp_at_equal_eye_cost() {
    let mut b = scenario("chess_char_5_08_a", 2, 1, None, 45, |s| {
        s["players"][0]["units"].as_array_mut().unwrap().push(json!({"uid":2,"kind":"chess","chessId":"chess_char_1_10_a","row":9,"col":5,"dir":"RIGHT","items":[]}));
    });
    let eye = b.actors()[0]
        .summon_definition("token_10057_svash2_eagle3")
        .unwrap()["stats"]["cost"]
        .as_f64()
        .unwrap();
    b.actor_mut(1).set_base_deployment_cost(eye);
    assert_eq!(b.actors()[1].redeployment_cost(), eye);
    let before = b.actors()[1].skill_sp_ratio();
    assert!(b.move_redeploy(1, (9, 4), false));
    assert!(
        b.actors()[1].skill_sp_ratio() > before,
        "{:?}",
        (
            before,
            b.actors()[1].skill_sp_ratio(),
            eye,
            b.actors()[1].redeployment_cost()
        )
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn block_position_hook_overrides_the_normal_outer_ring() {
    let (mut b, e) = duel(&[(9, 7)], &[("enemy_1007_slime", (10., 9.))], |_| {});
    b.hooks_mut()
        .on_block_stand
        .on(0, false, |b, i, _, to| *to = b.actors()[i].position());
    b.reposition_enemy(e[0], (7.3, 9.));
    advance(&mut b, 40);
    assert_eq!(b.actors()[e[0]].blocker(), Some(0));
    assert_eq!(b.actors()[e[0]].position(), b.actors()[0].position());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn bacchus_cage_holds_the_enemy_at_the_center() {
    let mut b = field("chess_char_6_07_b", 2, 1);
    let j = crate::operator_field::enemy(&b);
    cast(&mut b);
    advance(&mut b, 20);
    b.reposition_enemy(j, (7.4, 9.));
    advance(&mut b, 1);
    let mut d = crate::support::ordinary_damage(
        Some(0),
        simcore_model::combat::DamageType::Element,
        5000.,
    );
    d.element = Some("neural");
    b.deal_damage(j, d);
    advance(&mut b, 12);
    let i = b.actors()[j].blocker().unwrap();
    assert_eq!(b.actors()[i].key(), "token_10055_phatm2_mndclv");
    let (x, y) = b.actors()[i].position();
    let (ex, ey) = b.actors()[j].position();
    assert!((x - ex).hypot(y - ey) <= 0.200001, "{x} {y} {ex} {ey}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn angelina_chant_already_lifts_and_applies_weightless() {
    let mut b = field("char_1015_aglna2", 1, 1);
    let j = crate::operator_field::enemy(&b);
    cast(&mut b);
    advance(&mut b, 2);
    assert!(has(&b, 0, "aglna2:chant"));
    assert!(b.actors()[0].flag(Flag::Liftoff));
    assert!(has(&b, j, "aglna2:weightless:1"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn angelina_glide_only_hits_the_moving_head() {
    let mut b = field("char_1015_aglna2", 1, 1);
    let j = crate::operator_field::enemy(&b);
    cast(&mut b);
    b.reposition_enemy(j, (3., 9.));
    advance(&mut b, 24);
    b.reposition_enemy(j, (7., 9.));
    advance(&mut b, 3);
    assert!(!b.actors()[j].flag(Flag::Levitate));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn angelina_must_finish_takeoff_before_moving_to_a_flier() {
    let mut b = scenario("char_1015_aglna2", 2, 1, None, 20, |s| {
        s["spawns"][0]["enemyKey"] = json!("enemy_1005_yokai");
        s["routes"][0]["start"] = json!([9, 8]);
        s["enemyOverrides"]["enemy_1005_yokai"] = s["enemyOverrides"]["enemy_1007_slime"].clone();
    });
    cast(&mut b);
    advance(&mut b, 12);
    assert!(has(&b, 0, "aglna2:clip"));
    assert!(!has(&b, 0, "aglna2:move"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lappland_body_attacks_while_the_pack_is_out() {
    let mut b = field("chess_char_6_06_b", 2, 1);
    let seen = std::rc::Rc::new(std::cell::Cell::new(0.));
    let hit = seen.clone();
    b.hooks_mut().on_damage_hit.on(0, false, move |_, _, d| {
        if d.source == Some(0) && d.is_attack() {
            hit.set(d.amount)
        }
    });
    cast(&mut b);
    advance(&mut b, 90);
    crate::operator_field::close(seen.get(), b.actors()[0].attack());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lappland_s2_four_drones_keep_their_own_ramps_out_of_range() {
    let mut b = field("chess_char_6_06_b", 1, 1);
    let j = crate::operator_field::enemy(&b);
    let hits = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = hits.clone();
    b.hooks_mut().on_damage_hit.on(0, false, move |_, _, d| {
        if d.tags.contains(&"droneAttack") {
            log.borrow_mut().push(d.amount)
        }
    });
    cast(&mut b);
    advance(&mut b, 20);
    b.reposition_enemy(j, (1., 11.));
    advance(&mut b, 47);
    let hits = hits.borrow();
    assert!(hits.len() >= 8, "{hits:?}");
    for k in 1..4 {
        crate::operator_field::close(hits[k], b.actors()[0].attack() * 0.35);
        crate::operator_field::close(hits[k + 4], b.actors()[0].attack() * 0.50);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn thorns_tide_grows_by_a_fraction_of_its_initial_radius() {
    let mut b = field("chess_char_6_01_b", 1, 1);
    let j = crate::operator_field::enemy(&b);
    cast(&mut b);
    advance(&mut b, 36);
    b.reposition_enemy(j, (5., 11.));
    advance(&mut b, 275); // the unit flies to its tile before it drifts and grows
    b.reposition_enemy(j, (8., 11.55));
    advance(&mut b, 1);
    assert!(has(&b, j, "thorn2:rot:1:1"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn thorns_alc_y_scales_the_cached_alchemy_attack() {
    let mut b = scenario(
        "chess_char_6_01_b",
        1,
        1,
        Some("uniequip_003_thorn2"),
        20,
        |_| {},
    );
    let attack = b.actors()[0].attack();
    let hits = std::rc::Rc::new(std::cell::Cell::new(0.));
    let seen = hits.clone();
    b.hooks_mut().on_damage_hit.on(0, false, move |_, _, d| {
        if d.tags.contains(&"alchemy") {
            seen.set(d.amount)
        }
    });
    cast(&mut b);
    advance(&mut b, 55);
    crate::operator_field::close(hits.get(), attack * 1.15 * 1.4);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn pramanix_chills_on_crossing_between_two_snow_tiles() {
    let mut b = field("chess_char_5_07_b", 1, 1);
    let j = crate::operator_field::enemy(&b);
    cast(&mut b);
    advance(&mut b, 170);
    assert!(b.actors()[0].active);
    b.reposition_enemy(j, (8., 9.));
    advance(&mut b, 1);
    assert!(b.actors()[j].flag(Flag::Cold));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn pramanix_new_snow_hits_an_enemy_already_on_that_tile() {
    let mut b = field("chess_char_5_07_b", 0, 1);
    let j = crate::operator_field::enemy(&b);
    advance(&mut b, 165);
    b.reposition_enemy(j, (8., 9.));
    advance(&mut b, 1);
    b.reposition_enemy(j, (7., 9.));
    advance(&mut b, 1);
    let hp = b.actors()[j].hp();
    advance(&mut b, 150);
    assert!(b.actors()[j].hp() < hp);
    let again = b.actors()[j].hp();
    advance(&mut b, 165);
    assert_eq!(again, b.actors()[j].hp());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn pramanix_spreads_all_full_tiles_to_every_neighbor() {
    let mut b = field("chess_char_5_07_b", 1, 1);
    let j = crate::operator_field::enemy(&b);

    cast(&mut b);
    advance(&mut b, 990);
    b.reposition_enemy(j, (4., 10.));
    advance(&mut b, 1);
    assert!(b.actors()[0].active);
    assert!(b.battlefield().ground_terrain((10, 5)));
    crate::operator_field::close(
        b.actors()[j].mul(simcore_engine::engine::Attr::MoveMul),
        0.76,
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn pramanix_checks_end_tiles_before_the_new_layer() {
    let mut b = scenario("chess_char_5_07_b", 1, 1, None, 20, |s| {
        s["players"][0]["units"][0]["col"] = json!(4)
    });
    assert!(b.battlefield().is_goal((9, 2)));
    let frozen = |b: &Battle| {
        b.actors()
            .iter()
            .any(|a| a.alive && a.key() == "token_10058_sbell2_icetgt")
    };
    cast(&mut b);
    advance(&mut b, 825);
    assert!(!frozen(&b));
    advance(&mut b, 165);
    assert!(frozen(&b));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn pramanix_cannot_propagate_snow_before_the_first_snowfall() {
    let mut b = field("chess_char_5_07_b", 0, 1);
    let j = crate::operator_field::enemy(&b);
    cast(&mut b);
    advance(&mut b, 6);
    assert!(
        !b.actors()[j]
            .buffs()
            .iter()
            .any(|f| f.key.contains("sbell2:snow"))
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn allied_line_shot_hits_each_overlapping_foe_once() {
    let mut b = field("chess_char_5_08_b", 2, 2);
    let j = crate::operator_field::enemy(&b);
    for k in [j, j + 1] {
        b.reposition_enemy(k, (8., 9.));
    }
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let hits = seen.clone();
    b.enemy_line_projectile(0, (1., 0.), 10., 0.3, 0.8, move |_, j, _, _| {
        hits.borrow_mut().push(j);
        false
    });
    advance(&mut b, 1);
    assert!(seen.borrow().is_empty());
    advance(&mut b, 11);
    let mut targets = seen.borrow().clone();
    targets.sort();
    assert_eq!(targets, [j, j + 1]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn silverash_bird_pierces_on_its_diagonal_after_launch() {
    let mut b = field("chess_char_5_08_b", 2, 3);
    let j = crate::operator_field::enemy(&b);
    cast(&mut b);
    for _ in 0..90 {
        if b.actors()[0].active {
            break;
        }
        advance(&mut b, 1);
    }
    assert!(b.actors()[0].active);
    b.reposition_enemy(j, (8., 10.));
    b.reposition_enemy(j + 1, (8.7, 10.55));
    b.reposition_enemy(j + 2, (5.7, 10.));
    b.actor_mut(j)
        .put(Buff::new("test:priority", json!({"taunt":10})));
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let hits = seen.clone();
    b.hooks_mut().on_damage_hit.on(0, false, move |_, j, d| {
        if d.source == Some(0) && d.is_attack() {
            hits.borrow_mut().push(j)
        }
    });
    assert!(b.force_attack(0, Some(&[j]), false));
    assert!(seen.borrow().is_empty());
    advance(&mut b, 10);
    assert_eq!(*seen.borrow(), [j, j + 1]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn acrbot_death_blast_caches_boosted_attack_before_cleanup() {
    let mut b = field("chess_char_5_22_b", 0, 1);
    let j = crate::operator_field::enemy(&b);
    let base = b.actors()[0].attack();
    cast(&mut b);
    advance(&mut b, 10);
    let boosted = b.actors()[0].attack();
    assert!(boosted > base);
    let hp = b.actors()[j].hp();
    b.lose_hp(0, 1e9, None, &[]);
    assert!(!b.actors()[0].alive);
    advance(&mut b, 25); // it goes off 0.7 s after the death
    crate::operator_field::close(hp - b.actors()[j].hp(), 1.5 * boosted);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn chen_gains_one_slash_when_a_marked_foe_dies_after_retargeting() {
    let mut b = field("char_1050_chen3", 1, 2);
    let j = crate::operator_field::enemy(&b);
    b.reposition_enemy(j, (6.5, 9.));
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = seen.clone();
    b.hooks_mut()
        .on_damage_taken
        .on(0, false, move |_, j, d, _| {
            if d.tags.contains(&"chen3:slash") {
                log.borrow_mut().push(j)
            }
        });
    cast(&mut b);
    for _ in 0..50 {
        advance(&mut b, 1);
        if !seen.borrow().is_empty() {
            break;
        }
    }
    let first = seen.borrow()[0];
    let mut hidden = Buff::new("test:hide", json!({}));
    hidden.flags = json!({"untargetable":true});
    b.actor_mut(first).put(hidden);
    advance(&mut b, 15);
    assert_ne!(seen.borrow()[1], first);
    b.lose_hp(first, 1e9, None, &[]);
    advance(&mut b, 165);
    assert_eq!(seen.borrow().len(), 11);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn thorns_alc_y_extends_vision_around_the_forward_anchor() {
    let mut b = scenario(
        "chess_char_6_01_b",
        1,
        1,
        Some("uniequip_003_thorn2"),
        30,
        |_| {},
    );
    let j = crate::operator_field::enemy(&b);
    b.reposition_enemy(j, (8., 10.));
    advance(&mut b, 2);
    assert!(!b.battlefield().ground_terrain((10, 8)));
    assert!(has(&b, j, "thorn2:roadside"));
    b.reposition_enemy(j, (5., 11.));
    advance(&mut b, 2);
    assert!(!has(&b, j, "thorn2:roadside"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn thorns_alc_y_closes_the_sea_with_the_extra_anchor() {
    let mut b = scenario(
        "chess_char_6_01_b",
        2,
        1,
        Some("uniequip_003_thorn2"),
        30,
        |s| {
            s["players"][0]["units"].as_array_mut().unwrap().push(json!({"uid":2,"kind":"chess","chessId":"chess_char_1_10_a","row":10,"col":6,"dir":"RIGHT","items":[]}));
        },
    );
    let j = crate::operator_field::enemy(&b);
    cast(&mut b);
    advance(&mut b, 45);
    assert!(has(&b, j, "thorn2:sea"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn angelina_turns_back_when_the_flight_target_disappears() {
    let mut b = scenario("char_1015_aglna2", 2, 1, None, 20, |s| {
        s["spawns"][0]["enemyKey"] = json!("enemy_1005_yokai");
        s["routes"][0]["start"] = json!([9, 8]);
        s["enemyOverrides"]["enemy_1005_yokai"] = s["enemyOverrides"]["enemy_1007_slime"].clone();
    });
    cast(&mut b);
    for _ in 0..90 {
        advance(&mut b, 1);
        if has(&b, 0, "aglna2:move") {
            break;
        }
    }
    assert!(has(&b, 0, "aglna2:move"));
    let j = crate::operator_field::enemy(&b);
    b.reposition_enemy(j, (1., 9.));
    advance(&mut b, 12);
    assert!(!has(&b, 0, "aglna2:move"));
    assert_eq!(b.actors()[0].tile(), (9, 6));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn pramanix_snow_neither_hurts_slows_nor_wears_under_an_untargetable_enemy() {
    let mut b = field("chess_char_5_07_b", 1, 1);
    let j = crate::operator_field::enemy(&b);
    advance(&mut b, 170);
    let mut hide = Buff::new("test:hide", json!({}));
    hide.flags = json!({"untargetable": true});
    b.actor_mut(j).put(hide);
    b.reposition_enemy(j, (12., 9.));
    advance(&mut b, 1);
    let hp = b.actors()[j].hp();
    b.reposition_enemy(j, (7., 9.));
    advance(&mut b, 1);
    assert_eq!(b.actors()[j].hp(), hp);
    assert!(!has(&b, j, "sbell2:snow"));
    b.reposition_enemy(j, (12., 9.));
    advance(&mut b, 1);
    b.actor_mut(j).remove("test:hide");
    b.reposition_enemy(j, (7., 9.));
    advance(&mut b, 1);
    assert!(b.actors()[j].hp() < hp);
    assert!(has(&b, j, "sbell2:snow"));
}

/// The target disappears 24 frames into a two-tile flight.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn angelina_flies_home_on_the_fallback_leg() {
    let mut b = scenario("char_1015_aglna2", 2, 1, None, 20, |s| {
        s["spawns"][0]["enemyKey"] = json!("enemy_1005_yokai");
        s["routes"][0]["start"] = json!([9, 8]);
        s["enemyOverrides"]["enemy_1005_yokai"] = s["enemyOverrides"]["enemy_1007_slime"].clone();
    });
    cast(&mut b);
    for _ in 0..90 {
        advance(&mut b, 1);
        if has(&b, 0, "aglna2:move") {
            break;
        }
    }
    advance(&mut b, 23);
    assert!(has(&b, 0, "aglna2:move"));
    let j = crate::operator_field::enemy(&b);
    b.reposition_enemy(j, (1., 9.));
    let mut home = 0;
    while has(&b, 0, "aglna2:move") {
        advance(&mut b, 1);
        home += 1;
    }
    // The check on the 24th frame, then 1.23 tiles back at base speed 1.8 on the fallback curve.
    assert_eq!(home, 21);
    assert_eq!(b.actors()[0].tile(), (9, 6));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cello_partner_rechecks_every_nine_frames() {
    let mut b = scenario("char_245_cello", 1, 1, None, 55, |s| {
        for (uid, col) in [(2, 7), (3, 8)] {
            s["players"][0]["units"].as_array_mut().unwrap().push(json!({"uid":uid,"kind":"chess","chessId":"chess_char_1_10_a","row":9,"col":col,"dir":"RIGHT","items":[]}));
        }
    });
    cast(&mut b);
    let key = "cello:attack";
    for _ in 0..40 {
        if has(&b, 1, key) || has(&b, 2, key) { break; }
        advance(&mut b, 1);
    }
    let old = if has(&b, 1, key) { 1 } else { 2 };
    assert!(has(&b, old, key));
    b.actor_mut(3 - old)
        .put(Buff::new("test:rank", json!({"atkPct":0.01})));
    advance(&mut b, 11);
    assert!(has(&b, 3 - old, key));
    assert!(!has(&b, old, key));
}
