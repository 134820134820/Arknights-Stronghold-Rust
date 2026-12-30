use crate::spell_field::{
    Landings, cast, enemy, field, healing_times, impacts, setup, skill_timing, step, watch,
};
use crate::support;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn caledo_both_loadouts() {
    for id in ["chess_char_1_20_a", "chess_char_1_20_b"] {
        for index in [1, 0] {
            let mut b = setup(
                support::pack(),
                Some((id, index)),
                &["enemy_1007_slime"; 3],
                3,
                |_| {},
            );
            step(&mut b, 14);
            cast(&mut b);
            step(&mut b, 65);
            let hits = b
                .actors()
                .iter()
                .filter(|a| a.is_enemy() && a.element_gauge("rampage") > 0.)
                .count();
            assert!(hits > 0, "{id} {index}");
            assert_eq!(
                b.actors()[0]
                    .buffs()
                    .iter()
                    .any(|x| x.key == "caledo:s2-convert"),
                index == 1
            );
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn melee_follow_events_keep_one_attack_but_separate_damage() {
    let mut got = Vec::new();
    for (id, k, active) in [
        ("char_010_chen", 1, false),
        ("chess_char_6_14_a", 1, false),
        ("chess_char_5_03_a", 1, false),
        ("chess_char_4_13_a", 1, true),
        ("chess_char_4_19_a", 2, true),
        ("chess_char_4_03_a", 1, true),
        ("chess_char_1_20_a", 1, false),
    ] {
        let times = impacts(id, k, active);
        got.push(times);
    }
    assert_eq!(
        got,
        [
            vec![23, 33, 54, 69], // Chen: the opening is played only once
            vec![16, 24, 55, 63],
            vec![15, 18, 47, 50, 79, 82],
            vec![99, 107, 144, 152],
            vec![96, 101], // 焰尾 S3: the new mode's attack is ready at once
            vec![99, 101, 135, 137],
            vec![17, 66], // single-hit control
        ]
    );
    let mut b = field("chess_char_6_14_a", 1);
    watch(&mut b);
    step(&mut b, 5);
    assert!(b.status(enemy(&b), 0, simcore_model::combat::Status::Stun, 1.));
    step(&mut b, 10);
    assert_eq!(b.content().get::<Landings>().unwrap().0, [16]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn selectable_groups_use_the_child_attack_timestamp() {
    let mut actual = vec![];
    for (id, k) in [
        ("chess_char_6_16_a", 1),
        ("chess_char_5_24_a", 0),
        ("chess_char_4_04_a", 0),
    ] {
        let b = field(id, k);
        actual.push(
            b.actors()[0]
                .unit_content()
                .unwrap()
                .attack_windup
                .as_ref()
                .and_then(|w| w.default)
                .and_then(|t| t.event),
        );
    }
    assert_eq!(actual, [Some(11. / 30.), Some(0.6), Some(0.3)]);
    let times = impacts("chess_char_6_16_a", 1, false);
    assert_eq!(times, [15, 51]);
    let times = impacts("chess_char_5_24_a", 0, false);
    assert_eq!(times, [18, 50, 82]);
    let b = field("char_1052_kalts2", 1);
    let w = b.actors()[0]
        .unit_content()
        .unwrap()
        .attack_windup
        .as_ref()
        .unwrap();
    assert_eq!(
        w.skills
            .iter()
            .find(|t| t.0 == "skchr_kalts2_2")
            .unwrap()
            .1
            .unwrap()
            .event,
        Some(16. / 30.)
    );
    assert_eq!(w.default.unwrap().event, Some(0.6));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn replacement_sp_waits_for_playback_but_not_for_registration() {
    let mut times = Vec::new();
    for (id, index) in [("4_18_b", 0), ("3_13_b", 0), ("5_06_b", 0), ("4_01_b", 1)] {
        let mut b = field(&format!("chess_char_{id}"), index);
        for _ in 0..1200 {
            if b.actors()[0].active {
                break;
            }
            step(&mut b, 1);
        }
        let actor = &b.actors()[0];
        assert!(actor.active, "{id}");
        let sp = actor.skill_points();
        crate::spell_field::probe_sp_unlock(&mut b);
        let first = (1..=80).find(|_| {
            step(&mut b, 1);
            b.actors()[0].skill_points() > sp + 1e-6
        });
        times.push((id, sp, first));
    }
    assert_eq!(
        times.iter().map(|x| x.2.unwrap_or(0)).collect::<Vec<_>>(),
        [49, 33, 55, 31],
        "{times:?}"
    );
    // Ebenholz may gain SP after paying for the next attack but before it starts.
    assert!(times[3].1 > 0.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn flight_uses_the_attack_phase_and_keeps_the_ground_windup() {
    let unit = "char_1015_aglna2";
    // Measure release, independently of the projectile's subsequent flight.
    #[derive(Debug, Default)]
    struct First(Option<u32>);
    // Active: the 30-frame take-off comes before the S3 attack mode's windup.
    for (active, expected) in [(false, 16), (true, 126)] {
        let mut b = setup(
            support::pack(),
            Some((unit, 2)),
            &["enemy_1007_slime"],
            4,
            |_| {},
        );
        if active {
            step(&mut b, 80);
            cast(&mut b);
        }
        b.hooks_mut().on_attack.on(0, false, |b, i, _, _, _| {
            if i == 0 {
                let now = (b.time() * 30.).round() as u32;
                b.content_mut()
                    .get_or_default::<First>()
                    .0
                    .get_or_insert(now);
            }
        });
        step(&mut b, 60);
        assert_eq!(b.content().get::<First>().unwrap().0, Some(expected));
    }
    for (index, event) in [(0, 0.5), (1, 10. / 30.), (2, 0.5)] {
        let atk = skill_timing(unit, index).unwrap();
        assert_eq!(atk.event, Some(event));
        assert_eq!(atk.select, 1);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hoshiguma_second_skill_separates_three_contacts_from_the_shield_pulse() {
    let mut b = field("char_1044_hsgma2", 1);
    #[derive(Debug, Default)]
    struct Contacts {
        shield: Vec<u32>,
        strikes: Vec<u32>,
    }
    b.hooks_mut().on_damage_landing.on(0, false, |b, j, d, _| {
        if d.source == Some(0) && b.actors()[j].is_enemy() && b.actors()[0].active {
            let frame = (b.time() * 30.).round() as u32;
            let hits = b.content_mut().get_or_default::<Contacts>();
            if d.tags.contains(&"hsgma2:shield") {
                hits.shield.push(frame);
            } else {
                hits.strikes.push(frame);
            }
        }
    });
    step(&mut b, 465);
    let hits = b.content().get::<Contacts>().unwrap();
    assert_eq!(hits.shield, [404, 419, 434, 449, 464]);
    assert_eq!(hits.strikes, [447, 452, 457]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lessing_uses_two_events_only_during_the_duel() {
    let mut b = field("char_4011_lessng", 1);
    watch(&mut b);
    step(&mut b, 570);
    let hits = &b.content().get::<Landings>().unwrap().0;
    assert_eq!(&hits[hits.len() - 3..], &[508, 516, 554]);
    assert_eq!(impacts("char_4011_lessng", 1, false)[..2], [13, 21]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn misery_waits_for_the_random_child_attack_and_keeps_the_same_period() {
    assert_eq!(&impacts("char_615_acspec", 2, false)[..3], &[13, 41, 69]);
    assert_eq!(&impacts("chess_char_2_06_a", 1, false)[..2], &[15, 21]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn horn_plays_the_selected_child_before_firing() {
    let mut times = vec![];
    for k in [0, 1, 2] {
        let mut b = field("char_4039_horn", k);
        watch(&mut b);
        step(&mut b, 66);
        if k > 0 {
            cast(&mut b);
        }
        step(&mut b, 214);
        times.push(b.content().get::<Landings>().unwrap().0.clone());
    }
    assert_eq!(times, [vec![194, 281], vec![195, 280], vec![195, 244, 293]]);
    let b = field("char_4039_horn", 0);
    let w = b.actors()[0]
        .unit_content()
        .unwrap()
        .attack_windup
        .as_ref()
        .unwrap();
    assert_eq!(w.default.unwrap().t, 1.2);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ifrit_strikes_after_a_fixed_pre_delay() {
    let mut b = field("char_134_ifrit", 1);
    watch(&mut b);
    step(&mut b, 300);
    assert_eq!(
        &b.content().get::<Landings>().unwrap().0[..3],
        &[14, 102, 217]
    );
    let t = skill_timing("char_134_ifrit", 1).unwrap();
    assert_eq!(
        t.strike_ticks(simcore_engine::engine::Frame::FIELD, 0.9, 1.),
        38
    );
    assert_eq!(
        t.strike_ticks(simcore_engine::engine::Frame::FIELD, 2.9, 1.),
        38
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn leizi_third_skill_splashes_only_within_the_attack_selector() {
    for (gap, expected) in [(1.2, 2), (1.3, 1)] {
        let mut b = setup(
            support::pack(),
            Some(("char_1043_leizi2", 2)),
            // A soul has a 0.25-tile collider, so a one-tile splash reaches 1.25.
            &["enemy_1428_lrsoul"; 2],
            4,
            |_| {},
        );
        step(&mut b, 14);
        let first = enemy(&b);
        b.actor_mut(first).set_position((4., 9.));
        b.actor_mut(first + 1).set_position((4. + gap, 9.));
        b.content_mut().insert(Landings::default());
        b.hooks_mut().on_damage_landing.on(0, false, |b, _, d, _| {
            if d.source == Some(0) && d.is_attack() {
                let frame = (b.time() * 30.).round() as u32;
                b.content_mut().get_or_default::<Landings>().0.push(frame);
            }
        });
        cast(&mut b);
        step(&mut b, 45);
        let hits = &b.content().get::<Landings>().unwrap().0;
        assert_eq!(hits.len(), expected, "gap={gap}: {hits:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn leizi_landing_finishes_before_the_loop_starts() {
    let unit = "char_1043_leizi2";
    for (index, event) in [(2, 0.4), (1, 13. / 30.)] {
        let mut b = field(unit, index);
        #[derive(Default, Debug)]
        struct Releases(Vec<u32>);
        b.hooks_mut().on_attack.on(0, false, |b, i, _, _, _| {
            if i == 0 {
                let now = (b.time() * 30.).round() as u32;
                b.content_mut().get_or_default::<Releases>().0.push(now);
            }
        });
        cast(&mut b);
        step(&mut b, 135);
        let releases = &b.content().get::<Releases>().unwrap().0;
        assert!(releases[0] >= 14 + 15 + 12, "{index} {releases:?}");
        let t = skill_timing(unit, index).unwrap();
        assert_eq!(t.event, Some(event));
        assert_eq!(
            releases[0],
            if index == 2 { 42 } else { 43 },
            "{index} {releases:?}"
        );
        assert_eq!(
            releases[0],
            14 + 15
                + t.strike_ticks(
                    simcore_engine::engine::Frame::FIELD,
                    b.actors()[0].interval(),
                    1.
                )
        );
        assert_eq!(releases[1] - releases[0], if index == 2 { 88 } else { 36 });
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn thumpy_push_mode_waits_for_its_own_melee_event() {
    let mut b = setup(
        support::pack(),
        Some(("char_4235_thumpy", 0)),
        &["enemy_1007_slime"; 2],
        3,
        |_| {},
    );
    watch(&mut b);
    step(&mut b, 79);
    cast(&mut b);
    step(&mut b, 45);
    // The two regular swings still strike at 0.3 s. Both blocked
    // enemies take the skill hit at 0.266667 s.
    assert_eq!(b.content().get::<Landings>().unwrap().0, [13, 61, 94, 94]);
}

/// Each of these skills waits for the wind-up of the attack its buff
/// switches to.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn null_skill_attacks_wait_for_their_mode_event() {
    let hits = |id, k, force| impacts(id, k, force);
    // These skills change attack mode, and attack in the new mode, only at a set point of the skill.
    assert_eq!(hits("chess_char_5_07_a", 1, true)[..2], [102, 162]); // Pramanix the Saint S2
    assert_eq!(hits("chess_char_2_09_a", 0, true)[0], 98); // Miss.Christine S1
    // Specter the Unchained S1 waits in the empty mode until the trigger switch.
    assert_eq!(hits("chess_char_4_10_a", 0, true)[0], 123);
    // Passive skills attack in their mode from deployment.
    assert_eq!(hits("chess_char_3_20_a", 1, false), [19, 49, 79]); // Fang the Fire-sharpened S2
    assert_eq!(hits("char_250_phatom", 1, false), [16, 44, 72]); // Phantom S2
    // Neighbouring loadouts keep their normal attacks.
    assert_eq!(hits("chess_char_3_20_a", 0, false), [14, 44, 74]);
    assert_eq!(hits("char_250_phatom", 0, false), [12, 40, 68]);
    assert_eq!(hits("chess_char_2_09_a", 0, false), [20, 68]);
    assert_eq!(hits("chess_char_4_10_a", 0, false), [16, 52]);
    // Harold S2 and Quercus S1/S2 heal on their skill clips.
    assert_eq!(healing_times("chess_char_2_10_a", 1, true), [21, 76]);
    assert_eq!(healing_times("chess_char_1_11_a", 0, true), [14, 62, 110]);
    assert_eq!(healing_times("chess_char_1_11_a", 1, true), [19, 54, 89]);
    assert_eq!(healing_times("chess_char_2_10_a", 1, false), [36]);
}

#[derive(Debug, Default)]
struct TokenKey(&'static str);

fn token_hits(chess: &str, skill: usize, token: &'static str) -> Vec<u32> {
    let mut b = setup(
        support::pack(),
        Some((chess, skill)),
        &["enemy_1007_slime"],
        4,
        |_| {},
    );
    b.content_mut().get_or_default::<TokenKey>().0 = token;
    b.hooks_mut().on_damage_landing.on(0, false, |b, j, d, _| {
        let token = b.content().get::<TokenKey>().map_or("", |k| k.0);
        if let Some(s) = d.source
            && b.actors()[s].key() == token
            && b.actors()[j].is_enemy()
        {
            let frame = (b.time() * 30.).round() as u32;
            b.content_mut().get_or_default::<Landings>().0.push(frame);
        }
    });
    step(&mut b, 200);
    b.content_mut().get_or_default::<Landings>().0.clone()
}

/// The wolves of Vigil and the trash cart of Mitm strike 0.466667 s into their attack.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn summoned_wolves_and_cart_wait_for_their_attack_event() {
    let wolves = token_hits("chess_char_3_14_b", 1, "token_10028_vigil_wolf");
    assert_eq!(&wolves[..4], [17, 17, 55, 55]);
    let cart = token_hits("chess_char_2_17_b", 0, "token_10037_mitm_trshrb");
    assert_eq!(&cart[..3], [18, 57, 96]);
    // The owner's own attacks keep their timing.
    assert_eq!(impacts("chess_char_3_14_b", 1, false), [15, 45, 75]);
}
