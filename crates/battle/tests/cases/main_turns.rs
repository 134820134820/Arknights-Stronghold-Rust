//! A one-step buff expires on its owner’s turn, marking the update order.
use super::band_map_effects as map;
use crate::attack_field::{exit, field, op, step};
use crate::summon_field::enemies;
use serde_json::Value;
use simcore_engine::engine::{Battle, Buff};

const MARK: &str = "test:main_turn";

fn mark(b: &mut Battle, i: usize, action: Option<fn(&mut Battle, usize, &Buff)>) {
    let mut marker = Buff::new(MARK, Value::Null);
    marker.left = b.dt();
    marker.on_expire = action;
    b.actor_mut(i).put(marker);
}

fn pending(b: &Battle, i: usize) -> bool {
    b.actors()[i].buff(MARK).is_some()
}

fn lane() -> Battle {
    field(vec![op("chess_char_1_05_a", 0, 4), op("chess_char_2_12_b", 0, 3)], 9, 1)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn map_presets_precede_earlier_allocated_operators() {
    let spec = map::field(vec![map::player(0, "band_equipment", map::MEDICAL, 0)]);
    let mut b = map::built(crate::support::pack(), spec).unwrap();
    step(&mut b, 2);
    let medic = b.actors().iter().position(|a| a.key() == map::MEDIC).unwrap();
    assert!(b.actors()[medic].deployment() > b.actors()[0].deployment());
    mark(&mut b, medic, None);
    mark(&mut b, 0, Some(|b, _, _| {
        let m = b.actors().iter().position(|a| a.key() == map::MEDIC).unwrap();
        assert!(!pending(b, m));
    }));
    step(&mut b, 1);
    assert!(!pending(&b, 0));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_departing_unit_loses_its_pending_turn() {
    let mut b = lane();
    exit(&mut b, 0, true);
    let j = enemies(&b)[0];
    mark(&mut b, 0, None);
    mark(&mut b, j, None);
    step(&mut b, 3);
    assert!(!pending(&b, j), "surviving enemy missed its turn");
    assert!(!b.actors()[0].alive && pending(&b, 0));
}

fn replacement(action: fn(&mut Battle, usize, &Buff)) {
    let mut b = lane();
    let first = usize::from(b.actors()[0].deployment() > b.actors()[1].deployment());
    let next = 1 - first;
    let before = b.actors()[next].deployment();
    mark(&mut b, first, Some(action));
    step(&mut b, 1);
    assert!(b.actors()[next].deployment() > before);
    assert!(pending(&b, next), "replacement acted on the deployment frame");
    step(&mut b, 1);
    assert!(!pending(&b, next), "new deployment missed its first turn");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_reused_slot_waits_until_the_next_frame() {
    replacement(|b, i, _| {
        let j = 1 - i;
        exit(b, j, false);
        assert!(b.redeploy_operator(j, Some((9, 5)), None));
        mark(b, j, None);
    });
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn moving_a_live_unit_changes_its_turn_identity() {
    replacement(|b, i, _| {
        let j = 1 - i;
        assert!(b.move_redeploy(j, (9, 5), false));
        mark(b, j, None);
    });
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_device_born_during_main_update_waits_one_turn() {
    let mut b = lane();
    let next = b.actors().len();
    mark(&mut b, 0, Some(|b, _, _| {
        let j = b.spawn_field_device("test:device", "device", (9, 6), 100.).unwrap();
        mark(b, j, None);
    }));
    step(&mut b, 1);
    assert!(pending(&b, next));
    step(&mut b, 1);
    assert!(!pending(&b, next));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_enemy_between_allies_publishes_its_new_position_before_the_later_turn() {
    let mut b = lane();
    let j = enemies(&b)[0];
    assert!(b.move_redeploy(1, (9, 5), false));
    step(&mut b, 1);
    assert!(b.actors()[0].deployment() < b.actors()[j].deployment());
    assert!(b.actors()[j].deployment() < b.actors()[1].deployment());
    mark(&mut b, 0, Some(|b, i, _| assert!(b.grid_targets(i, &[[0, 2]], false).is_empty())));
    mark(&mut b, j, Some(|b, i, _| b.reposition_enemy(i, (6., 9.))));
    mark(&mut b, 1, Some(|b, i, _| {
        assert_eq!(b.grid_targets(i, &[[0, 1]], false), enemies(b));
    }));
    step(&mut b, 1);
    assert!([0, 1, j].into_iter().all(|i| !pending(&b, i)));
}
