use crate::support;
use crate::trait_field::{advance, build, cast, cast_when_able, spec, unit};
use serde_json::json;
use simcore_engine::engine::{Battle};
use simcore_model::combat::DamageType;

#[derive(Debug, Default)]
struct Healed(Vec<usize>);

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn chnut_talent_goes_by_the_height_of_the_patients_tile() {
    let healed = |high: bool| {
        let spec = spec(
            json!([unit(1, "chess_char_1_15_a", 10, 5, 0), unit(2, "chess_char_1_10_a", 10, 6, 0)]),
            json!({}),
        );
        let mut b = build(support::pack(), &spec);
        advance(&mut b, 0.5);
        let tile = (0..19)
            .flat_map(|r| (0..19).map(move |c| (r, c)))
            .find(|&t| b.battlefield().inside(t) && b.battlefield().terrain_low(t) != high)
            .unwrap();
        b.actor_mut(1).set_position((f64::from(tile.1), f64::from(tile.0)));
        assert_eq!(b.actors()[1].tile(), tile);
        let mut hit = crate::support::ordinary_damage(None, DamageType::Element, 900.);
        hit.element = Some("neural");
        b.deal_damage(1, hit);
        let hp = b.actors()[1].max_hp();
        b.actor_mut(1).set_current_hp(hp * 0.2);
        let gauge = b.actors()[1].element_gauge("neural");
        b.heal(0, 1, b.actors()[0].attack(), false);
        gauge - b.actors()[1].element_gauge("neural")
    };
    let (low, high) = (healed(false), healed(true));
    // `heal` leaves out the ordinary element heal of her attack: only the talent's surplus shows.
    assert!(low > 0. && high == 0., "{low} {high}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn chnut_s1_heals_the_most_element_injured_then_the_lowest_hp_ratio_and_may_pick_herself() {
    let pack = support::pack();
    let spec = spec(
        json!([
            unit(1, "chess_char_1_15_a", 10, 5, 0),
            unit(2, "chess_char_1_10_a", 10, 6, 0),
            unit(3, "chess_char_1_10_a", 10, 7, 0),
        ]),
        json!({}),
    );
    let mut b = build(pack, &spec);
    advance(&mut b, 0.5);
    for j in [0, 1, 2] {
        assert!(b.in_current_range(0, j), "ally {j} out of range");
    }
    b.hooks_mut()
        .on_heal
        .observe_all(-1000, false, |b, source, j, _, opts| {
            if source == Some(0) && !opts.regen {
                b.content_mut().get_or_default::<Healed>().0.push(j);
            }
        });
    // the heal lands when its projectile arrives: step until it has
    let healed = |b: &mut Battle| {
        for _ in 0..300 {
            if b.content().get::<Healed>().is_some_and(|h| !h.0.is_empty()) {
                break;
            }
            support::step(b).unwrap();
        }
        let out = b.content().get::<Healed>().map_or(vec![], |h| h.0.clone());
        b.content_mut().get_or_default::<Healed>().0.clear();
        out
    };
    // she is the most injured, even with others standing in range
    let max = |b: &Battle, j: usize| b.actors()[j].max_hp();
    let (m0, m1, m2) = (max(&b, 0), max(&b, 1), max(&b, 2));
    b.actor_mut(0).set_current_hp(m0 * 0.3);
    b.actor_mut(1).set_current_hp(m1 * 0.8);
    cast(&mut b, 0);
    assert_eq!(healed(&mut b).first(), Some(&0));
    // the lowest HP ratio wins among the others too
    b.actor_mut(0).set_current_hp(m0);
    b.actor_mut(1).set_current_hp(m1 * 0.9);
    b.actor_mut(2).set_current_hp(m2 * 0.5);
    cast_when_able(&mut b, 0);
    assert_eq!(healed(&mut b).first(), Some(&2));
    let mut hit = crate::support::ordinary_damage(None, DamageType::Element, 100.);
    hit.element = Some("neural");
    b.deal_damage(2, hit);
    assert!(b.actors()[2].element_gauge("neural") > 0.);
    b.actor_mut(1).set_current_hp(m1 * 0.3);
    b.actor_mut(2).set_current_hp(m2 * 0.9);
    cast_when_able(&mut b, 0);
    assert_eq!(healed(&mut b).first(), Some(&2));
}

#[derive(Debug, Default)]
struct WanderHeals(Vec<usize>);

/// The first ally 纯烬艾雅法拉 (unit 0, normal attack) heals, with allies 1 and 2 set up by `prepare`.
fn agoat2_first_patient(prepare: impl Fn(&mut Battle)) -> usize {
    let pack = support::pack();
    let spec = spec(
        json!([
            unit(1, "chess_char_5_01_a", 10, 3, 0),
            unit(2, "chess_char_1_10_a", 10, 4, 0),
            unit(3, "chess_char_1_10_a", 11, 3, 0),
        ]),
        json!({}),
    );
    let mut b = build(pack, &spec);
    advance(&mut b, 0.5);
    for j in [1, 2] {
        assert!(b.in_current_range(0, j), "ally {j} out of range");
    }
    prepare(&mut b);
    b.hooks_mut()
        .on_attack_heal
        .on(1000, false, |b, i, j, _, _, _| {
            if i == 0 {
                b.content_mut().get_or_default::<WanderHeals>().0.push(j);
            }
        });
    for _ in 0..300 {
        if let Some(&j) = b.content().get::<WanderHeals>().and_then(|h| h.0.first()) {
            return j;
        }
        support::step(&mut b).unwrap();
    }
    panic!("no heal");
}

fn neural(b: &mut Battle, j: usize, amount: f64) {
    let mut hit = crate::support::ordinary_damage(None, DamageType::Element, amount);
    hit.element = Some("neural");
    b.deal_damage(j, hit);
    assert!(b.actors()[j].element_gauge("neural") > 0.);
    let max = b.actors()[j].max_hp();
    b.actor_mut(j).set_current_hp(max);
}

// 行医 default attacks heal the lowest HP ratio first, then the heavier element injury; an ally qualifies
// with missing HP or any element injury. Two allies at full HP tie on HP ratio, so the more injured one
// goes first. Ally 2 wins a plain tie (control below), so the heavier injury goes on ally 1.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wandering_medic_heals_the_more_element_injured_of_equal_hp_ratios_first() {
    let first = agoat2_first_patient(|b| {
        neural(b, 1, 300.);
        neural(b, 2, 100.);
    });
    assert_eq!(first, 1);
}

