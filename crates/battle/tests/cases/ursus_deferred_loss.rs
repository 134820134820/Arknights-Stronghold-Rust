use crate::damage_field::{check, field, loss, overflow_shield, start, step, ursus};
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff};
use simcore_model::combat::DamageType;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ursus_splits_only_mitigated_damage() {
    for (count, kind, raw, expected, cut) in [
        (3, DamageType::Phys, 100., 5., 0.),
        (6, DamageType::True, 100., 100., 0.),
        (6, DamageType::Phys, 100., 5., 0.15),
        (6, DamageType::Arts, 1000., 900., 0.15),
    ] {
        let (mut b, enemy) = ursus(count, &[]);
        let now = b.deal_damage(0, crate::support::ordinary_damage(Some(enemy), kind, raw));
        check(now, expected * (1. - cut));
        check(loss(&mut b, 0, 302), expected * cut);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ursus_does_not_bleed_from_blocked_or_dodged_hits() {
    for mode in ["shield", "dodge"] {
        let (mut b, enemy) = ursus(6, &[]);
        let mut guard = Buff::new("test:guard", Value::Null);
        if mode == "shield" {
            guard.shield = 1;
        } else {
            guard = Buff::new("test:guard", json!({"dodgeArts":1.}));
        }
        b.actor_mut(0).put(guard);
        let hit = || crate::support::ordinary_damage(Some(enemy), DamageType::Arts, 1000.);
        check(b.deal_damage(0, hit()), 0.);
        b.actor_mut(0).remove("test:guard");
        check(loss(&mut b, 0, 302), 0.);
        check(b.deal_damage(0, hit()), 765.);
        check(loss(&mut b, 0, 302), 135.);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ursus_deferred_loss_ends_on_departure() {
    for redeploy in [false, true] {
        let (mut b, enemy) = ursus(6, &[]);
        let old = b.actors()[0].deployment();
        b.deal_damage(0, crate::support::ordinary_damage(Some(enemy), DamageType::Arts, 1000.));
        if redeploy {
            b.lose_hp(0, 100000., None, &[]);
            assert!(!b.actors()[0].alive);
            b.grant_reborn_card(0);
            assert!(b.redeploy_operator(0, None, None));
            assert!(b.actors()[0].alive);
            assert_ne!(b.actors()[0].deployment(), old);
        }
        let deferred = loss(&mut b, 0, 302);
        if redeploy {
            check(deferred, 0.);
            // A new deployment starts with an empty damage_delta as well.
            let damage = b.deal_damage(0, crate::support::ordinary_damage(Some(enemy), DamageType::Arts, 100.));
            check(damage, 76.5);
            check(loss(&mut b, 0, 31), 1.35);
        } else {
            assert!(deferred > 0.);
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ursus_hellagur_keeps_four_independent_bleed_snapshots() {
    // Hold the live tier at the value of the four hits.
    let mut spec = field(&["4_03"]);
    spec["players"][0]["units"][0]["skillIndex"] = json!(1);
    spec["players"][0]["bonds"] =
        json!({"ursusShip":{"active":true,"tier":2,"count":6,"layers":114}});
    spec["flags"]["layerGainsEnabled"] = json!(false);
    let (mut b, enemy) = start(&spec);
    // 114 layers defer 20.7% of 280.6785 after defense.
    let raw = b.actors()[0].defense() + 280.6785;
    let mut group = Vec::new();
    for n in 1..=4 {
        let direct = b.deal_damage(0, crate::support::ordinary_damage(Some(enemy), DamageType::Phys, raw));
        check(direct, 222.5780505);
        if n < 4 {
            step(&mut b, 33);
            continue;
        }
        // Skipped damage emits no damage event, so read the HP loss counter around the four pulses.
        step(&mut b, 20);
        // Hellagur also regenerates on these frames.
        let taken = |b: &Battle| b.dump()["actors"][0]["stats"]["taken"].as_f64().unwrap();
        let mut last = taken(&b);
        for _ in 0..13 {
            step(&mut b, 1);
            let now = taken(&b);
            let removed = now - last;
            last = now;
            if removed > 0. {
                group.push((removed * 100.).round() as i32);
            }
        }
    }
    assert_eq!(group, [581, 1162, 1743, 2324]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ursus_history_belongs_to_the_member() {
    let mut spec = field(&["1_16", "1_16"]);
    spec["flags"]["layerGainsEnabled"] = json!(false);
    spec["players"][0]["bonds"] =
        json!({"ursusShip":{"active":true,"tier":2,"count":6,"layers":0}});
    let mut other = spec["spawns"][0].clone();
    other["time"] = json!(0.12);
    spec["spawns"].as_array_mut().unwrap().push(other);
    let (mut b, first) = start(&spec);
    let second = b
        .actors()
        .iter()
        .enumerate()
        .find(|(i, a)| *i != first && a.alive && a.is_enemy())
        .unwrap()
        .0;
    let hit = |source, amount| crate::support::ordinary_damage(Some(source), DamageType::Arts, amount);
    check(b.deal_damage(0, hit(first, 200.)), 153.);
    // A dead source ends its pulses. The member's damage_delta stays.
    b.lose_hp(first, 10000000., None, &[]);
    assert!(!b.actors()[first].alive);
    check(loss(&mut b, 0, 31), 0.);
    check(b.deal_damage(0, hit(second, 100.)), 76.5);
    check(b.deal_damage(1, hit(second, 100.)), 76.5);
    let hp = b.actors()[1].hp();
    check(loss(&mut b, 0, 302), 40.5);
    check(hp - b.actors()[1].hp(), 13.5);
    // All ten pulses have finished, but a later hit still sees the total.
    check(b.deal_damage(0, hit(second, 100.)), 76.5);
    check(loss(&mut b, 0, 31), 5.4);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ursus_rejected_hits_never_reissue_the_running_total() {
    let (mut b, j) = ursus(6, &[]);
    let hit = |amount| crate::support::ordinary_damage(Some(j), DamageType::Arts, amount);
    check(b.deal_damage(0, hit(100.)), 76.5);
    // A hit below 0.00001 is cancelled before damage scaling.
    b.deal_damage(0, hit(0.));
    b.deal_damage(0, hit(0.000001));
    b.deal_damage(0, crate::support::ordinary_damage(Some(j), DamageType::True, 100.));
    let mut guard = Buff::new("test:shield", Value::Null);
    guard.shield = 1;
    b.actor_mut(0).put(guard);
    check(b.deal_damage(0, hit(200.)), 0.);
    // A dodge later in injury order can still call the reaction with zero.
    let mut late = Buff::new("test:late", json!({"dodgeArts":1.}));
    late.injury.priority = -2000;
    b.actor_mut(0).put(late);
    check(b.deal_damage(0, hit(200.)), 0.);
    b.actor_mut(0).remove("test:late");
    check(loss(&mut b, 0, 31), 1.35);
    check(b.deal_damage(0, hit(100.)), 76.5);
    check(loss(&mut b, 0, 31), 1.35 + 2.7);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ursus_splits_before_overflow_but_after_injury_barriers() {
    for (overflow, capacity, immediate, first) in [
        (false, 200., 595., 10.5),
        (true, 200., 565., 13.5),
        (true, 765., 0., 13.5),
    ] {
        let (mut b, enemy) = ursus(6, &[]);
        let shield = if overflow {
            overflow_shield(capacity)
        } else {
            let mut barrier = Buff::new("test:barrier", Value::Null);
            barrier.set_absorption(capacity);
            barrier
        };
        b.actor_mut(0).put(shield);
        let hit = |raw| crate::support::ordinary_damage(Some(enemy), DamageType::Arts, raw);
        check(b.deal_damage(0, hit(1000.)), immediate);
        check(loss(&mut b, 0, 31), first);
        check(b.deal_damage(0, hit(100.)), 76.5);
        check(loss(&mut b, 0, 31), first + first + 1.35);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ursus_pulses_pass_every_shield() {
    for mode in ["layer", "barrier", "invulnerable", "vulnerable", "overflow"] {
        let (mut b, enemy) = ursus(6, &[]);
        check(
            b.deal_damage(0, crate::support::ordinary_damage(Some(enemy), DamageType::Arts, 1000.)),
            765.,
        );
        let mut buff = Buff::new("test:guard", Value::Null);
        match mode {
            "layer" => buff.shield = 1,
            "barrier" => buff.set_absorption(20.),
            "invulnerable" => buff.flags = json!({"invulnerable":true}),
            "vulnerable" => buff = Buff::new("test:guard", json!({"trueTakenMul":2.})),
            _ => buff = overflow_shield(10.),
        }
        b.actor_mut(0).put(buff);
        check(loss(&mut b, 0, 31), 13.5);
        let hit = || crate::support::ordinary_damage(Some(enemy), DamageType::True, 50.);
        check(
            b.deal_damage(0, hit()),
            match mode {
                "layer" | "invulnerable" => 0.,
                "barrier" => 30.,
                "vulnerable" => 100.,
                _ => 40.,
            },
        );
        if mode == "layer" {
            check(b.deal_damage(0, hit()), 50.);
        }
    }
}

#[derive(Debug, Default)]
struct DamageTrace(Vec<&'static str>);

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ursus_pulses_do_not_trigger_hits_or_hurt_sp() {
    let (mut b, enemy) = start(&field(&["1_01"]));
    let sp = b.actors()[0].skill_points();
    b.content_mut().get_or_default::<DamageTrace>();
    let h = b.hooks_mut();
    h.on_damage_hit.on(0, false, |b, j, _| {
        if j == 0 {
            b.content_mut()
                .get_or_default::<DamageTrace>()
                .0
                .push("hit");
        }
    });
    h.on_hp_damage.on(0, false, |b, j, _, _| {
        if j == 0 {
            b.content_mut()
                .get_or_default::<DamageTrace>()
                .0
                .push("transfer");
        }
    });
    h.on_modifier_applied.on(0, false, |b, _, _, j, _, _| {
        if j == 0 {
            b.content_mut()
                .get_or_default::<DamageTrace>()
                .0
                .push("modifier");
        }
    });
    h.on_damage_applied.on(0, false, |b, j, _, _, _| {
        if j == 0 {
            b.content_mut()
                .get_or_default::<DamageTrace>()
                .0
                .push("applied");
        }
    });
    h.on_damage_taken.on(0, false, |b, j, _, _| {
        if j == 0 {
            b.content_mut()
                .get_or_default::<DamageTrace>()
                .0
                .push("taken");
        }
    });
    b.schedule_deferred_bleed(enemy, 0, 20.);
    check(loss(&mut b, 0, 31), 20.);
    check(b.actors()[0].skill_points(), sp);
    assert!(b.content().get::<DamageTrace>().unwrap().0.is_empty());
    check(
        b.deal_damage(0, crate::support::ordinary_damage(Some(enemy), DamageType::True, 20.)),
        20.,
    );
    check(b.actors()[0].skill_points(), sp + 1.);
    assert_eq!(
        b.content().get::<DamageTrace>().unwrap().0,
        ["hit", "transfer", "modifier", "applied", "taken"]
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ursus_fatal_pulses_still_allow_zero_hp_prevention_and_death() {
    for rescue in [false, true] {
        let (mut b, enemy) = ursus(6, &[]);
        if rescue {
            b.hooks_mut()
                .on_fatal
                .on(0, false, |_, j, event, _, outcome| {
                    if j == 0 && event.tags.contains(&"bond:ursus") {
                        outcome.hold();
                    }
                });
        }
        let mut guard = Buff::new("test:count", Value::Null);
        guard.shield = 1;
        b.actor_mut(0).put(guard);
        let hp = b.actors()[0].hp();
        b.schedule_deferred_bleed(enemy, 0, hp + 1.);
        step(&mut b, 31);
        assert_eq!(b.actors()[0].alive, rescue);
        if rescue {
            check(b.actors()[0].hp(), 1.);
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ursus_small_uncancelled_hit_reissues_the_running_total() {
    for (amount, reissues) in [(0.000001, false), (0.00002, true)] {
        let (mut b, j) = ursus(6, &[]);
        let hit = |amount| crate::support::ordinary_damage(Some(j), DamageType::Arts, amount);
        check(b.deal_damage(0, hit(100.)), 76.5);
        b.deal_damage(0, hit(amount));
        // The new contribution is tiny, but a second copy of the old pulse is observable.
        check(loss(&mut b, 0, 31), if reissues { 2.7 } else { 1.35 });
    }
}
