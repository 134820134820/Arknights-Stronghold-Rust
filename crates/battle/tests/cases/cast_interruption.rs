use crate::cast_field::{Impacts, control, open, watch_impacts};
use crate::spell_field::{cast, enemy, field, setup, step};
use crate::support;
use simcore_model::combat::Status;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn interrupted_replacement_cannot_reappear_when_stun_expires() {
    for id in ["char_010_chen", "chess_char_6_14_a"] {
        for stun in [false, true] {
            let mut b = field(id, 0);
            open(&mut b);
            let j = enemy(&b);
            let hp = b.actors()[j].hp();
            if stun {
                control(&mut b);
            }
            step(&mut b, 30);
            assert_eq!(b.actors()[j].hp() == hp, stun);
            if stun {
                // Observe the first attack after the 60-frame stun directly.
                #[derive(Default, Debug)]
                struct Wake(Vec<(f64, bool)>);
                b.hooks_mut().on_attack.on(0, false, |b, i, _, skill, _| {
                    if i == 0 {
                        let now = b.time();
                        b.content_mut()
                            .get_or_default::<Wake>()
                            .0
                            .push((now, skill));
                    }
                });
                let halfway = b.time();
                for _ in 0..150 {
                    step(&mut b, 1);
                    if b.content().get::<Wake>().is_some() {
                        break;
                    }
                }
                let shots = &b.content().get::<Wake>().expect("no attack after waking").0;
                assert!(shots[0].0 - halfway > 0.9 && !shots[0].1, "{id} {shots:?}");
            }
            assert!(!b.actors()[0].active, "{id} stun={stun}");
            assert_eq!(b.actors()[0].skill_casts(), 1);
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn replacement_spells_are_cancelled_before_their_event() {
    for (id, index) in [
        ("chess_char_4_17_a", 1),
        ("chess_char_4_01_a", 1),
        ("chess_char_6_01_a", 0),
        ("chess_char_2_15_a", 0),
    ] {
        for stun in [false, true] {
            let mut b = field(id, index);
            #[derive(Default, Debug)]
            struct Spells(usize);
            b.hooks_mut().on_skill_spell.on(0, false, |b, i, _| {
                if i == 0 {
                    b.content_mut().get_or_default::<Spells>().0 += 1;
                }
            });
            open(&mut b);
            assert!(b.actors()[0].spell_pending(), "{id}");
            if stun {
                control(&mut b);
            }
            step(&mut b, 26);
            assert_eq!(
                b.content().get::<Spells>().map_or(0, |s| s.0),
                usize::from(!stun),
                "{id}"
            );
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn missed_replacement_ends_and_only_target_dead_refunds() {
    let mut actual = vec![];
    for id in [
        "chess_char_6_14_a",
        "chess_char_2_05_a",
        "chess_char_5_15_a",
        "chess_char_6_17_a",
        "chess_char_5_06_a",
        "chess_char_4_03_a",
        "chess_char_4_21_a",
    ] {
        let mut b = setup(
            support::pack(),
            Some((id, 0)),
            &["enemy_1007_slime"; 2],
            4,
            |_| {},
        );
        step(&mut b, 14);
        let j = enemy(&b);
        let far = b.actors().iter().rposition(|a| a.is_enemy()).unwrap();
        b.actor_mut(far).set_position((9., 9.));
        open(&mut b);
        let before = b.actors()[0].skill_points();
        b.lose_hp(j, 20_000_000., None, &[]);
        step(&mut b, 36);
        let a = &b.actors()[0];
        actual.push((a.active, a.skill_points() - before > 1.5));
    }
    assert_eq!(
        actual,
        [
            (false, false),
            (false, false),
            (false, false),
            (false, false),
            (false, true),
            (false, true),
            (false, true)
        ]
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn channels_stop_after_control_even_after_the_first_spell() {
    let mut kept = vec![];
    for (id, index, delay) in [
        ("char_213_mostma", 1, 21),
        ("chess_char_5_03_a", 2, 5),
        ("char_4229_aphris", 1, 8),
        ("chess_char_5_02_a", 2, 35),
        ("char_136_hsguma", 2, 14),
    ] {
        for stun in [false, true] {
            let mut b = field(id, index);
            open(&mut b);
            step(&mut b, delay);
            let j = enemy(&b);
            let hp = b.actors()[j].hp();
            assert!(b.actors()[0].active, "{id}");
            if stun {
                control(&mut b);
            }
            // Damage already emitted by a hammer can still arrive. Check
            // new hammers separately, including the one after stun expires.
            #[derive(Debug, Default)]
            struct Hammers(u32);
            b.hooks_mut().on_damage_landing.on(0, false, |b, _, d, _| {
                if d.source == Some(0) && d.tags.contains(&"headb2Hammer") {
                    b.content_mut().get_or_default::<Hammers>().0 += 1;
                }
            });
            step(&mut b, 54);
            if stun {
                if b.actors()[0].active || (id != "chess_char_5_02_a" && b.actors()[j].hp() < hp) {
                    kept.push(id);
                }
                if id == "chess_char_5_02_a" {
                    step(&mut b, 90);
                    assert!(b.content().get::<Hammers>().is_none());
                }
            } else {
                assert!(b.actors()[j].hp() < hp, "normal {id}");
            }
        }
    }
    assert!(kept.is_empty(), "{kept:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn transform_immunity_expires_with_hensin() {
    for status in [Status::Stun, Status::Freeze, Status::Silence] {
        let mut b = field("chess_char_4_08_a", 2);
        cast(&mut b);
        let j = enemy(&b);
        step(&mut b, 4);
        assert!(!b.status(j, 0, status, 2.));
        step(&mut b, 50);
        assert!(b.actors()[0].active);
        assert!(b.status(j, 0, status, 2.));
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn snow_interruption_between_bolts() {
    for at in [0, 1, 2, 3, 4, 5, 6, 10] {
        let mut b = field("chess_char_2_05_a", 1);
        #[derive(Debug, Default)]
        struct Counts(usize, usize);
        b.content_mut().insert(Counts::default());
        b.hooks_mut().on_damage_landing.on(0, false, |b, _, d, _| {
            if d.source == Some(0) {
                let out = b.content_mut().get_or_default::<Counts>();
                out.0 += usize::from(d.tags.contains(&"snhunt"));
                out.1 += usize::from(d.tags.contains(&"cloudbeast"));
            }
        });
        open(&mut b);
        if at > 0 {
            for _ in 0..60 {
                if !b.actors()[0].spell_pending() {
                    break;
                }
                step(&mut b, 1);
            }
            assert!(!b.actors()[0].spell_pending());
            step(&mut b, at - 1);
        }
        control(&mut b);
        step(&mut b, 22);
        let c = b.content().get::<Counts>().unwrap();

        assert_eq!(
            (c.0, c.1),
            (
                if at == 0 {
                    0
                } else if at == 10 {
                    2
                } else {
                    1
                },
                1
            ),
            "{at}"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn net_cancelled_in_flight() {
    for stun in [false, true] {
        let mut b = field("chess_char_5_10_a", 0);
        let j = enemy(&b);
        b.actor_mut(j).set_position((5., 9.));
        watch_impacts(&mut b);
        open(&mut b);
        for _ in 0..80 {
            if !b.actors()[0].spell_pending() {
                break;
            }
            step(&mut b, 1);
        }
        assert!(b.actors()[0].in_skill_state() && !b.actors()[0].spell_pending());
        assert!(b.content().get::<Impacts>().unwrap().0.is_empty());
        let mut ids = Vec::new();
        b.edit_projectiles(|shot| {
            if shot.source == Some(0) && shot.target == Some(j) {
                ids.push(shot.id);
            }
            true
        });
        assert_eq!(ids.len(), 1);
        let other = b.projectile_from(0, (3., 9.), j, 0.1, false, |_, _, _, _| {});
        if stun {
            control(&mut b);
        }
        step(&mut b, 2);
        let mut live = Vec::new();
        b.edit_projectiles(|shot| {
            live.push(shot.id);
            true
        });
        assert!(live.contains(&other));
        assert_eq!(live.contains(&ids[0]), !stun);
        step(&mut b, 20);
        assert_eq!(
            b.content().get::<Impacts>().unwrap().0.len(),
            usize::from(!stun)
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn channel_roots_come_from_records() {
    for (id, index, channelled) in [
        ("char_017_huang", 2, true),
        ("char_134_ifrit", 2, true),
        ("char_213_mostma", 1, true),
        ("char_4229_aphris", 1, true),
        ("char_136_hsguma", 2, true),
        ("char_134_ifrit", 1, false),
        ("char_010_chen", 1, false),
        ("char_1050_chen3", 1, false),
        ("char_010_chen", 2, true),
        ("chess_char_5_03_a", 2, true),
        ("chess_char_5_02_a", 2, true),
    ] {
        let b = field(id, index);
        assert_eq!(
            b.actors()[0].skill_definition().unwrap().channelled,
            channelled,
            "{id}"
        );
    }
}
