use crate::support;
use crate::trait_field::{
    advance, build, cast, cast_when_able, slime_speed, spec, unit, wait_enemies,
};
use serde_json::json;
use simcore_engine::engine::{Battle};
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

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn recovery_ticks_in_whole_points_and_keeps_elapsed_time_at_full_health() {
    use simcore_engine::engine::Buff;
    let mut b = crate::operator_field::field("chess_char_1_10_a", 0, 1);
    let e = crate::operator_field::enemy(&b);
    let dt = b.dt();
    let rate = |period: f64| Buff::new("test:rate", json!({"hpRegen": 1. / (period * dt)}));
    b.actor_mut(e).put(rate(5.5));
    crate::operator_field::advance(&mut b, 2);
    let low = b.actors()[e].max_hp() - 100.;
    b.actor_mut(e).set_current_hp(low);
    b.actor_mut(e).put(rate(2.5));
    b.hooks_mut().on_hp_delta.observe_all(0, false, |b, j, delta| {
        if b.actors()[j].is_enemy() && *delta > 0. {
            assert_eq!(*delta, 1.);
        }
    });
    for points in [1., 1., 2., 2., 2., 3.] {
        crate::operator_field::advance(&mut b, 1);
        assert_eq!(b.actors()[e].hp(), low + points);
    }
    b.actor_mut(e).put(rate(0.4));
    crate::operator_field::advance(&mut b, 1);
    assert_eq!(b.actors()[e].hp(), low + 6.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn recovery_spends_full_health_periods_and_credits_only_missing_hp() {
    use simcore_engine::engine::Buff;
    let mut b = crate::operator_field::field("chess_char_1_10_a", 0, 1);
    let full = b.actors()[0].max_hp();
    let rate = 2.5 / b.dt();
    b.actor_mut(0)
        .put(Buff::new("test:rate", json!({"hpRegen": rate})));
    support::step(&mut b).unwrap();
    b.actor_mut(0).set_current_hp(full - 10.);
    support::step(&mut b).unwrap();
    assert_eq!(b.actors()[0].hp(), full - 7.);
    b.actor_mut(0).set_current_hp(full - 1.25);
    support::step(&mut b).unwrap();
    assert_eq!(b.actors()[0].hp(), full);
    b.force_end("test");
    assert_eq!(
        b.result.as_ref().unwrap()["perPlayer"]["ai_0"]["healingDone"],
        4.25
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn recovery_observers_see_each_point_and_can_stop_the_clock_mid_frame() {
    use simcore_engine::engine::Buff;
    #[derive(Default, Debug)]
    struct Points(usize);

    let mut b = crate::operator_field::field("chess_char_1_10_a", 0, 1);
    let rate = 10. / b.dt();
    b.actor_mut(0)
        .put(Buff::new("test:rate", json!({"hpRegen": rate})));
    b.hooks_mut()
        .on_heal
        .modifier(0, 100, |b, _, _, amount, _| {
            assert_eq!(b.hook_owner(), Some(0));
            *amount *= 3.;
        });
    b.hooks_mut()
        .on_heal
        .observe_all(0, false, |b, source, target, amount, opts| {
            if opts.regen && target == 0 {
                assert_eq!(source, Some(0));
                assert_eq!(*amount, 3.);
                let points = b.content_mut().get_or_default::<Points>();
                points.0 += 1;
                if points.0 == 2 {
                    b.actor_mut(0).remove("test:rate");
                }
            }
        });
    support::step(&mut b).unwrap();
    assert_eq!(b.content().get::<Points>().unwrap().0, 2);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn passive_recovery_pays_ego_debt_before_restoring_hp() {
    use simcore_engine::engine::Buff;
    let mut b = crate::operator_field::field("char_1044_hsgma2", 1, 1);
    let full = b.actors()[0].max_hp();
    b.apply_skipped_loss(0, full + 3., None, &[]);
    assert_eq!(b.actors()[0].hp(), 1.);
    let rate = 2. / b.dt();
    b.actor_mut(0)
        .put(Buff::new("test:rate", json!({"hpRegen": rate})));
    support::step(&mut b).unwrap();
    assert_eq!(b.actors()[0].hp(), 1.);
    support::step(&mut b).unwrap();
    assert_eq!(b.actors()[0].hp(), 2.);
}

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
        b.deal_damage(1, crate::support::ordinary_damage(Some(e), DamageType::Phys, amount));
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
