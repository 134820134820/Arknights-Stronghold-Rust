//! Auras that ask only as somebody comes in, and what an owner takes with it as it leaves.
use super::enemy_ability_rules::{blows, duel};
use super::leaders::{giant_board, hold, seated};
use crate::summon_field::token;
use crate::operator_field::{advance, cast, scenario};
use serde_json::{Value, json};
use simcore_engine::engine::{
    Battle, Buff, DeathReason, Flag, SkillActivation, SpGainOptions, SpSource, StatusEvent,
};
use simcore_model::combat::{DamageType, Status};

fn flags(b: &mut Battle, i: usize, flags: Value) {
    let mut buff = Buff::new("test:flags", Value::Null);
    buff.flags = flags;
    buff.persist = true;
    b.actor_mut(i).put(buff);
}

fn has(b: &Battle, i: usize, key: &str) -> bool {
    b.actors()[i].buffs().iter().any(|buff| buff.key == key)
}

fn status(b: &Battle, i: usize, key: &str) -> bool {
    b.actors()[i].buffs().iter().any(|buff| buff.status_key() == key)
}

fn foe(b: &Battle) -> usize {
    (0..b.actors().len()).find(|&j| b.actors()[j].is_enemy()).unwrap()
}

fn leave(b: &mut Battle, i: usize) {
    b.retreat(i, DeathReason::Retreat, false, false);
    assert!(!b.actors()[i].alive);
}

/// Whether `held` while `j` carries `state`, after it is rid of it, and with it back on.
fn in_and_out(b: &mut Battle, j: usize, state: Value, held: impl Fn(&Battle) -> bool) -> [bool; 3] {
    flags(b, j, state.clone());
    advance(b, 4);
    let refused = held(b);
    b.actor_mut(j).remove("test:flags");
    advance(b, 4);
    let taken = held(b);
    flags(b, j, state);
    advance(b, 4);
    [refused, taken, held(b)]
}

const HIDDEN: [&str; 3] = ["stealth", "untargetable", "invulnerable"];

/// Unit 0 casts, and the skill has opened.
fn open(b: &mut Battle) {
    cast(b);
    for _ in 0..90 {
        if b.actors()[0].active {
            return;
        }
        advance(b, 1);
    }
    panic!("the skill never opened");
}

