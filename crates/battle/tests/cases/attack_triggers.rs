use crate::support;
use crate::trait_field::{build, record_tag, slime_speed, spec, tagged, unit, wait_enemies};
use serde_json::json;
use simcore_model::combat::DamageType;

// The talent deals damage only when a palsy layer interrupts an attack.
// Gaining palsy alone deals nothing.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn christ_feast_settles_when_palsy_interrupts_an_attack() {
    christ_feast(false);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hammer_never_rolls_on_christ_feast() {
    christ_feast(true);
}

fn christ_feast(hammer: bool) {
    let pack = support::pack();
    let mut spec = spec(
        // The slime stops at the fixture's crate on (10,9) and attacks it.
        json!([unit(1, "chess_char_2_09_a", 10, 7, 0)]),
        json!({}),
    );
    spec["routes"][0]["start"] = json!([10, 9]);
    spec["spawns"][0]["count"] = json!(1);
    slime_speed(&mut spec, 1.0, 1.);
    if hammer {
        spec["players"][0]["units"][0]["items"] = json!(["chess_item_5_07_e_a"]);
    }
    let mut b = build(pack, &spec);
    #[derive(Debug)]
    struct Draw(serde_json::Value);
    if hammer {
        b.actor_mut(0).set_no_attack(true);
        b.hooks_mut().on_damage_output.from_unit(0, 100, false, |b, _, _, d, _| {
            if d.tags.contains(&"christ:feast") {
                let seed = b.dump()["rng"].clone();
                assert!(!seed.is_null());
                b.content_mut().insert(Draw(seed));
            }
        });
        b.hooks_mut().on_damage_output.from_unit(0, -100, false, |b, _, _, d, _| {
            if d.tags.contains(&"christ:feast") {
                assert_eq!(b.content().get::<Draw>().unwrap().0, b.dump()["rng"]);
            }
        });
    }
    record_tag(&mut b, "christ:feast");
    let e = wait_enemies(&mut b, 1)[0];
    for _ in 0..400 {
        if b.actors()[e].blocker.is_some() {
            break;
        }
        support::step(&mut b).unwrap();
    }
    assert!(b.actors()[e].blocker.is_some(), "slime never got blocked");
    assert!(
        b.current_range_targets(0, true, false, None, 0)
            .contains(&e)
    );
    assert!(b.status(0, e, simcore_model::combat::Status::Palsy, 30.));
    support::step(&mut b).unwrap();
    assert!(
        tagged(&b).is_empty(),
        "palsy application alone dealt feast damage"
    );
    let start = b.time();
    while b.time() < start + 10. && b.actors()[e].buffs().iter().any(|x| x.key == "palsy") {
        support::step(&mut b).unwrap();
    }
    assert!(
        !b.actors()[e].buffs().iter().any(|x| x.key == "palsy"),
        "palsy never triggered"
    );
    assert_eq!(tagged(&b).len(), 1, "one interrupt, one feast");
    assert!(!hammer || b.content().get::<Draw>().is_some());
}

// Her additional damage (from items and bonds) never adds a hunt stack.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn vulpis_hunt_ignores_her_addition_damage() {
    use simcore_engine::engine::AttackType;
    let pack = support::pack();
    let mut spec = spec(json!([unit(1, "chess_char_3_13_a", 10, 3, 0)]), json!({}));
    spec["spawns"][0]["count"] = json!(1);
    let mut b = build(pack, &spec);
    let e = wait_enemies(&mut b, 1)[0];
    record_tag(&mut b, "vulpisHunt");
    b.deal_damage(e, crate::support::ordinary_damage(Some(0), DamageType::Phys, 10.));
    assert_eq!(tagged(&b).len(), 1, "a plain hit inside the window hunts");
    let mut rider = crate::support::ordinary_damage(Some(0), DamageType::Arts, 10.);
    rider.attack_type = AttackType::Addition;
    b.deal_damage(e, rider);
    assert_eq!(tagged(&b).len(), 1, "an ADDITION hit does not hunt");
    b.deal_damage(e, crate::support::ordinary_damage(Some(0), DamageType::Phys, 10.));
    assert_eq!(tagged(&b).len(), 2);
}

