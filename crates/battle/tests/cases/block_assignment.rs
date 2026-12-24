use crate::attack_field::{cast, field, op, step};
use crate::equipment_field::{setup, start};
use crate::summon_field::enemies;
use serde_json::json;
use simcore_engine::engine::{Battle, EnemyRelocation};
use std::{cell::RefCell, rc::Rc};

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_blocker_refresh_ranks_the_whole_batch_without_stealing_an_existing_contact() {
    let mut spec = setup("chess_char_1_05_a", &[]);
    spec["spawns"][0]["count"] = json!(2);
    spec["spawns"][0]["interval"] = json!(0.);
    for (x, y, first_wins) in [(5.10, 5.55, true), (5.55, 5.10, false)] {
        let mut b = start(&spec);
        let enemies: Vec<_> = b
            .actors()
            .iter()
            .enumerate()
            .filter_map(|(i, a)| a.is_enemy().then_some(i))
            .collect();
        let (first, second) = (enemies[0], enemies[1]);
        b.reposition_enemy(first, (x, 10.));
        b.reposition_enemy(second, (y, 10.));
        assert!(b.actors()[first].blocker.is_none() && b.actors()[second].blocker.is_none());
        b.search_blockees(0);
        let (held, free) = if first_wins {
            (first, second)
        } else {
            (second, first)
        };
        assert_eq!(b.actors()[held].blocker, Some(0), "{x} vs {y}");
        assert_eq!(b.actors()[free].blocker, None);
        b.reposition_enemy(free, (5., 10.));
        b.search_blockees(0);
        assert_eq!(b.actors()[held].blocker, Some(0));
        assert_eq!(b.actors()[free].blocker, None);
    }
}

