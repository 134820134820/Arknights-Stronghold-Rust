use crate::attack_field::{field, op, scenario, step};
use crate::summon_field::enemies;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, Pull, PushDirection};

fn facing_up() -> serde_json::Value {
    let mut unit = op("chess_char_1_05_a", 0, 4);
    unit["dir"] = "UP".into();
    unit
}

/// One enemy on (9, 6), two tiles ahead of a guard on (9, 4), pushed `level` over its weight.
fn pushed(level: f64) -> (Battle, usize) {
    let mut b = field(vec![op("chess_char_1_05_a", 0, 4)], 6, 1);
    let i = enemies(&b)[0];
    let force = b.actors()[i].mass() + level;
    assert!(b.push_enemy(0, i, force, PushDirection::Away, false));
    (b, i)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_push_slows_down_over_its_frames() {
    for (level, frames, tiles) in [(-2., 6, 0.118), (-1., 12, 0.44), (0., 24, 1.696), (1., 27, 2.13)] {
        let (mut b, i) = pushed(level);
        let mut at = vec![b.actors()[i].x];
        while b.actors()[i].is_unbalanced() {
            step(&mut b, 1);
            at.push(b.actors()[i].x);
            assert!(at.len() < 60);
        }
        assert_eq!(at.len() - 1, frames + 1, "level {level}");
        let steps: Vec<_> = at.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(steps[..frames].windows(2).all(|w| w[1] < w[0]), "level {level}: {steps:?}");
        assert!((at[frames] - at[0] - tiles).abs() < 0.01, "level {level}: {}", at[frames] - at[0]);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn nobody_blocks_an_enemy_off_balance() {
    let mut b = field(vec![op("chess_char_1_05_a", 0, 4)], 6, 1);
    let i = enemies(&b)[0];
    b.reposition_enemy(i, (4.5, 9.));
    b.search_blockees(0);
    assert_eq!(b.actors()[i].blocker(), Some(0));
    // Too heavy to go anywhere: it stays in reach for the 0.1 s it is off balance.
    let force = b.actors()[i].mass() - 2.;
    b.push_enemy(0, i, force, PushDirection::Away, false);
    assert_eq!(b.actors()[i].blocker(), None);
    b.search_blockees(0);
    assert_eq!(b.actors()[i].blocker(), None);
    while b.actors()[i].is_unbalanced() {
        assert_eq!(b.actors()[i].blocker(), None);
        step(&mut b, 1);
    }
    step(&mut b, 3);
    assert_eq!(b.actors()[i].blocker(), Some(0));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_highland_tile_stops_a_push() {
    let mut b = field(vec![facing_up()], 6, 1);
    let i = enemies(&b)[0];
    let (row, col) = (7..=11)
        .flat_map(|r| (3..=9).map(move |c| (r, c)))
        .find(|&(r, c)| b.ground_at(f64::from(c), f64::from(r)) && !b.low_at(f64::from(c), f64::from(r + 1)))
        .expect("a ground tile under a highland one");
    b.reposition_enemy(i, (f64::from(col), f64::from(row)));
    let force = b.actors()[i].mass();
    b.push_enemy(0, i, force, PushDirection::FixedFacing, false);
    let mut hit = false;
    for _ in 0..30 {
        step(&mut b, 1);
        hit |= b.actors()[i].against_highland();
    }
    // The head of its body, 0.1 over its position, meets the edge of a tile. A platform in between is none.
    let y = b.actors()[i].y;
    assert!(hit && (y - y.floor() - 0.4).abs() < 1e-3, "{y} from {row}");
}

/// Frames until the pull lets go of an enemy on (9, 8), and where it is then.
fn pulled(pull: impl Fn(&Battle, usize) -> Pull) -> (usize, f64, Option<usize>) {
    let mut b = field(vec![op("chess_char_1_05_a", 0, 4)], 8, 1);
    let i = enemies(&b)[0];
    let pull = pull(&b, i);
    b.pull_enemy(0, i, pull);
    step(&mut b, 1);
    let mut frames = 0;
    while b.actors()[i].is_unbalanced() {
        assert_eq!(b.actors()[i].blocker(), None);
        step(&mut b, 1);
        frames += 1;
    }
    (frames, b.actors()[i].x, b.actors()[i].blocker())
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_hook_brings_the_enemy_into_the_blockers_contact() {
    let hook = |b: &Battle, i: usize| Pull::hook(b.actors()[i].mass() + 1., b.front(0));
    let (frames, x, blocker) = pulled(hook);
    assert!((5..30).contains(&frames), "{frames}");
    assert!(x - 4. < 0.671 && x > 4.3, "{x}");
    assert_eq!(blocker, Some(0));
    // One that holds on keeps the enemy off balance for its whole second.
    let (frames, x, blocker) = pulled(|b, i| Pull { lets_go: false, ..hook(b, i) });
    assert_eq!(frames, 30);
    assert!(x - 4. < 0.671 && x > 4.3, "{x}");
    assert_eq!(blocker, Some(0));
    // One level too weak it gives out a third of the way.
    let (_, x, _) = pulled(|b, i| Pull { force: b.actors()[i].mass() - 1., ..hook(b, i) });
    assert!((6.5..7.1).contains(&x), "{x}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_silenced_thrower_loses_its_hook() {
    let dragged = |flag: &str, silenceable: bool| {
        let mut b = field(vec![op("chess_char_1_05_a", 0, 4)], 8, 1);
        let i = enemies(&b)[0];
        let force = b.actors()[i].mass() + 1.;
        let hook = Pull::hook(force, b.front(0));
        b.pull_enemy(0, i, Pull { silenceable, ..hook });
        step(&mut b, 4);
        let mut held = Buff::new("test:held", json!(null));
        held.flags = json!({flag: true});
        b.actor_mut(0).put(held);
        step(&mut b, 1);
        let held = b.actors()[i].is_pulled();
        step(&mut b, 40);
        (held, b.actors()[i].blocker())
    };
    for flag in ["silence", "stun"] {
        assert_eq!(dragged(flag, true), (false, None));
        assert!(dragged(flag, false).0);
    }
    assert_eq!(dragged("silence", false).1, Some(0));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_snow_child_is_hurt_once_by_the_wall_it_is_pushed_against() {
    let mut b = scenario(vec![facing_up()], "enemy_10138_xdsnow", 6, 1);
    let i = enemies(&b)[0];
    let (row, col) = (7..=11)
        .flat_map(|r| (3..=9).map(move |c| (r, c)))
        .find(|&(r, c)| b.ground_at(f64::from(c), f64::from(r)) && !b.low_at(f64::from(c), f64::from(r + 1)))
        .unwrap();
    b.reposition_enemy(i, (f64::from(col), f64::from(row)));
    let force = b.actors()[i].mass() + 1.;
    let before = b.actors()[i].hp();
    b.push_enemy(0, i, force, PushDirection::FixedFacing, false);
    step(&mut b, 40);
    assert!((before - b.actors()[i].hp() - 5000.).abs() < 1., "{}", before - b.actors()[i].hp());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mass_rounds_before_force_and_quarter_is_close() {
    let mut b = field(vec![facing_up()], 6, 1);
    let i = enemies(&b)[0];
    let base = b.actors()[i].mass();
    for (mass, expected) in [(1.5, 2.), (2.5, 2.), (3.5, 4.)] {
        b.actor_mut(i).put(Buff::new("test:mass", json!({"massFlat": mass - base})));
        assert_eq!(b.actors()[i].mass(), expected);
    }
    let (x, y) = b.actors()[0].position();
    b.reposition_enemy(i, (x, y + 0.25));
    assert!(!b.push_enemy(0, i, 3., PushDirection::Facing, false));
}
