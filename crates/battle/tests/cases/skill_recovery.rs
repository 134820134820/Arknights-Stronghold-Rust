use crate::spell_field::{Landings, cast, enemy, field, impacts, setup, step, watch};
use crate::support;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn sp_waits_for_the_end_of_the_attack_spell() {
    // The one season exception allows SP during the animation.
    let mut b = field("chess_char_5_08_a", 0);
    cast(&mut b);
    let start = b.actors()[0].skill_points();
    step(&mut b, 24);
    assert!(b.actors()[0].in_skill_state() && b.actors()[0].skill_points() > start);
    let mut times = vec![];
    for (chess, index) in [
        ("6_16_b", 0),
        ("6_10_b", 1),
        ("5_23_b", 1),
        ("4_17_b", 0),
        ("cello", 0),
    ] {
        let mut b = if chess == "cello" {
            field("char_245_cello", 0)
        } else {
            field(&format!("chess_char_{chess}"), index)
        };
        for _ in 0..1000 {
            if b.actors()[0].active {
                break;
            }
            step(&mut b, 1);
        }
        assert!(b.actors()[0].active, "{chess}");
        let before = b.actors()[0].skill_points();
        crate::spell_field::probe_sp_unlock(&mut b);
        let mut seen = None;
        let mut end = None;
        for tick in 1..=55 {
            step(&mut b, 1);
            if b.actors()[0].skill_points() > before + 1e-6 {
                seen.get_or_insert(tick);
            }
            if !b.actors()[0].in_skill_state() {
                end.get_or_insert(tick);
            }
        }
        times.push((chess, seen, end));
    }
    assert_eq!(
        times.iter().map(|x| x.1.unwrap_or(0)).collect::<Vec<_>>(),
        [38, 34, 49, 46, 49],
        "{times:?}"
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn jieyun_wheel_damages_in_flight_and_then_every_second_at_its_destination() {
    for id in ["chess_char_2_24_a", "chess_char_2_24_b"] {
        for (skill, col) in [(0, 6), (1, 6), (1, 4), (1, 9)] {
            let mut b = setup(
                support::pack(),
                Some((id, skill)),
                &["enemy_1007_slime"],
                col,
                |_| {},
            );
            step(&mut b, 5);
            let j = enemy(&b);
            watch(&mut b);
            cast(&mut b);
            step(&mut b, 10);
            assert!(b.content().get::<Landings>().is_none());
            step(&mut b, 19);
            assert_eq!(
                b.actors()[j]
                    .buffs()
                    .iter()
                    .any(|x| x.key == "bdhkgt:s2-slow"),
                skill == 1 && col != 9
            );
            step(&mut b, 65);
            let hits = &b.content_mut().get_or_default::<Landings>().0;
            match (skill, col) {
                (0, _) => assert!(!hits.is_empty()),
                (1, 6) => {
                    assert_eq!(hits.len(), 3, "{hits:?}");
                    assert_eq!(hits[1] - hits[0], 30);
                    assert_eq!(hits[2] - hits[1], 30);
                }
                (1, 4) => assert_eq!(hits.len(), 1),
                _ => assert!(hits.is_empty()),
            }
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn split_damage_still_waits_for_the_second_event() {
    for index in [0, 1] {
        let hits = impacts("chess_char_2_06_a", index, false);
        assert_eq!(&hits[..4], &[15, 21, 43, 49]);
    }
    assert_eq!(impacts("chess_char_1_20_a", 1, false)[..2], [17, 66]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn aphris_last_bullet_does_not_end_the_skill_on_contact() {
    let mut b = field("char_4229_aphris", 2);
    cast(&mut b);
    let mut shots = Vec::new();
    let mut end = None;
    let mut recovered = None;
    let mut rounds = b.actors()[0].skill_rounds();
    crate::spell_field::probe_sp_unlock(&mut b);
    for f in 1..=1182 {
        step(&mut b, 1);
        let a = &b.actors()[0];
        if a.skill_rounds() < rounds {
            shots.push(f);
        }
        rounds = a.skill_rounds();
        if !a.active {
            end.get_or_insert(f);
        }
        if a.skill_points() > 0. {
            recovered.get_or_insert(f);
        }
    }
    assert_eq!(shots, (0..20).map(|n| 99 + 54 * n).collect::<Vec<_>>());
    assert_eq!((end, recovered), (Some(1173), Some(1174)));
}

/// Morphs S1: the hit lands about 16 frames after the cast,
/// but SP stays locked until the fixed 1.6 s skill clip ends.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn morphs_s1_recovers_sp_after_the_clip() {
    let mut b = field("char_4152_morphs", 0);
    let j = enemy(&b);
    for _ in 0..1000 {
        if b.actors()[0].active {
            break;
        }
        step(&mut b, 1);
    }
    assert!(b.actors()[0].active);
    let before = b.actors()[0].skill_points();
    let (mut hit, mut sp) = (None, None);
    crate::spell_field::probe_sp_unlock(&mut b);
    for tick in 1..=60 {
        let hp = b.actors()[j].hp();
        step(&mut b, 1);
        if b.actors()[j].hp() < hp {
            hit.get_or_insert(tick);
        }
        if b.actors()[0].skill_points() > before + 1e-6 {
            sp.get_or_insert(tick);
        }
    }
    assert_eq!((hit, sp), (Some(17), Some(49)));
}
