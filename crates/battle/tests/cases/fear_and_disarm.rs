use crate::attack_field::{op, scenario, step};
use crate::summon_field::enemies;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff};
use simcore_model::combat::Status;

/// Frames of the attacks and of the skill damage operator 0 takes over `frames`.
fn hits(b: &mut Battle, frames: usize) -> (usize, usize) {
    b.hooks_mut().on_damage_taken.on(0, false, |b, j, d, _| {
        if j == 0 {
            let seen = b.content_mut().get_or_default::<Seen>();
            seen.0 += usize::from(d.is_attack());
            seen.1 += usize::from(d.is_skill);
        }
    });
    b.content_mut().insert(Seen::default());
    step(b, frames);
    let seen = b.content().get::<Seen>().unwrap();
    (seen.0, seen.1)
}

#[derive(Debug, Default)]
struct Seen(usize, usize);

fn sturdy(b: &mut Battle) {
    let mut buff = Buff::new("test:sturdy", json!({"physTakenMul": 0.001, "artsTakenMul": 0.001, "atkFlat": 500}));
    buff.persist = true;
    for i in 0..b.actors().len() {
        b.actor_mut(i).put(buff.clone());
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_feared_enemy_attacks_what_it_can_reach() {
    let mut b = scenario(vec![op("chess_char_1_05_a", 0, 4)], "enemy_1225_dkmage", 6, 1);
    sturdy(&mut b);
    let i = enemies(&b)[0];
    assert!(b.status(0, i, Status::Fear, 5.));
    let at = b.actors()[i].position();
    assert!(hits(&mut b, 140).0 > 0);
    // Between its attacks it runs.
    assert_ne!(b.actors()[i].position(), at);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_trembling_enemy_keeps_its_skills() {
    let run = |tremble: bool| {
        let mut b = scenario(vec![op("chess_char_1_05_a", 0, 4)], "enemy_1509_mousek", 6, 1);
        sturdy(&mut b);
        let i = enemies(&b)[0];
        b.reposition_enemy(i, (4.5, 9.));
        b.search_blockees(0);
        assert_eq!(b.actors()[i].blocker(), Some(0));
        if tremble {
            assert!(b.status(0, i, Status::Tremble, 60.));
        }
        hits(&mut b, 1200)
    };
    let (attacks, skills) = run(false);
    assert!(attacks > 0 && skills > 0);
    let (attacks, skills) = run(true);
    assert_eq!(attacks, 0);
    assert!(skills > 0);
}

// Flame is the main attack in both slots, even though the kit schedules its own sprays.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn tremble_stops_the_blocked_flame_channel_after_the_first_spray() {
    let mut b = scenario(vec![op("chess_char_1_05_a", 0, 4)], "enemy_1385_winbom", 6, 1);
    sturdy(&mut b);
    let i = enemies(&b)[0];
    b.reposition_enemy(i, (4.5, 9.));
    b.search_blockees(0);
    assert_eq!(b.actors()[i].blocker(), Some(0));
    assert_eq!(hits(&mut b, 30).0, 1);
    assert!(b.status(0, i, Status::Tremble, 5.));
    assert_eq!(hits(&mut b, 75).0, 0);
}

/// Whether the enemy has targets locked by an attack under way.
fn aiming(b: &Battle, i: usize) -> bool {
    !b.dump()["actors"][i]["swingTargets"].as_array().unwrap().is_empty()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_blow_under_way_is_landed_standing_after_the_block_is_gone() {
    let mut b = scenario(vec![op("chess_char_1_05_a", 0, 4)], "enemy_1007_slime", 6, 1);
    sturdy(&mut b);
    let i = enemies(&b)[0];
    b.reposition_enemy(i, (4.5, 9.));
    b.search_blockees(0);
    assert_eq!(b.actors()[i].blocker(), Some(0));
    for _ in 0..600 {
        if aiming(&b, i) {
            break;
        }
        step(&mut b, 1);
    }
    assert!(aiming(&b, i));
    assert!(b.status(0, i, Status::Fear, 5.));
    let at = b.actors()[i].position();
    let mut frames = 0;
    while hits(&mut b, 1).0 == 0 {
        assert_eq!(b.actors()[i].blocker(), None);
        assert_eq!(b.actors()[i].position(), at);
        frames += 1;
        assert!(frames < 90, "the blow never lands");
    }
    assert!(frames > 0);
    step(&mut b, 60);
    assert_ne!(b.actors()[i].position(), at);
}
