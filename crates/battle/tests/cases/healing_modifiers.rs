use crate::support;
use crate::trait_field::{
    advance, build, cast, cast_when_able, slime_speed, spec, unit, wait_enemies,
};
use serde_json::json;
use simcore_engine::engine::{Battle, DamageEvent};
use simcore_model::combat::DamageType;

/// HP an enemy regains in `seconds` from below its maximum.
fn regen_over(b: &mut Battle, e: usize, seconds: f64) -> f64 {
    let low = b.actors()[e].max_hp() - 1.0e6;
    b.actor_mut(e).set_current_hp(low);
    advance(b, seconds);
    b.actors()[e].current_hp() - low
}

fn wait_blocked(b: &mut Battle, e: usize) {
    for _ in 0..400 {
        if b.actors()[e].blocker.is_some() {
            return;
        }
        support::step(b).unwrap();
    }
    panic!("slime never got blocked");
}

// 荆棘 S2 on enemies: each alchemy unit applies its own instance, which halves heals
// (heal_scale 0.5) and HP recovery, both flat and by max HP (-0.5).
// Two overlapping units multiply: x0.25 on both.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn thorn2_s2_units_each_scale_heals_and_regeneration() {
    use simcore_engine::engine::Attr;
    let pack = support::pack();
    let mut spec = spec(json!([unit(1, "chess_char_6_01_a", 10, 7, 1)]), json!({}));
    spec["routes"][0]["start"] = json!([10, 9]);
    spec["spawns"][0]["count"] = json!(1);
    slime_speed(&mut spec, 1.0, 0.);
    let mut b = build(pack, &spec);
    let e = wait_enemies(&mut b, 1)[0];
    wait_blocked(&mut b, e);
    let rots = |b: &Battle| {
        b.actors()[e]
            .buffs()
            .iter()
            .filter(|x| x.key.starts_with("thorn2:rot:"))
            .count()
    };
    cast(&mut b, 0);
    for _ in 0..30 {
        support::step(&mut b).unwrap();
        if rots(&b) == 1 {
            break;
        }
    }
    assert_eq!(rots(&b), 1);
    assert!((b.actors()[e].mul(Attr::HealingTakenMul) - 0.5).abs() < 1e-9);
    assert!((b.actors()[e].mul(Attr::HpRegenMul) - 0.5).abs() < 1e-9);
    cast_when_able(&mut b, 0);
    for _ in 0..30 {
        support::step(&mut b).unwrap();
        if rots(&b) == 2 {
            break;
        }
    }
    assert_eq!(rots(&b), 2);
    assert!((b.actors()[e].mul(Attr::HealingTakenMul) - 0.25).abs() < 1e-9);
    assert!((b.actors()[e].mul(Attr::HpRegenMul) - 0.25).abs() < 1e-9);
}

// hpRegenMul scales the flat and the by-max-HP regeneration together.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hp_regen_mul_scales_flat_and_ratio_recovery() {
    use simcore_engine::engine::Buff;
    let pack = support::pack();
    let mut spec = spec(json!([]), json!({}));
    spec["spawns"][0]["count"] = json!(1);
    let mut b = build(pack, &spec);
    let e = wait_enemies(&mut b, 1)[0];
    let ratio = 100. / b.actors()[e].max_hp();
    b.actor_mut(e).put(Buff::new(
        "test:regen",
        json!({"hpRegen": 100., "hpRegenRatio": ratio}),
    ));
    let full = regen_over(&mut b, e, 2.);
    assert!((full - 400.).abs() <= 1., "{full}");
    b.actor_mut(e)
        .put(Buff::new("test:scale", json!({"hpRegenMul": 0.5})));
    b.actor_mut(e)
        .put(Buff::new("test:scale2", json!({"hpRegenMul": 0.5})));
    let scaled = regen_over(&mut b, e, 2.);
    assert!((scaled - 100.).abs() <= 1., "{scaled}");
}

// S1 only empowers the next heal; only S2 delays the damage allies take.
// A charged S1 leaves damage untouched.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn rosesa_delays_ally_damage_only_with_s2() {
    let pack = support::pack();
    for (skill, delayed) in [(0, false), (1, true)] {
        let mut spec = spec(
            json!([
                unit(1, "chess_char_2_19_a", 10, 5, skill),
                unit(2, "chess_char_1_10_a", 10, 6, 0),
            ]),
            json!({}),
        );
        spec["spawns"][0]["count"] = json!(1);
        let mut b = build(pack, &spec);
        let e = wait_enemies(&mut b, 1)[0];
        assert!(b.in_current_range(0, 1));
        cast(&mut b, 0);
        advance(&mut b, 0.5);
        assert!(b.actors()[0].active, "skill {skill} not active");
        let before = b.actors()[1].current_hp();
        let amount = 100. + b.actors()[1].defense();
        b.deal_damage(1, DamageEvent::new(Some(e), DamageType::Phys, amount));
        let lost = before - b.actors()[1].current_hp();
        let dot = b.actors()[1].buffs().iter().any(|x| x.key == "rosesa:dot");
        assert_eq!(dot, delayed, "skill {skill}");
        if delayed {
            assert!(lost < 99., "skill {skill}: lost {lost}");
        } else {
            assert!((lost - 100.).abs() < 1e-6, "skill {skill}: lost {lost}");
        }
    }
}
