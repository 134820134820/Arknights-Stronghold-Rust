//! Who is in an aura, which state counts when two disagree, and what ends with a cast.
use super::enemy_ability_rules::{blows, duel, wait};
use crate::operator_field::{advance, cast, scenario};
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff, Flag, StatusEvent};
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

fn foe(b: &Battle) -> usize {
    (0..b.actors().len()).find(|&j| b.actors()[j].is_enemy()).unwrap()
}

/// Whether `held` is on `j` while it carries `state`, after it is rid of it, and with it back on.
fn in_and_out(b: &mut Battle, j: usize, state: Value, held: impl Fn(&Battle) -> bool) -> [bool; 3] {
    flags(b, j, state.clone());
    advance(b, 12);
    let refused = held(b);
    b.actor_mut(j).remove("test:flags");
    advance(b, 12);
    let taken = held(b);
    flags(b, j, state);
    advance(b, 12);
    [refused, taken, held(b)]
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_enemy_that_hides_in_an_aura_stays_in_it() {
    for (id, skill, key) in [
        ("chess_char_3_09_a", Some(1), "skill:slbell_shred"),
        ("chess_char_5_12_a", None, "sluggish"),
    ] {
        for state in ["stealth", "untargetable", "invulnerable"] {
            let mut b = scenario(id, skill.unwrap_or(0), 1, None, 0, |_| {});
            while !b.actors().iter().any(|a| a.is_enemy()) {
                advance(&mut b, 1);
            }
            let e = foe(&b);
            flags(&mut b, e, json!({(state): true, "unblockable": true}));
            b.reposition_enemy(e, (8., 9.));
            if skill.is_some() {
                cast(&mut b);
                advance(&mut b, 30);
            }
            let seen = in_and_out(&mut b, e, json!({(state): true, "unblockable": true}), |b| has(b, e, key));
            assert_eq!(seen, [false, true, true], "{id} {state}");
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_new_mode_rechecks_its_own_aura_on_entry() {
    for (id, skill, ally, key) in [
        ("chess_char_3_27_a", 0, "chess_char_4_13_b", "talent:swire_guide"),
        ("chess_char_3_25_a", 1, "chess_char_4_13_b", "alga:aura"),
        ("char_213_mostma", 2, "chess_char_4_02_a", "aura:spRecovery"),
    ] {
        let mut b = beside(id, skill, ally);
        assert!(has(&b, 1, key), "{id}");
        flags(&mut b, 1, json!({"isolated": true}));
        advance(&mut b, 2);
        assert!(has(&b, 1, key), "{id}");
        cast(&mut b);
        advance(&mut b, 2);
        assert_eq!(b.actors()[0].attack_mode(), 1);
        assert!(!has(&b, 1, key), "{id}");
        b.actor_mut(1).remove("test:flags");
        advance(&mut b, 2);
        assert!(has(&b, 1, key), "{id}");
    }
}

fn beside(id: &str, skill: usize, other: &str) -> Battle {
    scenario(id, skill, 1, None, 12, |spec| {
        let mut ally = spec["players"][0]["units"][0].clone();
        ally["uid"] = json!(2);
        ally["col"] = json!(7);
        ally.as_object_mut().unwrap().remove("diy");
        ally["chessId"] = json!(other);
        spec["players"][0]["units"].as_array_mut().unwrap().push(ally);
    })
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_new_mode_restarts_its_own_aura_clocks() {
    let mut b = beside("chess_char_6_12_a", 1, "chess_char_4_13_b");
    advance(&mut b, 40);
    let regen = |b: &Battle| has(b, 1, "trait:bard:1");
    assert!(regen(&b));
    cast(&mut b);
    let mut waited = 0;
    advance(&mut b, 1);
    while !regen(&b) {
        waited += 1;
        assert!(waited <= 31);
        advance(&mut b, 1);
    }
    assert!((29..=31).contains(&waited), "{waited}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_ally_isolated_in_an_aura_stays_in_it() {
    let mut b = scenario("chess_char_4_13_b", 0, 1, None, 0, |spec| {
        let mut swire = spec["players"][0]["units"][0].clone();
        swire["uid"] = json!(2);
        swire["col"] = json!(5);
        swire["chessId"] = json!("chess_char_3_27_a");
        spec["players"][0]["units"].as_array_mut().unwrap().push(swire);
    });
    let guide = |b: &Battle| has(b, 0, "talent:swire_guide");
    flags(&mut b, 0, json!({"isolated": true}));
    advance(&mut b, 1);
    assert_eq!(in_and_out(&mut b, 0, json!({"isolated": true}), guide), [false, true, true]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_aura_that_keeps_asking_drops_who_hides() {
    let mut b = scenario("chess_char_6_01_a", 0, 1, None, 20, |_| {});
    let e = foe(&b);
    let seen = in_and_out(&mut b, e, json!({"stealth": true}), |b| has(b, e, "thorn2:vision"));
    assert_eq!(seen, [false, true, false]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_operator_that_hides_in_the_frost_stays_in_it() {
    let mut b = scenario("chess_char_4_13_b", 0, 1, None, 20, |spec| {
        spec["spawns"][0]["enemyKey"] = json!("enemy_1042_frostd");
        spec["enemyOverrides"] = json!({"enemy_1042_frostd": {"stats": {"atk": 0, "maxHp": 100000, "moveSpeed": 0.001}}});
    });
    let e = foe(&b);
    b.actor_mut(e).set_position((17., 9.));
    flags(&mut b, 0, json!({"stealth": true}));
    advance(&mut b, 2);
    b.actor_mut(e).set_position((8., 9.));
    let seen = in_and_out(&mut b, 0, json!({"stealth": true}), |b| has(b, 0, "ab:frost"));
    assert_eq!(seen, [false, true, true]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_later_of_levitation_and_ground_binding_counts() {
    use Status::{Groundbind, Levitate};
    for (order, flies) in [
        (&[Levitate, Groundbind][..], false),
        (&[Groundbind, Levitate], true),
        (&[Groundbind, Levitate, Groundbind], true),
    ] {
        let mut b = scenario("chess_char_4_13_b", 0, 1, None, 20, |_| {});
        let e = foe(&b);
        for &status in order {
            assert!(b.apply_status(None, e, StatusEvent::new(status, 1.)));
            advance(&mut b, 1);
        }
        assert_eq!(b.actors()[e].is_flying(), flies, "{order:?}");
        advance(&mut b, 32);
        assert!(!b.actors()[e].is_flying());
    }
}

/// A field with one enemy `key`, standing at its start.
fn lone(key: &str) -> (Battle, usize) {
    let b = scenario("chess_char_4_13_b", 0, 1, None, 6, |spec| {
        spec["spawns"][0]["enemyKey"] = json!(key);
        spec["enemyOverrides"] = json!({(key): {"stats": {"atk": 0, "maxHp": 1e7, "moveSpeed": 0.001}}});
    });
    let e = foe(&b);
    (b, e)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn enemies_refuse_what_their_passives_name() {
    use Status::{Fear, Levitate, Sleep, Stun};
    for (key, refused, taken) in [
        ("enemy_10127_rkmbst_2", &[Fear, Sleep][..], &[Stun][..]),
        ("enemy_10081_mpplai", &[Fear, Sleep, Stun, Levitate], &[]),
        ("enemy_1509_mousek", &[Sleep], &[Fear]),
        ("enemy_1511_mdrock", &[Sleep], &[Stun]),
    ] {
        let (mut b, e) = lone(key);
        for &status in refused {
            assert!(!b.apply_status(None, e, StatusEvent::new(status, 1.)), "{key} {status:?}");
        }
        for &status in taken {
            assert!(b.apply_status(None, e, StatusEvent::new(status, 1.)), "{key} {status:?}");
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mudrock_cannot_be_stunned_while_she_renews_her_shield() {
    let (mut b, e) = lone("enemy_1511_mdrock");
    while !has(&b, e, "ab:rockSteady") {
        assert!(b.time() < 40.);
        advance(&mut b, 1);
    }
    assert!(b.actors()[e].flag(Flag::NoDisplace));
    assert!(!b.apply_status(None, e, StatusEvent::new(Status::Stun, 1.)));
    advance(&mut b, 45);
    assert!(!has(&b, e, "ab:rockSteady"));
    assert!(b.apply_status(None, e, StatusEvent::new(Status::Stun, 1.)));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn blaze_casts_nothing_and_is_not_stunned_while_down() {
    let mut b = scenario("chess_char_6_02_a", 0, 1, None, 20, |_| {});
    b.deal_damage(0, crate::support::ordinary_damage(None, DamageType::True, 1e9));
    advance(&mut b, 1);
    let a = &b.actors()[0];
    assert!(a.is_alive() && a.flag(Flag::Silence));
    for status in [Status::Stun, Status::Freeze] {
        assert!(!b.apply_status(None, 0, StatusEvent::new(status, 5.)), "{status:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_slime_stunned_as_it_starts_to_run_runs_all_the_same() {
    let runs = |stun: Option<f64>| {
        let (mut b, e) = lone("enemy_10001_trslim");
        b.actor_mut(e).set_enemy_hp(4e6);
        while !has(&b, e, "ab:run") {
            assert!(b.time() < 30.);
            if stun.is_some_and(|at| (b.time() - at).abs() < 1e-6) {
                b.apply_status(None, e, StatusEvent::new(Status::Stun, 3.));
            }
            advance(&mut b, 1);
        }
        assert!(b.actors()[e].flag(Flag::Unblockable));
        b.time()
    };
    let end = runs(None);
    let early = runs(Some(end - 0.5));
    assert!((early - end + 0.5).abs() < 0.1, "{early} of {end}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_attraction_that_ends_leaves_the_one_before_it() {
    let mut b = scenario("chess_char_4_13_b", 0, 1, None, 6, |spec| {
        spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["moveSpeed"] = json!(1);
    });
    let e = foe(&b);
    flags(&mut b, e, json!({"unblockable": true}));
    advance(&mut b, 1);
    b.reposition_enemy(e, (9., 9.));
    let lure = |b: &mut Battle, source, col, span| {
        let event = StatusEvent { point: Some((9, col)), ..StatusEvent::new(Status::Attract, span) };
        assert!(b.apply_status(source, e, event));
        let x = b.actors()[e].position().0;
        advance(b, 12);
        b.actors()[e].position().0 - x
    };
    let there = lure(&mut b, None, 7, 6.);
    let back = lure(&mut b, Some(0), 10, 0.5);
    assert!(there < 0. && back > 0., "{there} {back}");
    advance(&mut b, 5);
    let x = b.actors()[e].position().0;
    advance(&mut b, 12);
    assert!(b.actors()[e].flag(Flag::Attract) && b.actors()[e].position().0 < x);
}

// A status its source ends itself is a buff apart: ending it leaves everyone else's.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ending_ones_own_status_leaves_the_others() {
    for status in [Status::Bind, Status::Freeze, Status::Silence, Status::Sleep] {
        let (mut b, e) = lone("enemy_1005_yokai");
        let left = |b: &Battle| b.actors()[e].buffs().iter().filter(|v| v.status_key() == status.key()).count();
        assert!(b.status(0, e, status, 5.));
        assert!(b.apply_status(Some(0), e, StatusEvent::own(status, 5.)));
        assert!(b.apply_status(None, e, StatusEvent::own(status, 5.)));
        assert_eq!(left(&b), 3, "{status:?}");
        b.end_status(e, status, 0);
        assert_eq!(left(&b), 2, "{status:?}");
        assert!(!b.actors()[e].has_status_of(status, 0));
        b.actor_mut(e).clear_status(status);
        assert_eq!(left(&b), 0, "{status:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_black_cloud_fires_its_shots_one_after_another() {
    let flyers = [(10., 9.), (10.3, 9.), (10.6, 9.), (10., 9.2)];
    let mut field = vec![("enemy_9009_acfort", flyers[0])];
    field.extend(flyers[1..].iter().map(|&at| ("enemy_1005_yokai", at)));
    let play = |stun: Option<f64>| {
        let (mut b, e) = duel(&[(9, 9)], &field, |spec| spec["routes"][0]["motion"] = json!("FLY"));
        wait(&mut b, 40., |b| e[1..].iter().all(|&j| !b.actors()[j].is_alive()));
        let fed = b.time();
        if let Some(after) = stun {
            wait(&mut b, 40., |b| b.time() > fed + after);
            b.status(0, e[0], Status::Stun, 1.);
        }
        wait(&mut b, 40., |b| b.time() > fed + 9.);
        let shots = blows(&b, |h| h.source == Some(e[0]) && !h.attack && h.time > fed);
        (fed, shots.iter().map(|h| h.time).collect::<Vec<_>>())
    };
    let (fed, shots) = play(None);
    assert_eq!(shots.len(), 3, "{shots:?} from {fed}");
    assert!(shots[0] > fed + 0.93, "{shots:?} from {fed}");
    assert!(shots.windows(2).all(|w| (w[1] - w[0] - 0.3).abs() < 0.07), "{shots:?}");
    let (_, cut) = play(Some(shots[0] - fed + 0.05));
    assert_eq!(cut.len(), 1, "{cut:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_bomb_drops_before_it_flies() {
    let bomber = [("enemy_1040_bombd", (10., 9.))];
    let (mut b, e) = duel(&[(9, 9)], &bomber, |spec| spec["routes"][0]["motion"] = json!("FLY"));
    let run = wait(&mut b, 20., |b| has(b, e[0], "ab:bombRun"));
    let hits = blows(&b, |h| h.source == Some(e[0]));
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert!((run - hits[0].time - 0.233).abs() < 0.09, "{hits:?} then {run}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_gargoyle_refills_hp_only_in_the_last_fifth_of_rebirth() {
    for key in ["enemy_1172_dugago", "enemy_1172_dugago_2"] {
        let (mut b, e) = lone(key);
        let full = b.actors()[e].max_hp();
        b.deal_damage(e, crate::support::ordinary_damage(None, DamageType::True, 1e9));
        advance(&mut b, 23);
        assert!(b.actors()[e].hp() <= 1., "{key} recovered too soon");
        advance(&mut b, 4);
        let fraction = b.actors()[e].hp() / full;
        assert!((0.3..0.7).contains(&fraction), "{key} at 0.9 s: {fraction}");
        advance(&mut b, 5);
        assert!(has(&b, e, "ab:stone") && b.actors()[e].hp() == full, "{key}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_gargoyle_is_reborn_before_it_is_stone_and_flies_after_its_clip() {
    let (mut b, e) = lone("enemy_1172_dugago");
    let kill = |b: &mut Battle| b.deal_damage(e, crate::support::ordinary_damage(None, DamageType::True, 1e9));
    kill(&mut b);
    advance(&mut b, 1);
    assert!(b.actors()[e].flag(Flag::Invulnerable) && !has(&b, e, "ab:stone"));
    kill(&mut b);
    advance(&mut b, 31);
    assert!(b.actors()[e].is_alive() && has(&b, e, "ab:stone") && !b.actors()[e].flag(Flag::Invulnerable));
    advance(&mut b, 303);
    assert!(!has(&b, e, "ab:stone") && !b.actors()[e].is_flying());
    advance(&mut b, 20);
    assert!(b.actors()[e].is_flying());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_puppet_is_reborn_once_more_to_come_back() {
    let (mut b, e) = lone("enemy_9010_acpupp");
    b.deal_damage(e, crate::support::ordinary_damage(None, DamageType::True, 1e9));
    advance(&mut b, 32);
    assert!(has(&b, e, "ab:hitCount") && !b.actors()[e].flag(Flag::Invulnerable));
    while has(&b, e, "ab:hitCount") {
        advance(&mut b, 1);
    }
    for _ in 0..28 {
        let a = &b.actors()[e];
        assert!(a.flag(Flag::Invulnerable) && a.flag(Flag::Unblockable));
        advance(&mut b, 1);
    }
    advance(&mut b, 4);
    let a = &b.actors()[e];
    assert!(!a.flag(Flag::Invulnerable) && !a.flag(Flag::Unblockable) && a.hp() > 1e6);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_returning_ally_waits_for_its_own_first_bard_pulse() {
    let mut b = beside("chess_char_6_12_a", 1, "chess_char_4_13_b");
    advance(&mut b, 40);
    assert!(has(&b, 1, "trait:bard:1"));
    b.retreat(1, simcore_engine::engine::DeathReason::Raid, false, false);
    assert!(b.redeploy_operator(1, None, None));
    advance(&mut b, 2);
    assert!(!has(&b, 1, "trait:bard:1"));
    advance(&mut b, 31);
    assert!(has(&b, 1, "trait:bard:1"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn alga_grants_the_same_value_again_on_return() {
    let mut b = beside("chess_char_3_25_a", 1, "chess_char_4_13_b");
    advance(&mut b, 40);
    assert!(has(&b, 1, "alga:aura"));
    b.retreat(1, simcore_engine::engine::DeathReason::Raid, false, false);
    assert!(b.redeploy_operator(1, None, None));
    advance(&mut b, 2);
    assert!(has(&b, 1, "alga:aura"));
}