/// `id`, casting `skill` if given, with one slime that comes before it already in `state`.
fn met(id: &str, skill: Option<usize>, state: &str, edit: impl FnOnce(&mut Value)) -> (Battle, usize) {
    let mut b = scenario(id, skill.unwrap_or(0), 1, None, 0, edit);
    while !b.actors().iter().any(|a| a.is_enemy()) {
        advance(&mut b, 1);
    }
    let e = foe(&b);
    flags(&mut b, e, json!({(state): true}));
    b.reposition_enemy(e, (17., 9.));
    advance(&mut b, 2);
    if skill.is_some() && !b.actors()[0].active {
        open(&mut b);
    }
    b.reposition_enemy(e, (7., 9.));
    (b, e)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_enemy_that_hides_in_an_operators_aura_stays_in_it() {
    for (id, skill, aura) in [
        ("chess_char_3_17_a", None, "front"),
        ("char_1502_crosly", Some(0), "smoke"),
        ("char_4138_narant", None, "trouble"),
        ("chess_char_2_09_a", None, "feast"),
        ("chess_char_5_11_a", None, "candle"),
        ("chess_char_6_08_a", Some(0), "logos:kill"),
    ] {
        for state in HIDDEN {
            let (mut b, e) = met(id, skill, state, |_| {});
            let seen = in_and_out(&mut b, e, json!({(state): true}), |b| b.in_aura(0, aura, e));
            assert_eq!(seen, [false, true, true], "{id} {state}");
            leave(&mut b, 0);
            advance(&mut b, 2);
            assert!(!b.in_aura(0, aura, e), "{id}");
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn aosta_marks_the_hidden_too() {
    for state in HIDDEN {
        let (mut b, e) = met("chess_char_2_08_a", None, state, |_| {});
        let seen = in_and_out(&mut b, e, json!({(state): true}), |b| b.in_aura(0, "front", e));
        assert_eq!(seen, [true; 3], "{state}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn every_smoke_counts() {
    let missed = |copies: usize| {
        let mut b = scenario("char_1502_crosly", 1, 1, None, 20, |spec| {
            let units = spec["players"][0]["units"].as_array_mut().unwrap();
            for (k, col) in [5, 4].into_iter().enumerate() {
                let mut other = units[0].clone();
                other["uid"] = json!(k + 2);
                other["col"] = json!(col);
                if k + 1 >= copies {
                    other["chessId"] = json!("chess_char_1_10_a");
                    other.as_object_mut().unwrap().remove("diy");
                }
                units.push(other);
            }
        });
        let e = foe(&b);
        for i in 0..copies {
            b.gain_skill_points(i, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
            assert!(b.actors()[i].active || b.activate_ready_skill(i, SkillActivation::StoredCharge));
        }
        b.reposition_enemy(e, (6., 9.));
        advance(&mut b, 3);
        // The third unit has no dodge of its own.
        let tank = Buff::new("test:tank", json!({"hpFlat": 1e12}));
        b.actor_mut(2).put(tank);
        let tries = 2000;
        let landed = (0..tries)
            .filter(|_| {
                let mut hit = crate::support::ordinary_damage(Some(e), DamageType::Phys, 1e4);
                hit = b.begin_enemy_attack(e, hit.kind).bind(hit);
                b.deal_damage(2, hit) > 0.
            })
            .count();
        1. - landed as f64 / f64::from(tries)
    };
    let (one, two) = (missed(1), missed(2));
    assert!(one > 0.05, "{one}");
    assert!((two - (1. - (1. - one) * (1. - one))).abs() < 0.05, "{one} {two}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_enemy_that_hides_in_the_gas_stays_in_it() {
    for state in HIDDEN {
        let (mut b, e) = met("chess_char_4_13_b", None, state, |spec| {
            spec["players"][0]["units"][0]["items"] = json!(["chess_item_5_12_e_a"]);
        });
        let seen = in_and_out(&mut b, e, json!({(state): true}), |b| b.in_aura(0, "acarm143", e));
        assert_eq!(seen, [false, true, true], "{state}");
    }
}

/// An operator at (7, 9) and the enemy `key` at (17, 9).
fn apart(key: &str) -> (Battle, usize) {
    let (b, e) = duel(&[(9, 7)], &[(key, (17., 9.))], |_| {});
    (b, e[0])
}

// A target's own clock runs from the moment it comes in.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_pulse_comes_one_interval_after_its_target_came_in() {
    for key in ["enemy_1234_dsubrl", "enemy_1439_dslntf"] {
        for wait in [7, 20] {
            let (mut b, e) = apart(key);
            b.lose_hp(e, 1., Some(0), &[]);
            advance(&mut b, wait);
            let came = b.time();
            b.actor_mut(e).set_position((7., 9.));
            advance(&mut b, 75);
            let pulses = blows(&b, |h| h.source == Some(e) && h.target == 0 && !h.attack && h.time > came);
            let first = pulses.first().unwrap_or_else(|| panic!("{key}")).time - came;
            assert!((1. - 1e-6..1.08).contains(&first), "{key} {wait}: {first}");
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_operator_that_hides_in_an_enemys_aura_stays_in_it() {
    for (key, aura) in [("enemy_1234_dsubrl", "nest"), ("enemy_1439_dslntf", "nucleus")] {
        for state in HIDDEN {
            let (mut b, e) = apart(key);
            b.lose_hp(e, 1., Some(0), &[]);
            flags(&mut b, 0, json!({(state): true}));
            b.actor_mut(e).set_position((7., 9.));
            let seen = in_and_out(&mut b, 0, json!({(state): true}), |b| b.in_aura(e, aura, 0));
            assert_eq!(seen, [false, true, true], "{key} {state}");
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_holy_guard_speeds_up_the_hidden_too() {
    let guard = ("enemy_1174_duholy_2", (7., 9.));
    let (mut b, _) = duel(&[(9, 7)], &[guard, ("enemy_1175_dushdo_2", (7.5, 9.))], |_| {});
    flags(&mut b, 0, json!({"stealth": true}));
    advance(&mut b, 2);
    assert!(has(&b, 0, "ab:forceField"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_enemy_that_hides_in_the_flame_stays_fragile() {
    let (mut b, e) = met("chess_char_1_14_a", None, "stealth", |spec| {
        spec["players"][0]["bonds"] = json!({"yanShip": {"count": 6, "tier": 2, "active": true}});
        spec["players"][0]["bondEffectOverrides"]["bondeffect_yan_2"] = json!("bondeffect_yan");
    });
    let dragon = (0..b.actors().len()).find(|&i| b.actors()[i].key() == "enemy_9012_acloon").unwrap();
    let at = b.actors()[dragon].position();
    b.reposition_enemy(e, at);
    let seen = in_and_out(&mut b, e, json!({"stealth": true}), |b| b.in_aura(dragon, "fragile", e));
    assert_eq!(seen, [false, true, true]);
}

/// `id` casting its skill `skill` beside a slime.
fn casting(id: &str, skill: usize) -> (Battle, usize) {
    let mut b = scenario(id, skill, 1, None, 20, |_| {});
    let e = foe(&b);
    cast(&mut b);
    (b, e)
}

fn ignite(b: &mut Battle, e: usize) {
    for _ in 0..100 {
        let mut hit = crate::support::ordinary_damage(Some(0), DamageType::Arts, 1.);
        hit = b.unit_attack(0).bind(hit);
        hit.is_skill = b.actors()[0].active;
        b.deal_damage(e, hit);
        if status(b, e, "artsFragile") {
            return;
        }
    }
    panic!("no scorch");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn reed_scorch_pulses_from_the_hit_that_lit_each_enemy() {
    let mut b = scenario("char_1020_reed2", 2, 2, None, 20, |_| {});
    // The attack she opened with lands before the skill.
    flags(&mut b, 0, json!({"disarm":true}));
    advance(&mut b, 30);
    cast(&mut b);
    let targets: Vec<_> = (0..b.actors().len()).filter(|&i| b.actors()[i].is_enemy()).collect();
    let [a, z] = targets[..] else { panic!() };
    assert!(targets.iter().all(|&j| !status(&b, j, "artsFragile")));
    ignite(&mut b, a);
    let hp = b.actors()[a].hp();
    advance(&mut b, 4);
    assert_eq!(b.actors()[a].hp(), hp);
    ignite(&mut b, z);
    let later = b.actors()[z].hp();
    advance(&mut b, 4);
    let after = b.actors()[a].hp();
    assert!(after < hp);
    assert_eq!(b.actors()[z].hp(), later);
    advance(&mut b, 4);
    assert!(b.actors()[z].hp() < later);
    advance(&mut b, 21);
    assert_eq!(b.actors()[a].hp(), after);
    advance(&mut b, 5);
    assert!(b.actors()[a].hp() < after);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_scorch_goes_with_reed2() {
    for skill in [None, Some(2)] {
        let mut b = scenario("char_1020_reed2", 2, 1, None, 20, |_| {});
        let e = foe(&b);
        if skill.is_some() {
            cast(&mut b);
        }
        let key = if skill.is_some() { "reed2:diffuse" } else { "reed2:scorch" };
        ignite(&mut b, e);
        assert!(has(&b, e, key));
        leave(&mut b, 0);
        assert!(!has(&b, e, key) && !status(&b, e, "artsFragile"), "{skill:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn reed_exit_clears_shared_normal_scorch_but_not_anothers_skill_scorch() {
    for skill in [false, true] {
        let mut b = scenario("char_1020_reed2", 2, 1, None, 20, |spec| {
            let units = spec["players"][0]["units"].as_array_mut().unwrap();
            let mut other = units[0].clone();
            other["uid"] = json!(2);
            other["col"] = json!(5);
            units.push(other);
        });
        let e = foe(&b);
        if skill {
            cast(&mut b);
        }
        ignite(&mut b, e);
        assert!(status(&b, e, "artsFragile"));
        leave(&mut b, 1);
        assert!(!has(&b, e, "reed2:scorch"));
        assert_eq!(has(&b, e, "reed2:diffuse"), skill);
        assert_eq!(status(&b, e, "artsFragile"), skill);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_shadows_go_with_wisdel() {
    let shadows = |b: &Battle| b.actors().iter().filter(|a| a.alive && a.summon_owner() == Some(0)).count();
    let (mut b, _) = casting("char_1035_wisdel", 2);
    advance(&mut b, 60);
    assert!(shadows(&b) > 0);
    leave(&mut b, 0);
    assert_eq!(shadows(&b), 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_lure_goes_with_sbell2() {
    let mut b = scenario("chess_char_5_07_b", 2, 1, None, 20, |_| {});
    let e = foe(&b);
    b.reposition_enemy(e, (8., 9.));
    advance(&mut b, 1);
    open(&mut b);
    assert!(status(&b, e, "attract"));
    leave(&mut b, 0);
    assert!(!status(&b, e, "attract"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn what_her_stones_left_goes_with_wang() {
    for (skill, marks) in [(0, &["wang:qushi", "sluggish"][..]), (1, &["wang:slow"])] {
        // A stone brings a second one beside it as it lands: the two are a line.
        let mut b = scenario("char_2027_wang", skill, 1, None, 20, |spec| {
            spec["players"][0]["units"].as_array_mut().unwrap().push(token("token_10064_wang_stone1", 8));
        });
        let e = foe(&b);
        b.reposition_enemy(e, (8., 9.));
        advance(&mut b, 2);
        assert!(marks.iter().all(|key| status(&b, e, key)), "{skill}");
        // Another's halt stays.
        b.apply_status(None, e, StatusEvent::new(Status::Sluggish, 9.));
        leave(&mut b, 0);
        assert!(marks[0] != "wang:qushi" || status(&b, e, "sluggish"));
        assert!(!marks.iter().any(|&key| key.starts_with("wang") && has(&b, e, key)), "{skill}");
        b.actor_mut(e).remove("sluggish");
        assert!(!status(&b, e, "sluggish"));
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hypothermia_finishes_all_selectable_frozen_targets_even_past_two() {
    let mut b = scenario("chess_char_4_09_b", 2, 4, None, 30, |_| {});
    cast(&mut b);
    let targets: Vec<_> = (0..b.actors().len()).filter(|&i| b.actors()[i].is_enemy()).collect();
    assert_eq!(targets.len(), 4);
    for &j in &targets {
        assert!(b.apply_status(None, j, StatusEvent::new(Status::Freeze, 6.)));
    }
    advance(&mut b, 2);
    flags(&mut b, targets[3], json!({"untargetable":true}));
    let hp: Vec<_> = targets.iter().map(|&j| b.actors()[j].hp()).collect();
    b.end_skill(0);
    for (n, &j) in targets.iter().enumerate() {
        assert_eq!(b.actors()[j].hp() < hp[n], n < 3, "target {n}");
        assert_eq!(has(&b, j, "freeze"), n == 3, "target {n}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hypothermia_keeps_a_freeze_only_in_her_range_and_while_she_stands() {
    for gone in [true, false] {
        let (mut b, e) = casting("chess_char_4_09_b", 2);
        assert!(b.apply_status(None, e, StatusEvent::new(Status::Freeze, 6.)));
        advance(&mut b, 45);
        assert!(has(&b, e, "freeze:1"));
        if gone {
            leave(&mut b, 0);
        } else {
            b.reposition_enemy(e, (17., 9.));
        }
        advance(&mut b, 2);
        assert!(!has(&b, e, "freeze:1"));
        let own = b.actors()[e].buffs().iter().find(|f| f.key == "freeze").unwrap().left;
        assert!((4. ..5.).contains(&own), "{gone} {own}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn civilight_eterna_shelters_nobody_once_gone() {
    let mut b = scenario("chess_char_6_12_b", 0, 1, None, 20, |spec| {
        let mut other = spec["players"][0]["units"][0].clone();
        other["uid"] = json!(2);
        other["col"] = json!(5);
        other["chessId"] = json!("chess_char_1_10_a");
        spec["players"][0]["units"].as_array_mut().unwrap().push(other);
        spec["spawns"][0]["enemyKey"] = json!("enemy_1010_demon");
    });
    let e = foe(&b);
    b.actor_mut(1).put(Buff::new("test:tank", json!({"hpFlat": 1e6})));
    let hit = |b: &mut Battle| b.deal_damage(1, crate::support::ordinary_damage(Some(e), DamageType::True, 100.));
    let sheltered = hit(&mut b);
    leave(&mut b, 0);
    assert!(hit(&mut b) > sheltered, "{sheltered}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_garrison_of_mizuki_slows_nothing_once_he_is_gone() {
    for gone in [false, true] {
        let mut b = scenario("chess_char_4_11_a", 0, 1, None, 20, |spec| {
            let mut other = spec["players"][0]["units"][0].clone();
            other["uid"] = json!(2);
            other["col"] = json!(5);
            other["chessId"] = json!("chess_char_1_10_a");
            spec["players"][0]["units"].as_array_mut().unwrap().push(other);
            spec["players"][0]["bonds"] = json!({"egirShip": {"active": false, "tier": 0, "count": 1, "layers": 40}});
        });
        let e = foe(&b);
        if gone {
            leave(&mut b, 0);
        }
        b.actor_mut(e).remove("gar:garrison_59_a:slow");
        assert!(!has(&b, e, "gar:garrison_59_a:slow"));
        b.deal_damage(e, crate::support::ordinary_damage(Some(1), DamageType::True, 1.));
        assert_eq!(has(&b, e, "gar:garrison_59_a:slow"), !gone);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_giant_needs_a_main_attack_target_to_start_luring() {
    let (mut b, giant, slimes, drone) = giant_board();
    let near = slimes[0];
    hold(&mut b, giant, &[], 300);
    hold(&mut b, giant, &[(near, 0.7, 0.)], 1);
    assert!(seated(&b, giant));
    // The drone is in the aura's reach but cannot trigger the seated ground attack.
    hold(&mut b, giant, &[(drone, 0., 1.)], 10);
    assert!(!b.actors()[giant].flag(Flag::Disarm));
    assert!(!status(&b, drone, "attract"));
    hold(&mut b, giant, &[(near, 1.4, 0.), (drone, 0., 1.)], 5);
    assert!(status(&b, drone, "attract"));
    assert!(status(&b, near, "attract"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_giant_lures_whoever_comes_near_while_it_casts() {
    let (mut b, giant, slimes, drone) = giant_board();
    let (near, late) = (slimes[0], slimes[1]);
    let lured = |b: &Battle| [near, late, drone].map(|j| status(b, j, "attract"));
    let mut frames = 0;
    while !status(&b, near, "attract") {
        assert!(frames < 1200);
        hold(&mut b, giant, &[(near, 0.5, 0.)], 1);
        frames += 1;
    }
    let start = b.time();
    assert!(b.actors()[giant].flag(Flag::Disarm));
    assert_eq!(lured(&b), [true, false, false]);
    // Reaching the tile and leaving the collider both keep the lure.
    hold(&mut b, giant, &[(near, 0., 0.), (late, 1., 0.), (drone, 0., 1.)], 2);
    assert_eq!(lured(&b), [true; 3]);
    hold(&mut b, giant, &[(near, 0., 0.), (late, 1., 0.)], 2);
    assert_eq!(lured(&b), [true; 3]);
    // Coming back does not give the first lure back to the aura.
    hold(&mut b, giant, &[(near, 0., 0.), (late, 1., 0.), (drone, 0., 1.)], 2);
    while status(&b, near, "attract") {
        assert!(b.time() - start < 5.2);
        assert!(seated(&b, giant));
        hold(&mut b, giant, &[(near, 0., 0.), (late, 1., 0.), (drone, 0., 1.)], 1);
    }
    assert!((b.time() - start - 5.).abs() < 0.11, "{}", b.time() - start);
    // The drone checks its source every half second.
    assert_eq!(lured(&b), [false, false, true]);
    assert!(!b.actors()[giant].flag(Flag::Disarm));
    leave(&mut b, giant);
    advance(&mut b, 18);
    assert!(!status(&b, drone, "attract"));
}
