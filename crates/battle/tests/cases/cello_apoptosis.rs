//! 塑心's third module: periodic damage on an enemy in an apoptosis burst.
use crate::operator_field::{advance, enemy, scenario};
use serde_json::json;
use simcore_engine::engine::{Battle, DamageEvent};
use simcore_model::combat::DamageType;

#[derive(Default, Debug)]
struct Pulses(Vec<(u32, usize)>);

fn field(count: usize) -> Battle {
    let mut b = scenario("char_245_cello", 1, 2, Some("uniequip_003_cello"), 20, |spec| {
        if count == 2 {
            let mut unit = spec["players"][0]["units"][0].clone();
            unit["uid"] = json!(2);
            unit["col"] = json!(5);
            unit["chessId"] = json!("chess_char_6_diy2_b");
            spec["players"][0]["units"].as_array_mut().unwrap().push(unit);
        }
    });
    b.hooks_mut().on_damage_applied.on(0, false, |b, j, hit, _, _| {
        if hit.tags.contains(&"elementDmg") {
            let tick = b.tick;
            b.content_mut().get_or_default::<Pulses>().0.push((tick, j));
        }
    });
    b
}

fn burst(b: &mut Battle, e: usize) -> u32 {
    let mut gauge = DamageEvent::new(Some(0), DamageType::Element, 5000.);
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
    let mut b = field(1);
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
    let mut b = field(2);
    let e = enemy(&b);
    let from = burst(&mut b, e);
    advance(&mut b, 70);
    let p = pulses(&b, e, from);
    assert_eq!(p.len(), 3, "{p:?}");
}