fn waiting_attacker() -> simcore_engine::engine::Battle {
    let mut spec = spec(json!([unit(1, "chess_char_1_10_a", 10, 5, 0)]), json!({}));
    spec["routes"][0]["start"] = json!([10, 12]);
    spec["spawns"][0]["count"] = json!(1);
    let mut b = build(support::pack(), &spec);
    b.audit(false);
    b
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn waiting_attack_starts_as_soon_as_an_enemy_enters_range() {
    let mut b = waiting_attacker();
    let enemy = wait_enemies(&mut b, 1)[0];
    crate::trait_field::advance(&mut b, 1.);
    assert_eq!(b.had_attack_target(0), Some(false));
    b.reposition_enemy(enemy, (6., 10.));
    support::step(&mut b).unwrap();
    assert_eq!(b.had_attack_target(0), Some(true));
    assert!(b.actors()[0].attack_cooldown() > 0.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn waiting_healer_responds_to_hp_and_element_injury() {
    for element in [false, true] {
        let spec = spec(
            json!([
                unit(1, "chess_char_1_15_a", 10, 5, 0),
                unit(2, "chess_char_1_10_a", 10, 6, 0)
            ]),
            json!({}),
        );
        let mut b = build(support::pack(), &spec);
        b.audit(false);
        crate::trait_field::advance(&mut b, 1.);
        assert_eq!(b.had_attack_target(0), Some(false));
        if element {
            let mut hit = crate::support::ordinary_damage(None, DamageType::Element, 300.);
            hit.element = Some("neural");
            b.deal_damage(1, hit);
        } else {
            let hp = b.actors()[1].max_hp();
            b.actor_mut(1).set_current_hp(hp * 0.5);
        }
        support::step(&mut b).unwrap();
        assert_eq!(b.had_attack_target(0), Some(true));
        assert!(b.actors()[0].attack_cooldown() > 0.);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn waiting_attack_still_runs_a_new_ready_action_without_targets() {
    let mut spec = spec(json!([unit(1, "chess_char_1_10_a", 10, 5, 0)]), json!({}));
    spec["routes"][0]["start"] = json!([10, 12]);
    let mut b = build(support::pack(), &spec);
    b.audit(false);
    crate::trait_field::advance(&mut b, 1.);
    assert_eq!(b.had_attack_target(0), Some(false));
    b.set_attack_action(0, |b, i| {
        b.actor_mut(i).start_attack_interval();
        false
    });
    support::step(&mut b).unwrap();
    assert!(b.actors()[0].attack_cooldown() > 0.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skill_tick_routes_keep_owner_order_and_snapshot() {
    #[derive(Debug, Default)]
    struct Calls(Vec<usize>);
    let spec = spec(
        json!([
            unit(1, "chess_char_1_15_a", 10, 5, 0),
            unit(2, "chess_char_1_15_a", 10, 6, 0)
        ]),
        json!({}),
    );
    let mut b = build(support::pack(), &spec);
    crate::trait_field::advance(&mut b, 1.);
    b.actor_mut(0).resume_skill_without_events();
    b.actor_mut(0).set_skill_time_left(None);
    let tick = &mut b.hooks_mut().on_skill_tick;
    tick.for_unit(1, |_, _, _| panic!("another unit's skill tick"));
    let first = tick.for_unit(0, |b, i, _| {
        assert_eq!(b.hook_owner(), Some(i));
        b.content_mut().get_or_default::<Calls>().0.push(1);
        b.hooks_mut().on_skill_tick.for_unit(i, |b, _, _| {
            b.content_mut().get_or_default::<Calls>().0.push(3);
        });
    });
    tick.for_unit(0, |b, _, _| {
        b.content_mut().get_or_default::<Calls>().0.push(2);
    });
    support::step(&mut b).unwrap();
    assert_eq!(b.content().get::<Calls>().unwrap().0, [1, 2]);
    first.remove();
    support::step(&mut b).unwrap();
    assert_eq!(b.content().get::<Calls>().unwrap().0, [1, 2, 2, 3]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn waiting_attack_sees_extra_range_without_enemy_motion() {
    let mut b = waiting_attacker();
    let enemy = wait_enemies(&mut b, 1)[0];
    crate::trait_field::advance(&mut b, 1.);
    assert_eq!(b.had_attack_target(0), Some(false));
    let before = b.revision();
    b.set_reached_targets(0, vec![enemy]);
    assert!(!b.unmoved(Some(before), b.revision()));
    support::step(&mut b).unwrap();
    assert!(b.actors()[0].attack_cooldown() > 0.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_disabled_attack_rechecks_eligibility_without_a_position_change() {
    let mut b = waiting_attacker();
    b.actor_mut(0).set_no_attack(true);
    let enemy = wait_enemies(&mut b, 1)[0];
    b.reposition_enemy(enemy, (6., 10.));
    crate::trait_field::advance(&mut b, 1.);
    assert_eq!(b.actors()[0].attack_cooldown(), 0.);
    b.actor_mut(0).set_no_attack(false);
    support::step(&mut b).unwrap();
    assert!(b.actors()[0].attack_cooldown() > 0.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn waiting_attack_counts_a_new_cooldown_even_when_its_range_stays_empty() {
    let mut b = waiting_attacker();
    wait_enemies(&mut b, 1);
    crate::trait_field::advance(&mut b, 1.);
    assert_eq!(b.had_attack_target(0), Some(false));
    let dt = b.dt();
    b.actor_mut(0).set_attack_timing(3. * dt, None);
    for left in [2., 1., 0.] {
        support::step(&mut b).unwrap();
        assert!((b.actors()[0].attack_cooldown() - left * dt).abs() < 1e-9);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_skill_state_change_invalidates_an_empty_target_wait() {
    let mut b = waiting_attacker();
    wait_enemies(&mut b, 1);
    crate::trait_field::advance(&mut b, 1.);
    assert_eq!(b.had_attack_target(0), Some(false));
    let before = b.revision();
    b.actor_mut(0).resume_skill_without_events();
    assert!(!b.unmoved(Some(before), b.revision()));
}
