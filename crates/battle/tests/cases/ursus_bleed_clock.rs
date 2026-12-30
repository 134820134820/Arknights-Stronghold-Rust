use crate::healing_field::{build, spec, step, unit};
use crate::support;
use serde_json::json;
use simcore_engine::engine::{Battle};
use simcore_model::combat::DamageType;

// The 乌萨斯 bleed pulses 10 times, once a second, the first one second after the hit. Each bleed runs on
// its own, so a second one runs beside the first. It ends once its source is dead.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ursus_bleed_pulses_from_one_second_on_its_own_clock_until_the_source_dies() {
    let pack = support::pack();
    let mut spec = spec(json!([unit(1, "chess_char_5_25_a", 10, 5, 0)]));
    // a second slime keeps the battle going once the source dies
    spec["spawns"][0]["count"] = json!(2);
    let mut b = build(pack, &spec);
    while !b.actors().iter().any(|a| a.alive && a.is_enemy()) {
        step(&mut b);
    }
    let e = b
        .actors()
        .iter()
        .position(|a| a.alive && a.is_enemy())
        .unwrap();
    // A skipped modifier has no on_damage_taken event. Read each frame's
    // increase in actual damage taken, independently of regeneration.
    let mut pulses = Vec::new();
    let mut last = b.dump()["actors"][0]["stats"]["taken"].as_f64().unwrap();
    let mut sample = |b: &mut Battle, pulses: &mut Vec<(f64, f64)>| {
        let time = b.time();
        step(b);
        let now = b.dump()["actors"][0]["stats"]["taken"].as_f64().unwrap();
        let amount = now - last;
        last = now;
        if amount > 0. {
            pulses.push((time, amount));
        }
    };
    let at = |pulses: &[(f64, f64)], amount: f64| -> Vec<f64> {
        pulses
            .iter()
            .filter(|p| (p.1 - amount).abs() < 1e-6)
            .map(|p| p.0)
            .collect()
    };
    let t0 = b.time();
    b.schedule_deferred_bleed(e, 0, 1.);
    while b.time() < t0 + 0.5 - 1e-9 {
        sample(&mut b, &mut pulses);
    }
    assert!(pulses.is_empty(), "pulsed on the hit: {:?}", pulses);
    let t1 = b.time();
    b.schedule_deferred_bleed(e, 0, 2.);
    while b.time() < t0 + 12. {
        sample(&mut b, &mut pulses);
    }
    for (start, amount) in [(t0, 1.), (t1, 2.)] {
        let times = at(&pulses, amount);
        assert_eq!(times.len(), 10, "{amount}: {times:?}");
        for (k, t) in times.iter().enumerate() {
            assert!(
                (t - start - (k + 1) as f64).abs() < 0.04,
                "{amount} pulse {k} at {t}, hit at {start}"
            );
        }
    }
    // A dead source ends its bleed at the next pulse.
    let t2 = b.time();
    b.schedule_deferred_bleed(e, 0, 3.);
    while b.time() < t2 + 2.5 {
        sample(&mut b, &mut pulses);
    }
    assert_eq!(at(&pulses, 3.).len(), 2);
    b.deal_damage(e, crate::support::ordinary_damage(None, DamageType::True, 2.0e9));
    assert!(!b.actors()[e].alive);
    while b.time() < t2 + 12. {
        sample(&mut b, &mut pulses);
    }
    assert_eq!(at(&pulses, 3.).len(), 2, "{:?}", at(&pulses, 3.));
}