// Controls: the HP ratio still decides first (an ally below full HP beats a heavier element injury at full HP), the
// heavier injury wins on the other ally too, and equal HP ratios without element injury go to ally 2.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wandering_medic_puts_the_hp_ratio_before_element_injury() {
    let first = agoat2_first_patient(|b| {
        neural(b, 2, 300.);
        let max = b.actors()[1].max_hp();
        b.actor_mut(1).set_current_hp(max * 0.9);
    });
    assert_eq!(first, 1);
    let first = agoat2_first_patient(|b| {
        neural(b, 1, 100.);
        neural(b, 2, 300.);
    });
    assert_eq!(first, 2);
    let first = agoat2_first_patient(|b| {
        for j in [1, 2] {
            let max = b.actors()[j].max_hp();
            b.actor_mut(j).set_current_hp(max * 0.5);
        }
    });
    assert_eq!(first, 2);
}

/// Ally J's neural gauge fills: it bursts and recovers (burst lock), then it is set to RATIO of its HP.
fn neural_burst(b: &mut Battle, j: usize, ratio: f64) {
    neural(b, j, 5000.);
    assert!(b.actors()[j].alive);
    assert!(b.actors()[j].flag(simcore_engine::engine::Flag::BurstLock));
    let max = b.actors()[j].max_hp();
    b.actor_mut(j).set_current_hp(max * ratio);
}

// An ally recovering from an element burst counts as having no element injury, and element healing does
// nothing to it. At full HP it does not qualify for the heal, and at an equal HP ratio it comes after an
// injured ally. Ally 2 wins a plain tie, so the burst goes on ally 2.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wandering_medic_treats_an_ally_in_burst_recovery_as_free_of_element_injury() {
    let first = agoat2_first_patient(|b| {
        neural(b, 1, 300.);
        neural_burst(b, 2, 1.);
    });
    assert_eq!(first, 1);
    let first = agoat2_first_patient(|b| {
        neural(b, 1, 300.);
        let max = b.actors()[1].max_hp();
        b.actor_mut(1).set_current_hp(max * 0.5);
        neural_burst(b, 2, 0.5);
    });
    assert_eq!(first, 1);
}

// Control: a recovering ally below full HP still qualifies, and a lower HP ratio still comes first.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wandering_medic_still_heals_the_hp_of_an_ally_in_burst_recovery() {
    let first = agoat2_first_patient(|b| {
        neural(b, 1, 300.);
        let max = b.actors()[1].max_hp();
        b.actor_mut(1).set_current_hp(max * 0.5);
        neural_burst(b, 2, 0.4);
    });
    assert_eq!(first, 2);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn eyja_samples_element_injury_every_half_second() {
    let mut b = crate::operator_field::setup("chess_char_5_01_b", 0, 1, Some("uniequip_003_agoat2"), 3);
    let boosted = |b: &Battle| b.actors()[0].buffs().iter().any(|f| f.key == "agoat2:linger");
    neural(&mut b, 0, 600.);
    crate::operator_field::advance(&mut b, 3);
    assert!(!boosted(&b));
    crate::operator_field::advance(&mut b, 12);
    assert!(boosted(&b));
    b.heal_element(0, 1000., None);
    crate::operator_field::advance(&mut b, 3);
    assert!(boosted(&b));
    crate::operator_field::advance(&mut b, 12);
    assert!(!boosted(&b));
}
