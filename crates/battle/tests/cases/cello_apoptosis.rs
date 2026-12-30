use crate::operator_field::{advance, cast, enemy, scenario};
use serde_json::json;
use simcore_engine::engine::{Battle};
use simcore_model::combat::DamageType;

#[derive(Default, Debug)]
struct Pulses(Vec<(u32, usize, f64)>);

fn field(count: usize, skill: usize) -> Battle {
    let mut b = scenario("char_245_cello", skill, 2, Some("uniequip_003_cello"), 20, |spec| {
        if count == 2 {
            let mut unit = spec["players"][0]["units"][0].clone();
            unit["uid"] = json!(2);
            unit["col"] = json!(5);
            unit["chessId"] = json!("chess_char_6_diy2_b");
            spec["players"][0]["units"].as_array_mut().unwrap().push(unit);
        }
    });
    b.hooks_mut().on_damage_applied.on(0, false, |b, j, hit, amount, _| {
        if hit.tags.contains(&"elementDmg") {
            let tick = b.tick;
            b.content_mut().get_or_default::<Pulses>().0.push((tick, j, amount));
        }
    });
    b
}

fn burst(b: &mut Battle, e: usize) -> u32 {
    let mut gauge = crate::support::ordinary_damage(Some(0), DamageType::Element, 5000.);
    gauge.element = Some("apoptosis");
    b.deal_damage(e, gauge);
    assert!(b.actors()[e].buffs().iter().any(|f| f.key == "apoptosisBurst"));
    b.tick
}

fn pulses(b: &Battle, e: usize, from: u32) -> Vec<u32> {
    b.content().get::<Pulses>().unwrap().0.iter().filter(|p| p.1 == e).map(|p| p.0 - from).collect()
}

// Each enemy has its own clock, from the start of its burst.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cello_module_times_each_enemy_from_its_own_burst() {
    let mut b = field(1, 1);
    let (a, z) = (enemy(&b), enemy(&b) + 1);
    advance(&mut b, 11);
    let first = burst(&mut b, a);
    advance(&mut b, 14);
    let second = burst(&mut b, z);
    advance(&mut b, 70);
    for (e, from) in [(a, first), (z, second)] {
        let p = pulses(&b, e, from);
        assert!(p[0] <= 1 && p[1] == p[0] + 30 && p[2] == p[0] + 60, "{p:?}");
    }
}

// A second 塑心 adds nothing to an enemy that already has it.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn two_cellos_modules_damage_an_enemy_once() {
    let mut b = field(2, 1);
    let e = enemy(&b);
    let from = burst(&mut b, e);
    advance(&mut b, 70);
    let p = pulses(&b, e, from);
    assert_eq!(p.len(), 3, "{p:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cello_module_starts_anew_as_her_mode_changes() {
    for (skill, scale) in [(1, false), (2, true)] {
        let mut b = field(1, skill);
        let e = enemy(&b);
        let from = burst(&mut b, e);
        advance(&mut b, 40);
        cast(&mut b);
        let mut left = 60;
        while !b.actors()[0].active {
            advance(&mut b, 1);
            left -= 1;
            assert!(left > 0);
        }
        let on = b.tick - from;
        advance(&mut b, 45);
        b.end_skill(0);
        let off = b.tick - from;
        advance(&mut b, 45);
        let hits: Vec<_> = b.content().get::<Pulses>().unwrap().0.iter().map(|p| (p.0 - from, p.2)).collect();
        for start in [on, off] {
            let first = hits.iter().position(|p| p.0.abs_diff(start) <= 1).unwrap();
            assert_eq!(hits[first + 1].0, hits[first].0 + 30, "{hits:?}");
            let raised = scale && start == on;
            assert_eq!(hits[first].1 > hits[0].1 * 1.5, raised, "{hits:?}");
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cello_song_has_a_short_first_interval() {
    let mut b = scenario("char_245_cello", 1, 1, None, 25, |_| {});
    let e = enemy(&b);
    assert_eq!(b.actors()[e].element_gauge("apoptosis"), 0.);
    advance(&mut b, 4);
    let first = b.actors()[e].element_gauge("apoptosis");
    assert!(first > 0.);
    advance(&mut b, 25);
    assert_eq!(b.actors()[e].element_gauge("apoptosis"), first);
    advance(&mut b, 5);
    assert!(b.actors()[e].element_gauge("apoptosis") > first);
}