/// Frames from an enemy stepping into contact until operator 0 holds it.
fn frames_to_hold(b: &mut Battle, enemy: usize) -> usize {
    b.reposition_enemy(enemy, b.actors()[0].position());
    (1..=10)
        .find(|_| {
            step(b, 1);
            b.actors()[enemy].blocker() == Some(0)
        })
        .expect("the enemy is held")
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_operator_looks_for_enemies_every_third_frame() {
    let waits: Vec<_> = (0..6)
        .map(|wait| {
            let mut b = field(vec![op("chess_char_1_05_a", 0, 4)], 9, 1);
            step(&mut b, wait);
            let enemy = enemies(&b)[0];
            frames_to_hold(&mut b, enemy)
        })
        .collect();
    assert_eq!(waits[..3], waits[3..]);
    let mut phases = waits[..3].to_vec();
    phases.sort_unstable();
    assert_eq!(phases, [1, 2, 3]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_nearest_of_several_arrivals_is_held_and_never_swapped() {
    for (x, y, held) in [(4.6, 4.2, 1), (4.2, 4.6, 0)] {
        let mut b = field(vec![op("chess_char_1_05_a", 0, 4)], 9, 2);
        assert_eq!(b.actors()[0].block_capacity(), 1.);
        let ids = enemies(&b);
        b.reposition_enemy(ids[0], (x, 9.));
        b.reposition_enemy(ids[1], (y, 9.));
        step(&mut b, 3);
        assert_eq!(b.actors()[0].blocked_enemies(), [ids[held]]);
        b.reposition_enemy(ids[1 - held], (4., 9.));
        step(&mut b, 6);
        assert_eq!(b.actors()[0].blocked_enemies(), [ids[held]]);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_enemy_too_large_for_the_free_slots_is_passed_over() {
    let mut b = field(vec![op("chess_char_1_05_a", 0, 4)], 9, 2);
    let ids = enemies(&b);
    b.actor_mut(ids[0]).set_enemy_block_weight(2.);
    b.reposition_enemy(ids[0], (4.1, 9.));
    b.reposition_enemy(ids[1], (4.6, 9.));
    step(&mut b, 3);
    assert_eq!(b.actors()[0].blocked_enemies(), [ids[1]]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_liberator_blocks_the_frame_its_skill_opens() {
    for wait in 0..3 {
        let mut b = field(vec![op("chess_char_4_13_a", 1, 4)], 9, 1);
        let enemy = enemies(&b)[0];
        b.reposition_enemy(enemy, (4.3, 9.));
        step(&mut b, 3 + wait);
        assert_eq!(b.actors()[enemy].blocker(), None);
        cast(&mut b);
        while !b.actors()[0].active {
            step(&mut b, 1);
        }
        assert_eq!(b.actors()[enemy].blocker(), Some(0), "wait {wait}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_hooked_enemy_is_held_as_soon_as_the_pull_ends() {
    for wait in 0..3 {
        let mut b = field(vec![op("chess_char_1_05_a", 0, 4)], 6, 1);
        let enemy = enemies(&b)[0];
        step(&mut b, wait);
        assert!(b.pull_to_front(0, enemy, 3.) > 0.);
        assert_eq!(b.actors()[enemy].blocker(), None);
        b.release_hook(0, enemy);
        assert_eq!(b.actors()[enemy].blocker(), Some(0), "wait {wait}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn letting_go_of_enemies_is_told_at_once() {
    let mut b = field(vec![op("chess_char_4_13_a", 1, 4)], 9, 2);
    let ids = enemies(&b);
    cast(&mut b);
    while !b.actors()[0].active {
        step(&mut b, 1);
    }
    for &enemy in &ids {
        b.reposition_enemy(enemy, (4.3, 9.));
    }
    b.search_blockees(0);
    assert_eq!(b.actors()[0].blocked_enemies(), ids);
    let told = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&told);
    b.hooks_mut()
        .on_unblocked
        .on_owned(0, 0, false, move |b, blocker, enemy| {
            assert_eq!(b.actors()[enemy].blocker(), None);
            let left = b.actors()[blocker].blocked_enemies().to_vec();
            log.borrow_mut().push((blocker, enemy, left));
        });
    // One enemy moved away leaves the other held.
    assert!(b.relocate_enemy(ids[0], (9, 8), EnemyRelocation::AnyEnemy));
    let first = std::mem::take(&mut *told.borrow_mut());
    assert_eq!(first, [(0, ids[0], vec![ids[1]])]);
    b.release_held(0);
    assert_eq!(*told.borrow(), [(0, ids[1], vec![])]);
    b.release_held(0);
    assert_eq!(told.borrow().len(), 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_held_enemy_is_pushed_to_half_a_tile_within_a_fifth_of_a_second() {
    // 4.25 is inside the half tile, 4.55 already outside it and stays.
    for (x, stand) in [(4.25, 4.5), (4.55, 4.55)] {
        let mut b = field(vec![op("chess_char_1_05_a", 0, 4)], 9, 1);
        let enemy = enemies(&b)[0];
        b.reposition_enemy(enemy, (x, 9.));
        b.search_blockees(0);
        assert_eq!(b.actors()[enemy].blocker(), Some(0));
        step(&mut b, 3);
        let midway = b.actors()[enemy].position().0;
        assert!((midway - (x + stand) / 2.).abs() < 1e-6, "{midway}");
        step(&mut b, 6);
        let (rest, y) = b.actors()[enemy].position();
        assert!((rest - stand).abs() < 1e-6 && (y - 9.).abs() < 1e-6);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn enemies_held_from_one_side_stand_apart() {
    let mut b = field(vec![op("chess_char_4_13_a", 1, 4)], 9, 2);
    let ids = enemies(&b);
    cast(&mut b);
    while !b.actors()[0].active {
        step(&mut b, 1);
    }
    for &enemy in &ids {
        b.reposition_enemy(enemy, (4.3, 9.));
    }
    b.search_blockees(0);
    assert_eq!(b.actors()[0].blocked_enemies(), ids);
    step(&mut b, 6);
    let (first, second) = (b.actors()[ids[0]].position(), b.actors()[ids[1]].position());
    assert!((first.0 - 4.5).abs() < 1e-6 && (first.1 - 9.).abs() < 1e-6);
    assert!((f64::hypot(second.0 - 4., second.1 - 9.) - 0.5).abs() < 1e-6);
    assert!(f64::hypot(second.0 - first.0, second.1 - first.1) > 0.15);
}
