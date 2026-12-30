use crate::damage_field::{check, field, hit, loss, start, step};
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff};
use simcore_model::combat::DamageType;

fn iberia(count: usize) -> (Battle, usize) {
    let mut spec = field(&["1_08", "5_03"]);
    spec["players"][0]["bonds"] =
        json!({"iberiaShip":{"active":true,"tier":count/3,"count":count,"layers":0}});
    start(&spec)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn iberia_stacks_are_capped_per_attacker() {
    for (count, ratio) in [(3, 0.11), (6, 0.22)] {
        for sources in [&[0][..], &[0, 1], &[1, 0]] {
            let (mut b, t) = iberia(count);
            let per_stack = sources.iter().map(|&i| b.actors()[i].attack()).sum::<f64>() * ratio;
            for _ in 0..11 {
                for &source in sources {
                    hit(&mut b, source, t);
                }
                step(&mut b, 7);
            }
            check(loss(&mut b, t, 30), per_stack * 10.);
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn iberia_slow_expires_as_a_shared_stack() {
    use simcore_engine::engine::Attr;
    let (mut b, t) = iberia(6);
    hit(&mut b, 0, t);
    hit(&mut b, 1, t);
    check(b.actors()[t].mul(Attr::MoveMul), 0.92);
    step(&mut b, 310);
    check(b.actors()[t].mul(Attr::MoveMul), 1.);
    hit(&mut b, 0, t);
    check(b.actors()[t].mul(Attr::MoveMul), 0.96);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn iberia_reads_live_attack_and_keeps_only_the_last_pulse_on_death() {
    for early in [false, true] {
        let (mut b, t) = iberia(3);
        let atk = b.actors()[0].attack();
        hit(&mut b, 0, t);
        if !early {
            check(loss(&mut b, t, 31), atk * 0.11);
            b.actor_mut(0)
                .put(Buff::new("test:atk", json!({"atkFlat":500.})));
            check(loss(&mut b, t, 30), (atk + 500.) * 0.11);
            b.actor_mut(0).remove("test:atk");
        }
        b.lose_hp(0, 100000., None, &[]);
        assert!(!b.actors()[0].alive);
        check(
            loss(&mut b, t, 31),
            if early { 0. } else { (atk + 500.) * 0.11 },
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn iberia_skips_hit_events_only_while_the_attacker_lives() {
    let mut spec = field(&["1_08"]);
    spec["players"][0]["bonds"] =
        json!({"iberiaShip":{"active":true,"tier":1,"count":3,"layers":0}});
    spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["res"] = json!(40.);
    let (mut b, t) = start(&spec);
    hit(&mut b, 0, t);
    let base = b.actors()[0].attack() * 0.11 * 0.6;
    let mut guard = Buff::new("test:layer", Value::Null);
    guard.shield = 1;
    b.actor_mut(t).put(guard);
    b.hooks_mut().on_damage_calculate.on(0, false, |_, _, h| {
        if h.tags.contains(&"bond:iberia") {
            h.amount *= 2.;
        }
    });
    check(loss(&mut b, t, 31), base * 2.);
    assert!(b.actors()[t].buffs().iter().any(|f| f.key == "test:layer"));
    // With its source gone, the pulse still triggers damage modifiers: it spends the layer,
    // then deals damage at the last cached attack, without a source calculation.
    b.lose_hp(0, 100000., None, &[]);
    check(loss(&mut b, t, 30), 0.);
    assert!(!b.actors()[t].buffs().iter().any(|f| f.key == "test:layer"));
    check(loss(&mut b, t, 30), base);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn iberia_external_pulses_respect_the_shells_skipped_modifier_filter() {
    for shell in [false, true] {
        let (mut b, t) = iberia(3);
        hit(&mut b, 0, t);
        let mut counter = Buff::new("test:counter", Value::Null);
        counter.flags = json!({"hitCount":true,"hitCancel":shell});
        b.actor_mut(t).put(counter);
        check(loss(&mut b, t, 31), if shell { 0. } else { 1. });
        check(
            b.deal_damage(t, crate::support::ordinary_damage(Some(0), DamageType::True, 100.)),
            1.,
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn iberia_dynamic_tree_splash_uses_centres() {
    for (gap, splash) in [(1.69, true), (1.71, false)] {
        let mut spec = field(&["1_08", "5_03"]);
        spec["players"][0]["bonds"] =
            json!({"iberiaShip":{"active":true,"tier":2,"count":6,"layers":0}});
        spec["spawns"][0]["count"] = json!(2);
        spec["spawns"][0]["interval"] = json!(0.1);
        let (mut b, first) = start(&spec);
        step(&mut b, 5);
        let second = b
            .actors()
            .iter()
            .enumerate()
            .find(|(i, a)| *i != first && a.is_enemy() && a.alive)
            .unwrap()
            .0;
        // The older enemy wins splash selection if admitted by the 1.7 radius.
        let before = b.actors()[first].hp();
        for _ in 0..60 {
            let (x, y) = b.actors()[first].position();
            b.reposition_enemy(second, (x + gap, y));
            hit(&mut b, 0, second);
            if b.actors()[first].hp() < before {
                break;
            }
            step(&mut b, 7);
        }
        assert_eq!(b.actors()[first].hp() < before, splash, "{gap}");
    }
}

// With no living source it asks the original source.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn iberia_counts_sourceless_damage_for_its_original_source() {
    for (original, stacks) in [(Some(0), 1.), (None, 0.)] {
        let (mut b, t) = iberia(3);
        let atk = b.actors()[0].attack();
        b.deal_damage(t, crate::support::sourceless_damage(DamageType::True, 1., original, original));
        check(loss(&mut b, t, 31), atk * 0.11 * stacks);
    }
}
