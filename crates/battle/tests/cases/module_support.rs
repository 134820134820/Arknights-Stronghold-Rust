use crate::operator_field::{advance, cast, close, enemy, scenario, setup};
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, Flag};
use simcore_engine::unit_content::DamageType;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_mostima_global_slow_yields_to_local_aura() {
    for (module, outer, inner) in [(None, 1., 0.82), (Some("uniequip_002_mostma"), 0.82, 0.67)] {
        for (x, rate) in [(8, inner), (10, outer)] {
            let b = scenario("char_213_mostma", 0, 1, module, 30, |s| {
                s["routes"][0]["start"] = json!([9, x]);
            });
            let j = enemy(&b);
            let factor = b.actors()[j].mul(simcore_engine::engine::Attr::MoveMul);
            eprintln!("{module:?} x={x} multiplier={factor}");
            close(factor, rate);
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_mostima_uses_personal_recovery_rate() {
    for (module, rate) in [(None, 1.4), (Some("uniequip_003_mostma"), 1.9)] {
        let mut b = setup("char_213_mostma", 0, 1, module, 30);
        let start = b.actors()[0].skill_points();
        advance(&mut b, 180);
        close(b.actors()[0].skill_points() - start, (rate * 7_f64).floor() - rate.floor());
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_nymph_recovers_once_during_nearby_element_bursts() {
    for element in ["apoptosis", "erosion"] {
        let mut b = setup("chess_char_6_10_b", 1, 2, Some("uniequip_003_nymph"), 30);
        let start = b.actors()[0].skill_points();
        advance(&mut b, 30);
        close(b.actors()[0].skill_points() - start, 1.);
        let j = enemy(&b);
        for target in [j, j + 1] {
            let mut hit = crate::support::ordinary_damage(Some(0), DamageType::Element, 5000.);
            hit.element = Some(element);
            b.deal_damage(target, hit);
        }
        advance(&mut b, 6);
        assert!(b.actors()[j].flag(Flag::BurstLock));
        let start = b.actors()[0].skill_points();
        advance(&mut b, 100);
        close(b.actors()[0].skill_points() - start, 4.);
        for target in [j, j + 1] {
            b.reposition_enemy(target, (1., 9.));
        }
        advance(&mut b, 10);
        let start = b.actors()[0].skill_points();
        advance(&mut b, 30);
        close(b.actors()[0].skill_points() - start, 1.);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn nymph_gains_from_an_enemy_that_turned_target_free_inside_her_range() {
    for (module, before, stacks) in [(Some("none"), false, 1), (Some("none"), true, 0), (Some("uniequip_002_nymph"), false, 0)] {
        let mut b = setup("chess_char_6_10_b", 1, 1, module, 30);
        let j = enemy(&b);
        let hide = |b: &mut Battle| {
            let mut free = Buff::new("test:free", json!({}));
            free.flags = json!({"untargetable":true});
            b.actor_mut(j).put(free);
        };
        let at = b.actors()[j].position();
        b.reposition_enemy(j, (1., 9.));
        advance(&mut b, 3);
        if before {
            hide(&mut b);
        }
        b.reposition_enemy(j, at);
        advance(&mut b, 3);
        if !before {
            hide(&mut b);
        }
        advance(&mut b, 3);
        let mut hit = crate::support::ordinary_damage(Some(0), DamageType::Element, 5000.);
        hit.element = Some("apoptosis");
        b.deal_damage(j, hit);
        assert!(b.actors()[j].flag(Flag::BurstLock));
        let keys = b.actors()[0].buffs().iter().filter(|f| f.key == "nymph:key").count();
        assert_eq!(keys, stacks, "{module:?} {before}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_dusk_freeling_feeds_one_sp_per_45_frames() {
    for (module, count) in [("uniequip_002_dusk", 1), ("uniequip_003_dusk", 2)] {
        let mut b = setup("chess_char_6_17_b", 2, 1, Some(module), 65);
        let mut tokens: Vec<_> = b
            .actors()
            .iter()
            .enumerate()
            .filter(|(_, a)| a.is_alive() && a.summon_owner() == Some(0))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(tokens.len(), count);
        // Only Y feeds SP. Check each survivor separately as the pair leaves.
        let sp = b.actors()[0].skill_points();
        advance(&mut b, 90);
        close(
            b.actors()[0].skill_points() - sp,
            if count == 2 { 7. } else { 3. },
        );
        while let Some(token) = tokens.pop() {
            b.withdraw_token(token);
            let sp = b.actors()[0].skill_points();
            advance(&mut b, 45);
            close(b.actors()[0].skill_points() - sp, (if count == 2 && tokens.is_empty() { 2. } else { 1. }) + tokens.len() as f64);
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn dusk_y_renewed_freeling_keeps_a_single_recovery_timer() {
    let mut b = setup("chess_char_6_17_b", 2, 1, Some("uniequip_003_dusk"), 65);
    let dragons = |b: &Battle| {
        b.actors()
            .iter()
            .enumerate()
            .filter(|(_, a)| a.is_alive() && a.summon_owner() == Some(0))
            .map(|(i, a)| (i, a.deployment()))
            .collect::<Vec<_>>()
    };
    let pair = dragons(&b);
    assert_eq!(pair.len(), 2);
    cast(&mut b);
    advance(&mut b, 760);
    // Only the repeatedly struck tile should survive the initial 25 seconds.
    let survivors = dragons(&b);
    assert_eq!(survivors.len(), 1);
    assert!(pair.contains(&survivors[0]));
    b.end_skill(0);
    let sp = b.actors()[0].skill_points();
    advance(&mut b, 45);
    close(b.actors()[0].skill_points() - sp, 1. + 1.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_angel_blesses_two_distinct_allies_in_addition_to_self() {
    for (module, count) in [(None, 1), (Some("uniequip_002_angel"), 2)] {
        let mut b = scenario("char_103_angel", 0, 1, module, 15, |s| {
            for n in 2..=4 {
                s["players"][0]["units"].as_array_mut().unwrap().push(json!({"uid":n,"kind":"chess","chessId":"chess_char_5_24_b","row":9,"col":n,"dir":"RIGHT","items":[],"skillIndex":1,"potential":6}));
            }
        });
        let blessed = b
            .actors()
            .iter()
            .filter(|a| a.buffs().iter().any(|f| f.key == "talent:angel_bless_ally"))
            .count();
        assert!(
            b.actors()[0]
                .buffs()
                .iter()
                .any(|f| f.key == "talent:angel_bless")
        );
        assert_eq!(blessed, count);
        b.lose_hp(0, 1e7, None, &[]);
        advance(&mut b, 3);
        assert!(!b.actors()[0].is_alive());
        assert!(b.actors()[1..4].iter().all(|a| {
            a.is_alive() && !a.buffs().iter().any(|f| f.key == "talent:angel_bless_ally")
        }));
    }
}
