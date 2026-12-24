use crate::attack_field::{board_spec, build_board, cast, exit, field, op, step};
use crate::summon_field::enemies;
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, SkillActivation, SpGainOptions, SpSource};

const THORN: &str = "chess_char_6_01_a";
const SEA: &str = "thorn2:sea";

fn at(id: &str, row: i32, col: i32) -> Value {
    let mut u = op(id, 0, col);
    u["row"] = json!(row);
    u
}

fn wet(b: &Battle, j: usize) -> bool {
    b.actors()[j].buffs().iter().any(|f| f.key == SEA)
}

/// 引星棘刺 with S3 at (9,3) facing right and the given allies; returns whether an enemy at each (x, y) is in the sea.
fn sea(allies: Vec<Value>, points: &[(f64, f64)]) -> Vec<bool> {
    let mut units = vec![op(THORN, 2, 3)];
    units.extend(allies);
    flood(field(units, 11, points.len()), points)
}

fn flood(mut b: Battle, points: &[(f64, f64)]) -> Vec<bool> {
    let ids = enemies(&b);
    cast(&mut b);
    for _ in 0..75 {
        for (&j, &p) in ids.iter().zip(points) {
            b.actor_mut(j).set_position(p);
        }
        step(&mut b, 1);
    }
    ids.iter().map(|&j| wet(&b, j)).collect()
}

// Three anchors span the whole area between them, not a circle round each, every edge pushed out by 0.325.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn three_anchors_flood_the_area_between_them() {
    assert_eq!(
        sea(
            vec![at("chess_char_1_06_a", 9, 6), at("chess_char_1_20_a", 11, 3)],
            &[(4.5, 9.7), (4.5, 8.6), (4.5, 8.5), (2., 9.)],
        ),
        [true, true, false, false]
    );
}

// Two anchors flood only the strip between them, 0.325 wide in all; a lone anchor floods nothing.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn two_anchors_flood_a_strip_and_one_floods_nothing() {
    let points = [(4.5, 9.), (4.5, 9.25), (4.5, 9.4)];
    assert_eq!(
        sea(vec![at("chess_char_1_06_a", 9, 6)], &points),
        [true, true, false]
    );
    assert_eq!(sea(vec![], &[(3., 9.), (4., 9.)]), [false, false]);
}

// The area is set once, on the cast: the sea outlives an anchor that falls.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_sea_keeps_its_shape_when_an_anchor_falls() {
    let mut b = field(
        vec![
            op(THORN, 2, 3),
            at("chess_char_1_06_a", 9, 6),
            at("chess_char_1_20_a", 11, 3),
        ],
        11,
        1,
    );
    let j = enemies(&b)[0];
    b.actor_mut(j).set_position((4., 9.7));
    cast(&mut b);
    step(&mut b, 75);
    assert!(wet(&b, j));
    exit(&mut b, 1, true);
    step(&mut b, 60);
    assert!(wet(&b, j));
}

// It takes the lowest block counts, then the latest deployed. She blocks 1 and comes first; of three allies
// blocking 3 the first to land is left out, though the last one is farther from her.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_sea_anchors_on_the_latest_of_equal_block_counts() {
    let ally = |row, col| at("chess_char_1_06_a", row, col);
    let units = vec![op(THORN, 2, 3), ally(11, 3), ally(9, 4), ally(9, 6)];
    let mut spec = board_spec(units, "enemy_1007_slime", 11, 2);
    // Units land one after another.
    spec["flags"]["leadIn"] = json!(3.9);
    let mut b = build_board(spec);
    step(&mut b, 150);
    let a = b.actors();
    assert!((1..=3).all(|j| a[j].block_capacity() > a[0].block_capacity()));
    assert!(a[1].deployed_at() < a[2].deployed_at() && a[2].deployed_at() < a[3].deployed_at());
    assert_eq!(flood(b, &[(5.2, 9.), (3., 10.)]), [true, false]);
}

// The sea's effect on an enemy is one, whoever laid it: the older, deeper sea outweighs one cast later, and the
// younger one takes over when it ends.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_deeper_of_two_seas_counts() {
    let board = || {
        let mut second = op(THORN, 2, 3);
        second["row"] = json!(11);
        let units = vec![op(THORN, 2, 3), second, at("chess_char_1_06_a", 9, 6)];
        let mut spec = board_spec(units, "enemy_1007_slime", 11, 1);
        spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["def"] = json!(1000);
        let mut b = build_board(spec);
        step(&mut b, 16);
        cast(&mut b);
        b
    };
    let j = enemies(&board())[0];
    let run = |b: &mut Battle, frames: usize| {
        for _ in 0..frames {
            b.actor_mut(j).set_position((3.1, 10.));
            step(b, 1);
        }
        b.actors()[j].defense()
    };
    let mut b = board();
    let shallow = run(&mut b, 40);
    let mut lasts = 40;
    while wet(&b, j) {
        run(&mut b, 1);
        lasts += 1;
    }

    let mut b = board();
    let deep = run(&mut b, lasts - 60);
    assert!(deep < shallow && shallow < 1000., "{shallow} {deep}");
    b.gain_skill_points(1, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!(b.activate_ready_skill(1, SkillActivation::StoredCharge));
    assert_eq!(run(&mut b, 59), deep);
    let left = run(&mut b, 1);
    assert!(deep < left && left < 1000., "{deep} {left}");
}
