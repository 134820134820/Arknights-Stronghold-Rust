use crate::support;
use crate::trait_field::{build, cast_when_able, spec, unit};
use serde_json::json;

#[derive(Debug, Default)]
struct TurdusHeals {
    heals: Vec<u32>,
    attacks: Vec<u32>,
    casts: Vec<u32>,
}

/// 乌啾 (unit 0) on S2 next to a 摆渡人 (unit 1) kept at 20 % HP; she casts S2 at each second of CASTS. Returns the
/// frames of her heals on the 摆渡人 outside her attack heals (the pulses), and the frame each cast's heal landed.
fn turdus_recovery(casts: &[f64], seconds: f64) -> (Vec<u32>, Vec<u32>) {
    let pack = support::pack();
    let spec = spec(
        json!([
            unit(1, "chess_char_3_03_a", 10, 3, 1),
            unit(2, "chess_char_1_10_a", 10, 4, 0),
        ]),
        json!({}),
    );
    let mut b = build(pack, &spec);
    b.hooks_mut()
        .on_heal
        .on(1000, false, |b, source, j, _, opts| {
            if source == Some(0) && j == 1 && !opts.regen {
                let f = frame(b.time());
                b.content_mut()
                    .get_or_default::<TurdusHeals>()
                    .heals
                    .push(f);
            }
        });
    b.hooks_mut()
        .on_attack_heal
        .on(1000, false, |b, i, j, _, _, _| {
            if i == 0 && j == 1 {
                let f = frame(b.time());
                b.content_mut()
                    .get_or_default::<TurdusHeals>()
                    .attacks
                    .push(f);
            }
        });
    b.hooks_mut().on_skill_open.on(1000, false, |b, i, _| {
        if i == 0 {
            let f = frame(b.time());
            b.content_mut()
                .get_or_default::<TurdusHeals>()
                .casts
                .push(f);
        }
    });
    let mut next = 0;
    while b.time() < seconds {
        if next < casts.len() && b.time() >= casts[next] {
            cast_when_able(&mut b, 0);
            next += 1;
        }
        let max = b.actors()[1].max_hp();
        b.actor_mut(1).set_current_hp(max * 0.2);
        support::step(&mut b).unwrap();
    }
    let h = b.content().get::<TurdusHeals>().unwrap();
    // each attack heal on the 摆渡人 is one of the heals in its frame
    let mut pulses = h.heals.clone();
    for f in &h.attacks {
        if let Some(k) = pulses.iter().position(|p| p == f) {
            pulses.remove(k);
        }
    }
    let lands = h
        .casts
        .iter()
        .map(|&c| *h.attacks.iter().find(|&&f| f >= c).unwrap())
        .collect();
    (pulses, lands)
}

fn frame(time: f64) -> u32 {
    (time * 30.).round() as u32
}

/// The distinct phases (frame within the second) of the pulses.
fn phases(pulses: &[u32]) -> Vec<u32> {
    let mut out: Vec<u32> = pulses.iter().map(|f| f % 30).collect();
    out.sort_unstable();
    out.dedup();
    out
}

// A recast of S2 refreshes the running heal over time instead of adding a second one: one pulse a
// second on the first cast's phase, lasting a full duration after the recast.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn turdus_recast_refreshes_the_heal_over_time_instead_of_stacking() {
    let (single, lands) = turdus_recovery(&[0.5], 24.);
    let span = single.last().unwrap() - lands[0];
    let (pulses, lands) = turdus_recovery(&[0.5, 5.], 24.);
    assert_eq!(lands.len(), 2, "{lands:?}");
    assert_ne!(lands[0] % 30, lands[1] % 30, "{lands:?}");
    assert_eq!(phases(&pulses), [lands[0] % 30], "{pulses:?} {lands:?}");
    assert!(
        pulses.windows(2).all(|w| w[1] - w[0] == 30),
        "{pulses:?} {lands:?}"
    );
    let last = *pulses.last().unwrap();
    assert!(
        last > lands[1] + span - 30 && last <= lands[1] + span,
        "{pulses:?} {lands:?} {span}"
    );
}

// Control: one cast pulses once a second on its own phase for 10 s and then stops.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn turdus_heal_over_time_pulses_each_second_for_its_duration() {
    let (pulses, lands) = turdus_recovery(&[0.5], 20.);
    assert_eq!(lands.len(), 1, "{lands:?}");
    assert_eq!(pulses.len(), 10, "{pulses:?} {lands:?}");
    assert_eq!(pulses[0], lands[0] + 30, "{pulses:?} {lands:?}");
    assert!(
        pulses.windows(2).all(|w| w[1] - w[0] == 30),
        "{pulses:?} {lands:?}"
    );
}

// A refresh keeps the larger of the new duration and the time left, and the buff ends when its time
// runs out, not at its last pulse. After an off-phase refresh it outlives its last pulse by part of a
// second; a third cast landing in that gap still refreshes the same heal, which keeps its phase.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn turdus_cast_after_the_last_pulse_but_before_expiry_still_refreshes() {
    let (single, lands) = turdus_recovery(&[0.5], 24.);
    let span = single.last().unwrap() - lands[0];
    let (pulses, lands) = turdus_recovery(&[0.5, 5., 14.8], 32.);
    assert_eq!(lands.len(), 3, "{lands:?}");
    let expiry = lands[1] + span;
    let before: Vec<u32> = pulses.iter().copied().filter(|&f| f < lands[2]).collect();
    assert!(
        lands[2] > *before.last().unwrap() && lands[2] <= expiry,
        "{pulses:?} {lands:?} {span}"
    );
    assert_ne!(lands[2] % 30, lands[0] % 30, "{lands:?}");
    assert_eq!(phases(&pulses), [lands[0] % 30], "{pulses:?} {lands:?}");
    let last = *pulses.last().unwrap();
    assert!(
        last > lands[2] + span - 30 && last <= lands[2] + span,
        "{pulses:?} {lands:?} {span}"
    );
}

// Control: a cast after the buff has run out starts a new train on its own phase.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn turdus_cast_after_expiry_starts_a_new_heal_over_time() {
    let (pulses, lands) = turdus_recovery(&[0.5, 16.], 32.);
    assert_eq!(lands.len(), 2, "{lands:?}");
    assert!(lands[1] > lands[0] + 300, "{lands:?}");
    let later: Vec<u32> = pulses.iter().copied().filter(|&f| f > lands[1]).collect();
    assert_eq!(phases(&later), [lands[1] % 30], "{pulses:?} {lands:?}");
    assert_eq!(later[0], lands[1] + 30, "{pulses:?} {lands:?}");
}
