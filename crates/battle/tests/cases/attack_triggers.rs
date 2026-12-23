use crate::support;
use crate::trait_field::{build, record_tag, slime_speed, spec, tagged, unit, wait_enemies};
use serde_json::json;
use simcore_engine::engine::DamageEvent;
use simcore_model::combat::DamageType;

// The talent deals damage only when a palsy layer interrupts an attack.
// Gaining palsy alone deals nothing.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn christ_feast_settles_when_palsy_interrupts_an_attack() {
    let pack = support::pack();
    let mut spec = spec(
        // The slime stops at the fixture's crate on (10,9) and attacks it.
        json!([unit(1, "chess_char_2_09_a", 10, 7, 0)]),
        json!({}),
    );
    spec["routes"][0]["start"] = json!([10, 9]);
    spec["spawns"][0]["count"] = json!(1);
    slime_speed(&mut spec, 1.0, 1.);
    let mut b = build(pack, &spec);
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
    b.deal_damage(e, DamageEvent::new(Some(0), DamageType::Phys, 10.));
    assert_eq!(tagged(&b).len(), 1, "a plain hit inside the window hunts");
    let mut rider = DamageEvent::new(Some(0), DamageType::Arts, 10.);
    rider.attack_type = AttackType::Addition;
    b.deal_damage(e, rider);
    assert_eq!(tagged(&b).len(), 1, "an ADDITION hit does not hunt");
    b.deal_damage(e, DamageEvent::new(Some(0), DamageType::Phys, 10.));
    assert_eq!(tagged(&b).len(), 2);
}
