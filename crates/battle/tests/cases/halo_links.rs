//! 溯光星源 S3 并流连锁: up to two enemies stay linked, and her attack strikes only those.
use crate::operator_field::{advance, cast, scenario};
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent, StatusEvent};
use simcore_model::combat::{DamageType, Status};

/// 溯光星源 on (9,6) facing right with S3 on, three enemies on her second tile ahead; the enemies.
fn field() -> (Battle, Vec<usize>) {
    let mut b = scenario("chess_char_5_18_a", 2, 3, None, 20, |spec| {
        spec["routes"][0]["start"] = json!([9, 8]);
    });
    let enemies: Vec<_> = (0..b.actors().len()).filter(|&j| b.actors()[j].is_enemy()).collect();
    assert_eq!(enemies.len(), 3);
    cast(&mut b);
    // the skill's begin
    for _ in 0..60 {
        if b.actors()[0].active {
            return (b, enemies);
        }
        advance(&mut b, 1);
    }
    panic!("S3 did not start")
}

/// The enemies that lose HP when `hit` lands on `target`, besides it.
fn shared(b: &mut Battle, enemies: &[usize], target: usize, hit: DamageEvent) -> Vec<usize> {
    let before: Vec<_> = enemies.iter().map(|&j| b.actors()[j].hp()).collect();
    b.deal_damage(target, hit);
    enemies
        .iter()
        .zip(before)
        .filter(|&(&j, hp)| j != target && b.actors()[j].hp() < hp)
        .map(|(&j, _)| j)
        .collect()
}

fn arts() -> DamageEvent {
    crate::support::ordinary_damage(Some(0), DamageType::Arts, 1000.)
}

fn links(b: &mut Battle, enemies: &[usize]) -> Vec<usize> {
    enemies.iter().copied().filter(|&j| !shared(b, enemies, j, arts()).is_empty()).collect()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_link_starts_with_the_skill_and_refreshes_between_attacks() {
    let (mut b, es) = field();
    // linked at once, before any attack
    let first = links(&mut b, &es);
    assert_eq!(first.len(), 2);
    let spare = *es.iter().find(|j| !first.contains(j)).unwrap();
    // one leaves her range: within 0.1 s the third takes its place, whatever her attack is doing
    b.actor_mut(first[0]).set_position((8., 12.));
    advance(&mut b, 4);
    let mut now = links(&mut b, &es);
    now.sort_unstable();
    let mut expected = vec![first[1], spare];
    expected.sort_unstable();
    assert_eq!(now, expected);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_linked_enemy_keeps_its_link_when_others_come_closer() {
    let (mut b, es) = field();
    let first = links(&mut b, &es);
    let spare = *es.iter().find(|j| !first.contains(j)).unwrap();
    b.actor_mut(spare).set_position((7., 9.));
    advance(&mut b, 8);
    assert_eq!(links(&mut b, &es), first);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn only_arts_damage_with_a_source_is_shared() {
    let (mut b, es) = field();
    let first = links(&mut b, &es);
    let mut from = |hit| shared(&mut b, &es, first[0], hit);
    assert_eq!(from(arts()), [first[1]]);
    assert!(from(crate::support::sourceless_damage(DamageType::Arts, 1000., None, Some(0))).is_empty());
    assert!(from(crate::support::ordinary_damage(Some(0), DamageType::Phys, 1000.)).is_empty());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_linked_enemy_out_of_her_reach_or_asleep_takes_no_share() {
    let (mut b, es) = field();
    let first = links(&mut b, &es);
    // it still has the link until the next refresh: hit, it shares; the other way round nothing arrives
    let at = b.actors()[first[1]].position();
    b.actor_mut(first[1]).set_position((8., 12.));
    advance(&mut b, 1);
    assert!(shared(&mut b, &es, first[0], arts()).is_empty());
    assert_eq!(shared(&mut b, &es, first[1], arts()), [first[0]]);
    b.actor_mut(first[1]).set_position(at);
    advance(&mut b, 1);
    assert_eq!(shared(&mut b, &es, first[0], arts()), [first[1]]);
    b.apply_status(Some(0), first[1], StatusEvent::new(Status::Sleep, 5.));
    assert!(shared(&mut b, &es, first[0], arts()).is_empty());
}

/// `j` evades every Arts hit.
fn evade_arts(b: &mut Battle, j: usize) {
    b.actor_mut(j).put(Buff::new("test:evade", json!({"dodgeArts":1.})));
}

// A linked enemy can evade its share.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_linked_enemy_can_evade_its_share() {
    let (mut b, es) = field();
    let first = links(&mut b, &es);
    evade_arts(&mut b, first[1]);
    assert!(shared(&mut b, &es, first[0], arts()).is_empty());
}

// The share is of the hit's final attack: after its damage scales, before the target's resistance and evasion.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_share_is_of_the_hits_final_attack_before_resistance_and_evasion() {
    let (mut b, es) = field();
    let first = links(&mut b, &es);
    let share = |b: &mut Battle| {
        let before = b.actors()[first[1]].hp();
        b.deal_damage(first[0], arts());
        before - b.actors()[first[1]].hp()
    };
    let plain = share(&mut b);
    assert!(plain > 0.);
    b.actor_mut(first[0]).put(Buff::new("test:resistance", json!({"resFlat":50})));
    assert!((share(&mut b) - plain).abs() < 1e-6);
    evade_arts(&mut b, first[0]);
    assert!((share(&mut b) - plain).abs() < 1e-6);
    b.hooks_mut().on_damage_calculate.on(0, false, |_, _, hit| hit.amount *= 2.);
    let scaled = share(&mut b);
    assert!((scaled - 2. * plain).abs() < 1e-6, "{plain} {scaled}");
}
