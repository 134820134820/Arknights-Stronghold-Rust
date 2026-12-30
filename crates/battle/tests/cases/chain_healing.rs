use crate::healing_field::{Heals, build, heals, spec, step, unit};
use crate::support;
use serde_json::json;
use simcore::pack::Pack;
use simcore_engine::engine::{Battle};
use simcore_model::combat::DamageType;

/// Bring unit `j` down to `ratio` of its maximum HP with sourceless true damage.
fn wound(b: &mut Battle, j: usize, ratio: f64) {
    let a = &b.actors()[j];
    let loss = a.hp() - a.max_hp() * ratio;
    if loss > 0. {
        b.deal_damage(j, crate::support::ordinary_damage(None, DamageType::True, loss));
    }
}

/// Record every heal unit 0 (Turdus) gives: (time, target, amount before the HP cap).
fn record_heals(b: &mut Battle) {
    b.hooks_mut()
        .on_heal
        .observe_all(1000, false, |b, source, target, amount, _| {
            if source == Some(0) {
                let t = b.time();
                b.content_mut()
                    .get_or_default::<Heals>()
                    .0
                    .push((t, target, *amount));
            }
        });
}

/// Golden Turdus (S2) on (10,4) with three plain allies: A in front of her, B and C behind her,
/// so that the chain runs A -> Turdus -> B (her free jump) -> C.
fn turdus_chain(pack: &Pack) -> Battle {
    let spec = spec(json!([
        unit(1, "chess_char_3_03_b", 10, 4, 1),
        unit(2, "chess_char_5_25_a", 10, 5, 0),
        unit(3, "chess_char_2_20_b", 9, 3, 0),
        unit(4, "chess_char_3_25_b", 9, 2, 0),
    ]));
    let mut b = build(pack, &spec);
    step(&mut b);
    b
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn turdus_jumps_from_the_last_patient_and_never_revisits_a_link() {
    let mut b = turdus_chain(support::pack());
    // B is the most injured, but outside A's 3x3. It becomes reachable only via Turdus.
    for (j, ratio) in [(1, 0.1), (0, 0.2), (2, 0.05), (3, 0.4)] {
        wound(&mut b, j, ratio);
    }
    assert_eq!(b.next_heal(0, 1, &[1]), Some(0));
    assert_eq!(b.next_heal(0, 0, &[1, 0]), Some(2));
    assert_eq!(b.next_heal(0, 2, &[1, 0, 2]), Some(3));
    assert_eq!(b.next_heal(0, 3, &[1, 0, 2, 3]), None);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn turdus_compares_ratios_then_creation_time_then_uid() {
    for staggered in [false, true] {
        let mut spec = spec(json!([
            unit(1, "chess_char_3_03_b", 10, 4, 1),
            unit(2, "chess_char_5_25_a", 10, 5, 0),
            unit(3, "chess_char_2_20_b", 9, 5, 0),
        ]));
        if staggered {
            spec["flags"]["leadIn"] = json!(3.9);
        }
        let mut b = build(support::pack(), &spec);
        // Everyone is down and past the entrance.
        for _ in 0..60 {
            step(&mut b);
        }
        // Both neighbours of A would share a normal heal bucket.
        wound(&mut b, 0, 0.8501);
        wound(&mut b, 2, 0.8502);
        assert_eq!(b.next_heal(0, 1, &[1]), Some(0));
        b.actor_mut(0).set_full();
        b.actor_mut(2).set_full();
        let (a, c) = (&b.actors()[0], &b.actors()[2]);
        assert_eq!(a.deployed_at() != c.deployed_at(), staggered);
        let first = if a.deployment() < c.deployment() {
            0
        } else {
            2
        };
        let preferred = if staggered { 2 - first } else { first };
        assert_eq!(b.next_heal(0, 1, &[1]), Some(preferred));
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn turdus_picks_the_whole_chain_before_the_first_heal() {
    let mut b = turdus_chain(support::pack());
    for (j, ratio) in [(1, 0.1), (0, 0.2), (2, 0.3), (3, 0.4)] {
        wound(&mut b, j, ratio);
    }
    // Move B into A’s range and wound her as the first heal resolves.
    b.hooks_mut()
        .on_heal
        .observe_all(500, false, |b, source, target, _, _| {
            if source == Some(0) && target == 1 {
                b.actor_mut(2).set_position((5., 9.));
                b.actor_mut(2).set_current_hp(1.);
            }
        });
    record_heals(&mut b);
    while heals(&b).is_empty() && b.time() < 5. {
        step(&mut b);
    }
    assert_eq!(
        heals(&b).iter().map(|h| h.1).collect::<Vec<_>>(),
        [1, 0, 2, 3]
    );
}

// One heal scale runs down the chain, starting at 1. Each later link multiplies it by 0.85 (golden),
// except the free jump after Turdus herself; her own link also multiplies it by 1.25. The scale is
// never reset, so her 1.25 stays for the rest: 1, 0.85*1.25, 0.85*1.25, 0.85^2*1.25.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn turdus_chain_keeps_her_own_scale_for_the_later_links() {
    let pack = support::pack();
    let mut b = turdus_chain(pack);
    for (j, ratio) in [(1, 0.1), (0, 0.2), (2, 0.3), (3, 0.4)] {
        wound(&mut b, j, ratio);
    }
    record_heals(&mut b);
    while heals(&b).is_empty() && b.time() < 5. {
        step(&mut b);
    }
    let hits = heals(&b);
    assert_eq!(
        hits.iter().map(|h| h.1).collect::<Vec<_>>(),
        [1, 0, 2, 3],
        "{hits:?}"
    );
    assert!(hits.iter().all(|h| h.0 == hits[0].0), "one frame: {hits:?}");
    let first = hits[0].2;
    for (k, want) in [(1, 0.85 * 1.25), (2, 0.85 * 1.25), (3, 0.85 * 0.85 * 1.25)] {
        assert!(
            (hits[k].2 / first - want).abs() < 1e-9,
            "link {k}: {} / {first}",
            hits[k].2
        );
    }
}

#[derive(Debug, Default)]
struct Casts(Vec<(f64, f64)>);

/// Record unit 0's skill spells as (time, ATK at the spell).
/// For Turdus's S2 this is when the healing chain launches and the heal over time starts.
fn record_casts(b: &mut Battle) {
    b.hooks_mut().on_skill_spell.on(1000, false, |b, unit, _| {
        if unit == 0 {
            let cast = (b.time(), b.actors()[0].attack());
            b.content_mut().get_or_default::<Casts>().0.push(cast);
        }
    });
}

fn casts(b: &Battle) -> Vec<(f64, f64)> {
    b.content().get::<Casts>().map_or(vec![], |c| c.0.clone())
}

/// When the S2 chain spelled at CAST lands: its first heal of 0.6 ATK or more (the pulses are 0.26 ATK).
fn chain_landing(b: &Battle, cast: f64, atk: f64) -> f64 {
    heals(b)
        .into_iter()
        .find(|&(t, _, amount)| t >= cast - 1e-9 && amount >= 0.6 * atk)
        .expect("the S2 chain never landed")
        .0
}

/// Keep ally A (unit 1) hurt until Turdus casts S2 (it needs a hurt ally in range).
fn run_to_s2(b: &mut Battle) -> (f64, f64) {
    while casts(b).is_empty() {
        assert!(b.time() < 20., "S2 never cast");
        if b.actors()[1].hp() > 0.5 * b.actors()[1].max_hp() {
            wound(b, 1, 0.1);
        }
        step(b);
    }
    casts(b)[0]
}

// The S2 heal over time fixes its ATK when the buff is applied: every pulse heals 0.26 x that ATK,
// whatever her ATK is later.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn turdus_s2_heal_over_time_keeps_the_attack_it_was_applied_with() {
    let pack = support::pack();
    let mut b = turdus_chain(pack);
    wound(&mut b, 1, 0.1);
    record_heals(&mut b);
    record_casts(&mut b);
    let (cast, atk) = run_to_s2(&mut b);
    while b.time() < cast + 1.5 {
        step(&mut b);
    }
    let land = chain_landing(&b, cast, atk);
    b.actor_mut(0).put(simcore_engine::engine::Buff::new(
        "test:atk",
        json!({"atkPct": 1.0}),
    ));
    while b.time() < cast + 6.5 {
        step(&mut b);
    }
    assert!(
        b.actors()[0].attack() > 1.9 * atk,
        "ATK {} after the buff, {atk} at the cast",
        b.actors()[0].attack()
    );
    // The pulses land on whole seconds after the chain lands; the chain's own links are 0.72 ATK or more.
    let pulses: Vec<_> = heals(&b)
        .into_iter()
        .filter(|&(t, _, amount)| {
            let k = (t - land).round();
            k >= 1. && (t - land - k).abs() < 0.02 && amount < 0.6 * atk
        })
        .collect();
    assert!(pulses.len() >= 4 * 5, "{pulses:?}");
    assert!(
        pulses.iter().any(|p| p.0 > cast + 2.),
        "pulses after the ATK change"
    );
    for (t, j, amount) in pulses {
        assert!(
            (amount - 0.26 * atk).abs() < 1e-9,
            "t {t} unit {j}: {amount}, cast ATK {atk}"
        );
    }
}

/// Whether unit 0 is in an attack wind-up.
fn winding_up(b: &Battle) -> bool {
    b.dump()["actors"][0]["swing"] == json!(true)
}

/// Step until unit 0 starts a wind-up, keeping ally A hurt so there is something to heal; the start time.
fn next_windup(b: &mut Battle) -> f64 {
    let mut was = winding_up(b);
    loop {
        assert!(b.time() < 30., "no wind-up");
        if b.actors()[1].hp() > 0.5 * b.actors()[1].max_hp() {
            wound(b, 1, 0.1);
        }
        step(b);
        let now = winding_up(b);
        if now && !was {
            return b.time();
        }
        was = now;
    }
}

// Casting S2 interrupts a normal attack in its wind-up without resetting the attack cooldown, which
// keeps running from the interrupted attack.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn turdus_s2_cuts_an_attack_in_wind_up_and_keeps_its_cooldown() {
    use simcore_engine::engine::{SpGainOptions, SpSource};
    let pack = support::pack();
    let mut b = turdus_chain(pack);
    wound(&mut b, 1, 0.1);
    record_heals(&mut b);
    record_casts(&mut b);
    let first = next_windup(&mut b);
    let second = next_windup(&mut b);
    let interval = second - first;
    assert!((interval - 2.85).abs() < 0.05, "interval {interval}");
    b.gain_skill_points(0, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    let (cast, atk) = run_to_s2(&mut b);
    // `cast` is when the heal is released, 0.6 s after the skill start that cut the wind-up.
    assert!(
        cast < second + 0.8,
        "spell at {cast}, wind-up from {second}"
    );
    assert!(!winding_up(&b), "the wind-up survived the cast");
    let third = next_windup(&mut b);
    let land = chain_landing(&b, cast, atk);
    // Nothing but the heal-over-time between the chain and the next wind-up: the attack never struck.
    let between: Vec<_> = heals(&b)
        .into_iter()
        .filter(|&(t, _, amount)| t > land + 1e-9 && t < third && amount > 0.5 * atk)
        .collect();
    assert!(between.is_empty(), "{between:?}");
    assert!(
        (third - (second + interval)).abs() < 0.07,
        "next wind-up {third}, cast {second} + {interval}"
    );
}

// The S2 projectile flies at 10 tiles a second and the whole chain resolves in the frame it reaches
// the first target. Ally A is one tile away: 3 frames after the spell.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn turdus_s2_chain_lands_when_its_projectile_reaches_the_first_target() {
    let pack = support::pack();
    let mut b = turdus_chain(pack);
    wound(&mut b, 1, 0.1);
    record_heals(&mut b);
    record_casts(&mut b);
    b.gain_skill_points(
        0,
        100.,
        simcore_engine::engine::SpSource::Init,
        simcore_engine::engine::SpGainOptions::IGNORE_LOCK,
    );
    let (cast, atk) = run_to_s2(&mut b);
    assert!(
        heals(&b).iter().all(|h| h.0 < cast - 1e-9),
        "a heal on the spell frame"
    );
    while b.time() < cast + 0.5 {
        step(&mut b);
    }
    let land = chain_landing(&b, cast, atk);
    assert!(
        (land - cast - 4. / 30.).abs() < 1e-6,
        "spell {cast}, landing {land}"
    );
    let links: Vec<_> = heals(&b)
        .into_iter()
        .filter(|h| (h.0 - land).abs() < 1e-9)
        .map(|h| h.1)
        .collect();
    assert_eq!(links, [1, 0, 2, 3], "one frame");
}

// While a skill is live its heals travel the way that skill's attack does: 波登可 S1 heals with a
// projectile (5 tiles a second) although her default attack deals damage; 纯烬艾雅法拉 S3 heals several
// allies at once with no flight; 风絮 S1 heals at once; 淬羽赫默 heals with 8-tile-a-second projectiles in
// every skill.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skill_heals_travel_as_the_attack_of_the_skill_mode() {
    use simcore_model::heal_flight::HealFlight::{Instant, Projectile};
    let pack = support::pack();
    for (chess, skill, flight) in [
        ("chess_char_2_13_a", 0, Some(Projectile(5.))),
        ("chess_char_5_01_a", 2, Some(Instant)),
        ("chess_char_3_06_a", 0, Some(Instant)),
        ("chess_char_4_20_a", 0, Some(Projectile(8.))),
        ("chess_char_4_20_a", 2, Some(Projectile(8.))),
    ] {
        let b = build(pack, &spec(json!([unit(1, chess, 10, 4, skill)])));
        let k = b.actors()[0].skill_definition().unwrap();
        assert_eq!(k.heal_flight, flight, "{chess} {}", k.id);
    }
}
