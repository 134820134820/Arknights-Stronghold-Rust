use crate::damage_field::{check, field, hit, loss, start, step};
use serde_json::json;
use simcore_engine::engine::{Buff, DeathReason};

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn aosta_refresh_extends_duration_without_restarting_the_second() {
    let (mut b, t) = start(&field(&["2_08"]));
    hit(&mut b, 0, t);
    assert!(b.actors()[t].blocker().is_none());
    let first = loss(&mut b, t, 31);
    assert!(first > 0.);
    step(&mut b, 17);
    hit(&mut b, 0, t);
    check(loss(&mut b, t, 14), first);
    // A genuine gap starts a fresh clock.
    step(&mut b, 150);
    hit(&mut b, 0, t);
    check(loss(&mut b, t, 18), 0.);
    check(loss(&mut b, t, 14), first);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn aosta_wounds_a_blocked_enemy_and_it_bleeds_once_free() {
    let mut spec = field(&["2_08", "1_05"]);
    spec["players"][0]["units"][1]["col"] = json!(5);
    let (mut b, t) = start(&spec);
    b.reposition_enemy(t, (5.4, 10.));
    step(&mut b, 10);
    assert_eq!(b.actors()[t].blocker(), Some(1));
    for i in 0..2 {
        b.actor_mut(i).set_no_attack(true);
    }
    hit(&mut b, 0, t);
    check(loss(&mut b, t, 31), 0.);
    b.retreat(1, DeathReason::Retreat, false, false);
    assert!(loss(&mut b, t, 31) > 0.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ethan_refresh_extends_duration_without_restarting_the_second() {
    let (mut b, t) = start(&field(&["3_18"]));
    hit(&mut b, 0, t);
    let first = loss(&mut b, t, 31);
    assert!(first > 0.);
    step(&mut b, 17);
    hit(&mut b, 0, t);
    check(loss(&mut b, t, 14), first);
    // A genuine gap starts a fresh clock.
    step(&mut b, 150);
    hit(&mut b, 0, t);
    check(loss(&mut b, t, 18), 0.);
    check(loss(&mut b, t, 14), first);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn aosta_bleed_updates_the_attack_snapshot_only_on_a_new_hit() {
    let mut spec = field(&["2_08"]);
    spec["players"][0]["units"][0]["skillIndex"] = json!(1);
    let (mut b, t) = start(&spec);
    let atk = b.actors()[0].attack();
    hit(&mut b, 0, t);
    let base = loss(&mut b, t, 31);
    assert!(base > 0.);
    b.add_skill_charge(0);
    assert!(b.activate_ready_skill(0, simcore_engine::engine::SkillActivation::StoredCharge));
    let active = b.actors()[0].attack();
    assert!(active > atk);
    check(loss(&mut b, t, 30), base);
    hit(&mut b, 0, t);
    b.end_skill(0);
    check(loss(&mut b, t, 30), base * active / atk * 2.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hbound_heavy_poison_is_a_separate_hit() {
    #[derive(Default, Debug)]
    struct Pulses(Vec<(u32, f64)>);
    for mass in [2., 3.] {
        let mut spec = field(&["3_05"]);
        spec["players"][0]["units"][0]["skillIndex"] = json!(1);
        spec["players"][0]["units"][0]["col"] = json!(5);
        let (mut b, t) = start(&spec);
        let delta = mass - b.actors()[t].mass();
        b.actor_mut(t)
            .put(Buff::new("weight", json!({"massFlat":delta})));
        let attack = b.actors()[0].attack();
        b.hooks_mut()
            .on_damage_applied
            .on(0, false, |b, _, event, amount, _| {
                if event.tags.contains(&"zone") {
                    let tick = b.tick;
                    b.content_mut()
                        .get_or_default::<Pulses>()
                        .0
                        .push((tick, amount));
                }
            });
        b.add_skill_charge(0);
        assert!(b.activate_ready_skill(0, simcore_engine::engine::SkillActivation::StoredCharge));
        step(&mut b, 110);
        let pulses = &b.content().get::<Pulses>().unwrap().0;
        for &(time, value) in pulses {
            assert!(
                (value - attack * 0.14).abs() < 1e-5
                    || (mass >= 3. && (value - attack * 1.2).abs() < 1e-5),
                "{time} {value} vs {attack}"
            );
        }
        for ratio in [0.14, 1.2] {
            let ticks: Vec<_> = pulses
                .iter()
                .filter(|(_, v)| (*v - attack * ratio).abs() < 1e-5)
                .map(|p| p.0)
                .collect();
            if mass < 3. && ratio > 1. {
                assert!(ticks.is_empty());
            } else {
                assert!(ticks.len() >= 2);
                assert_eq!(ticks[1] - ticks[0], 30);
            }
        }
    }
}

fn shared_dot(id: &str) {
    let mut spec = field(&[id, id]);
    spec["players"][0]["units"][1]["chessId"] = json!(format!("chess_char_{id}_b"));
    let (mut b, t) = start(&spec);
    hit(&mut b, 0, t);
    let first = loss(&mut b, t, 31);
    assert!(first > 0.);
    step(&mut b, 10);
    let atk = b.actors()[0].attack();
    b.actor_mut(0)
        .put(Buff::new("test:atk", json!({"atkFlat":500.})));
    hit(&mut b, 1, t);
    // A refresh keeps the original clock. Only Aosta takes a new ATK snapshot,
    // from the original buff source, with the incoming blackboard.
    let refreshed = loss(&mut b, t, 20);
    if id != "2_08" {
        check(refreshed, first);
    } else {
        let (mut control, enemy) = start(&spec);
        let other_atk = control.actors()[1].attack();
        hit(&mut control, 1, enemy);
        let gold = loss(&mut control, enemy, 31);
        check(refreshed, gold * (atk + 500.) / other_atk);
    }
    check(loss(&mut b, t, 13), 0.);
    if id == "3_18" {
        // Normal Ethan deals 55 for 3s. Gold renews to 4s without replacing the 55.
        check(first, 55.);
        check(loss(&mut b, t, 78), 3. * first);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn shared_dot_blue_poison() {
    shared_dot("2_02");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn shared_dot_ethan() {
    shared_dot("3_18");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn shared_dot_aosta() {
    shared_dot("2_08");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn shared_dot_distinct_poisons_still_coexist() {
    let (mut b, t) = start(&field(&["2_02", "3_18"]));
    hit(&mut b, 0, t);
    let first = loss(&mut b, t, 31);
    assert!(first > 0.);
    hit(&mut b, 1, t);
    check(loss(&mut b, t, 31), first + 55.);
}
