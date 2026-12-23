use crate::cast_field::{Impacts, control, open, watch_impacts};
use crate::spell_field::{cast, enemy, field, step};

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn time_lock_starts_on_spell() {
    for stun in [false, true] {
        let mut b = field("char_213_mostma", 1);
        cast(&mut b);
        let j = enemy(&b);
        step(&mut b, 6);
        assert!(!b.actors()[j].flag(simcore_engine::engine::Flag::Stun));
        if stun {
            control(&mut b);
        }
        step(&mut b, 16);
        assert_eq!(
            b.actors()[j].flag(simcore_engine::engine::Flag::Stun),
            !stun
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn roll_heals_only_if_released() {
    for stun in [false, true] {
        let mut b = field("char_311_mudrok", 1);
        b.lose_hp(0, 400., None, &[]);
        let hp = b.actors()[0].hp();
        cast(&mut b);
        step(&mut b, 6);
        assert_eq!(b.actors()[0].hp(), hp);
        if stun {
            control(&mut b);
        }
        step(&mut b, 20);
        assert_eq!(b.actors()[0].hp() > hp, !stun);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ferry_heal_needs_a_strike() {
    for stun in [false, true] {
        let mut b = field("chess_char_1_10_a", 1);
        open(&mut b);
        b.lose_hp(0, 600., None, &[]);
        let hp = b.actors()[0].hp();
        #[derive(Debug)]
        struct Windup;
        b.hooks_mut()
            .on_before_attack_launch
            .on(0, false, |b, i, _, _| {
                if i == 0 {
                    b.content_mut().insert(Windup);
                }
            });
        for _ in 0..70 {
            step(&mut b, 1);
            if b.content().get::<Windup>().is_some() {
                break;
            }
        }
        assert!(b.content().get::<Windup>().is_some());
        assert_eq!(b.actors()[0].hp(), hp);
        if stun {
            control(&mut b);
        }
        step(&mut b, 25);
        assert_eq!(b.actors()[0].hp() > hp, !stun);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn phenxi_waits_for_spell() {
    for stun in [false, true] {
        let mut b = field("char_300_phenxi", 1);
        watch_impacts(&mut b);
        open(&mut b);
        let start = b.time();
        if stun {
            control(&mut b);
        }
        step(&mut b, 85);
        let hits = &b.content().get::<Impacts>().unwrap().0;
        assert_eq!(hits.len(), if stun { 0 } else { 2 }, "{start} {hits:?}");
        if !stun {
            assert!((hits[0] - start) * 30. >= 31., "{start} {hits:?}");
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ray_waits_for_spell() {
    for stun in [false, true] {
        let mut b = field("char_4117_ray", 0);
        watch_impacts(&mut b);
        open(&mut b);
        let start = b.time();
        if stun {
            control(&mut b);
        }
        step(&mut b, 32);
        let hits = &b.content().get::<Impacts>().unwrap().0;
        assert_eq!(hits.len(), if stun { 0 } else { 1 }, "{start} {hits:?}");
        if !stun {
            assert!((hits[0] - start) * 30. >= 14., "{start} {hits:?}");
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn chen_waits_for_spell() {
    for stun in [false, true] {
        let mut b = field("char_010_chen", 1);
        watch_impacts(&mut b);
        open(&mut b);
        let start = b.time();
        if stun {
            control(&mut b);
        }
        step(&mut b, 32);
        let hits = &b.content().get::<Impacts>().unwrap().0;
        assert_eq!(hits.len(), if stun { 0 } else { 2 }, "{start} {hits:?}");
        if !stun {
            assert!((hits[0] - start) * 30. >= 14., "{start} {hits:?}");
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn snhunt_waits_for_spell() {
    for stun in [false, true] {
        let mut b = field("chess_char_2_05_a", 1);
        watch_impacts(&mut b);
        open(&mut b);
        let start = b.time();
        if stun {
            control(&mut b);
        }
        step(&mut b, 32);
        let hits = &b.content().get::<Impacts>().unwrap().0;
        assert_eq!(hits.len(), if stun { 0 } else { 2 }, "{start} {hits:?}");
        if !stun {
            assert!((hits[0] - start) * 30. >= 5., "{start} {hits:?}");
            assert!((hits[1] - hits[0]) * 30. >= 5.);
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ulpia_waits_for_spell() {
    for stun in [false, true] {
        let mut b = field("chess_char_5_10_a", 0);
        watch_impacts(&mut b);
        open(&mut b);
        let start = b.time();
        if stun {
            control(&mut b);
        }
        step(&mut b, 62);
        let hits = &b.content().get::<Impacts>().unwrap().0;
        assert_eq!(hits.len(), if stun { 0 } else { 1 }, "{start} {hits:?}");
        if !stun {
            assert!((hits[0] - start) * 30. >= 23., "{start} {hits:?}");
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn fox_fire_requires_a_full_first_period() {
    let mut b = field("chess_char_5_12_a", 2);
    b.lose_hp(0, 400., None, &[]);
    let hp = b.actors()[0].hp();
    cast(&mut b);
    step(&mut b, 26);
    assert_eq!(b.actors()[0].hp(), hp);
    step(&mut b, 11);
    assert!(b.actors()[0].hp() > hp);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn both_flight_modes_finish_takeoff_before_healing() {
    for index in [0, 1] {
        let mut b = field("chess_char_3_06_a", index);
        b.lose_hp(0, 700., None, &[]);
        let hp = b.actors()[0].hp();
        cast(&mut b);
        step(&mut b, 29);
        assert_eq!(b.actors()[0].hp(), hp, "{index}");
        step(&mut b, 60);
        assert!(b.actors()[0].hp() > hp, "{index}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn belt_ticks_sixty_times_after_startup() {
    let mut b = field("char_4235_thumpy", 2);
    watch_impacts(&mut b);
    let start = b.time();
    cast(&mut b);
    let j = enemy(&b);
    for _ in 0..1801 {
        b.actor_mut(j).set_position((4., 9.));
        step(&mut b, 1);
    }
    let ts = &b.content().get::<Impacts>().unwrap().0;
    assert_eq!(ts.len(), 60, "{ts:?}");
    // The spell comes at 0.366667 s (11 frames); the first tick may follow up to 6 frames later.
    assert!((11..=17).contains(&(((ts[0] - start) * 30.).round() as i32)));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn belt_starts_a_new_period_for_each_entrant() {
    for reenter in [false, true] {
        let mut b = field("char_4235_thumpy", 2);
        let j = enemy(&b);
        watch_impacts(&mut b);
        cast(&mut b);
        for _ in 0..23 {
            b.actor_mut(j).set_position((4., 9.));
            step(&mut b, 1);
        }
        assert_eq!(b.content().get::<Impacts>().unwrap().0.len(), 1);
        for _ in 0..5 {
            b.actor_mut(j)
                .set_position(if reenter { (9., 5.) } else { (4., 9.) });
            step(&mut b, 1);
        }
        for _ in 0..36 {
            b.actor_mut(j).set_position((4., 9.));
            step(&mut b, 1);
        }
        let times = &b.content().get::<Impacts>().unwrap().0;
        assert_eq!(times.len(), if reenter { 3 } else { 2 }, "{times:?}");
        if reenter {
            assert!((times[1] - times[0]) * 30. < 21.);
        }
        assert!(((times[times.len() - 1] - times[times.len() - 2]) - 1.).abs() < 1e-6);
    }
}
