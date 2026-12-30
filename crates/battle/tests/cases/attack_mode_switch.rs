use crate::cast_field::{Impacts, control, open, watch_impacts};
use crate::spell_field::{Landings, cast, enemy, field, impacts, setup, skill_timing, step, watch};
use crate::support;
use simcore_model::combat::DamageType;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn switched_modes_wait_before_attacking() {
    for (chess, k, evt) in [
        ("char_4080_lin", 2, 10. / 30.),
        ("chess_char_3_02_a", 1, 10. / 30.),
        ("chess_char_3_02_a", 2, 10. / 30.),
        ("chess_char_6_04_a", 1, 0.4),
        ("chess_char_6_04_a", 2, 13. / 30.),
    ] {
        assert_eq!(
            skill_timing(chess, k).and_then(|x| x.event),
            Some(evt),
            "{chess}"
        );
    }
    assert_eq!(impacts("char_4080_lin", 2, true)[0], 100);
    assert_eq!(impacts("chess_char_3_02_a", 1, true)[0], 91);
    assert_eq!(impacts("chess_char_6_04_a", 0, false)[0], 15);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn additional_swings_are_exported_for_skill_attacks_and_replacements() {
    let mut times = Vec::new();
    for (id, k) in [
        ("char_222_bpipe", 2),
        ("char_1050_chen3", 0),
        ("char_1050_chen3", 2),
        ("char_1033_swire2", 2),
    ] {
        times.push(impacts(id, k, true));
    }
    let mut b = field("chess_char_5_13_b", 0);
    watch(&mut b);
    for _ in 0..240 {
        if b.actors()[0].active {
            break;
        }
        step(&mut b, 1);
    }
    assert!(b.actors()[0].active);
    let start = (b.time() * 30.).round() as u32 - 1;
    b.content_mut().get_or_default::<Landings>().0.clear();
    step(&mut b, 18);
    times.push(
        b.content()
            .get::<Landings>()
            .unwrap()
            .0
            .iter()
            .map(|t| t - start)
            .collect(),
    );
    assert_eq!(times[4], [7, 12], "{times:?}");
    // The hit times in each skill's attack animation, scaled by its playback rate k, set the
    // gaps of the first swing (a hit lands on the first frame past its time):
    // Bagpipe S3 0.467/0.567/0.667 at k 1 -> 3, 3; Chen S1 0.433/0.667 at
    // k 0.865 -> 6; Chen S3 (after its opening hit) 0.533/0.6/0.667 -> 2, 2;
    // Swire the Elegant Wit S3 0.233/0.5 at k 1 -> 8 (frames 8 and 16).
    let gaps = |t: &[u32], from: usize, n: usize| {
        t[from..=from + n]
            .windows(2)
            .map(|w| w[1] - w[0])
            .collect::<Vec<_>>()
    };
    assert_eq!(gaps(&times[0], 0, 2), [3, 3], "{times:?}");
    assert_eq!(gaps(&times[1], 0, 1), [6], "{times:?}");
    assert_eq!(gaps(&times[2], 1, 2), [2, 2], "{times:?}");
    assert_eq!(gaps(&times[3], 0, 1), [8], "{times:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn replacement_attacks_reselect_only_when_their_ability_requires_it() {
    // Pepe's first target dies in the wind-up. Her spell searches again.
    let mut b = setup(
        support::pack(),
        Some(("chess_char_5_06_b", 0)),
        &["enemy_1007_slime"; 2],
        4,
        |_| {},
    );
    watch(&mut b);
    for _ in 0..500 {
        step(&mut b, 1);
        if b.actors()[0].active {
            break;
        }
    }
    assert!(b.actors()[0].active);
    let j = enemy(&b);
    b.deal_damage(j, crate::support::ordinary_damage(Some(0), DamageType::True, 20_000_000.));
    b.content_mut().get_or_default::<Landings>().0.clear();
    step(&mut b, 28);
    assert!(!b.content().get::<Landings>().unwrap().0.is_empty());
    for chess in [
        "6_01", "6_17", "5_15", "5_16", "2_07", "5_06", "3_04", "4_21", "2_15", "2_05",
    ] {
        assert_eq!(
            skill_timing(&format!("chess_char_{chess}_b"), 0)
                .unwrap()
                .select,
            1,
            "{chess}"
        );
    }
    assert_eq!(skill_timing("chess_char_4_18_b", 0).unwrap().select, 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lin_toggle_waits_for_the_new_attack_after_the_switch() {
    // Force after step 80. At F11 we switch, then play 0.4s before damage.
    assert_eq!(impacts("char_4080_lin", 0, true), [104]);
    assert_eq!(impacts("char_4080_lin", 2, true)[0], 100);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn final_slash_does_not_release_sp_until_the_following_animation_ends() {
    let mut b = field("chess_char_6_14_b", 2);
    watch(&mut b);
    while !b.actors()[0].active && b.time() < 30. {
        step(&mut b, 1);
    }
    let at = (b.time() * 30.).round() as u32;
    assert!(b.actors()[0].active);
    step(&mut b, 121);
    crate::spell_field::probe_sp_unlock(&mut b);
    let hits = &b.content().get::<Landings>().unwrap().0;
    assert_eq!(hits.last(), Some(&(at + 89)));
    assert!(b.actors()[0].in_skill_state());
    assert_eq!(b.actors()[0].skill_points(), 0.);
    step(&mut b, 20);
    assert_eq!(b.actors()[0].skill_points(), 0.);
    step(&mut b, 4);
    assert!(!b.actors()[0].in_skill_state());
    assert!(b.actors()[0].skill_points() > 0.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn nasti_switches_to_attack_time_selection_for_her_own_aura() {
    // Second enemy enters range after the swing begins. No earlier enemy is lost.
    let mut b = setup(
        support::pack(),
        Some(("char_4212_nasti", 0)),
        &["enemy_1007_slime"; 2],
        4,
        |_| {},
    );
    step(&mut b, 79);
    let j = b
        .actors()
        .iter()
        .rposition(|a| a.is_enemy() && a.alive)
        .unwrap();
    b.actor_mut(j).set_position((8., 9.));
    cast(&mut b);
    watch(&mut b);
    step(&mut b, 52);
    assert!(b.actors()[0].active);
    b.actor_mut(j).set_position((4., 9.));
    step(&mut b, 15);
    assert_eq!(b.content().get::<Landings>().unwrap().0, [139, 139]);
    assert_eq!(skill_timing("char_4212_nasti", 0).unwrap().select, 1);
    assert_eq!(impacts("char_4212_nasti", 0, false)[..2], [17, 62]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn toggles_choose_combat_and_boomerang_modes_instead_of_normal_attacks() {
    let silver = "char_172_svrash";
    let narant = "char_4138_narant";
    assert_eq!(impacts(silver, 1, false), [25, 64]);
    assert_eq!(impacts(narant, 0, false), [22, 52, 82]);
    assert_eq!(
        [impacts(silver, 1, true)[0], impacts(narant, 0, true)[0]],
        // Opening the skill changes the mode, whose attack is ready at once.
        [102, 94]
    );
}

/// Angelina (Ascension) S1 and S3 first play a 1.0 s take-off, then switch to
/// the skill's attack and wait for its wind-up. Take-off does not wait for the
/// slime, which spawns three frames later. Release and projectile arrival are
/// measured separately.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn angelina_takes_off_before_her_first_s1_and_s3_shots() {
    #[derive(Debug, Default)]
    struct Shots(Vec<u32>);
    let shots = |index: usize, force: bool| {
        let mut b = setup(
            support::pack(),
            Some(("char_1015_aglna2", index)),
            &["enemy_1007_slime"],
            4,
            |_| {},
        );
        b.hooks_mut().on_attack.on(0, false, |b, i, _, _, _| {
            if i == 0 {
                let now = (b.time() * 30.).round() as u32;
                b.content_mut().get_or_default::<Shots>().0.push(now);
            }
        });
        if force {
            step(&mut b, 80);
            cast(&mut b);
            b.content_mut().get_or_default::<Shots>().0.clear();
        }
        watch(&mut b);
        step(&mut b, 85);
        let fired = b.content().get::<Shots>().unwrap().0.clone();
        assert_eq!(b.content().get::<Landings>().unwrap().0[0], fired[0] + 3);
        fired
    };
    assert_eq!(shots(0, false)[0], 46);
    // Cast on 80, 46 frames before the first shot.
    assert_eq!(shots(2, true)[0], 126);
    // S2's ground attacks before its cast keep their timing.
    assert_eq!(shots(1, false), [16, 61]);
}

/// Take-off needs no target for either skill.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn angelina_takes_off_even_on_an_empty_lane() {
    for index in [0, 2] {
        let mut b = setup(
            support::pack(),
            Some(("char_1015_aglna2", index)),
            &["enemy_1007_slime"],
            9,
            |_| {},
        );
        step(&mut b, 80);
        if index == 2 {
            cast(&mut b);
        }
        step(&mut b, 55);
        assert!(b.actors()[0].active);
        assert!(b.targets_filtered(0, false, true, false).is_empty());
        let j = enemy(&b);
        b.actor_mut(j).set_position((4., 9.));
        watch(&mut b);
        step(&mut b, 26);
        assert!(
            b.content()
                .get::<Landings>()
                .is_some_and(|l| !l.0.is_empty()),
            "skill {}",
            index + 1
        );
    }
}

/// Switching to either Diamante mode detaches the normal attack. An unissued shot
/// is interrupted, but a projectile already in flight still arrives.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn diamante_switches_to_the_two_target_attack_without_finishing_the_old_windup() {
    #[derive(Debug, Default)]
    struct Fired(Vec<(u32, bool, usize)>);
    for (index, before_release) in [(1, true), (1, false), (0, true)] {
        let mut b = setup(
            support::pack(),
            Some(("chess_char_2_01_b", index)),
            &["enemy_1007_slime"; 2],
            4,
            |_| {},
        );
        b.hooks_mut()
            .on_attack
            .on(0, false, |b, i, targets, skill, _| {
                if i == 0 {
                    let t = (b.time() * 30.).round() as u32;
                    b.content_mut()
                        .get_or_default::<Fired>()
                        .0
                        .push((t, skill, targets.len()));
                }
            });
        watch(&mut b);
        step(&mut b, 14);
        if !before_release {
            for _ in 0..20 {
                step(&mut b, 1);
                if b.content().get::<Fired>().is_some() {
                    break;
                }
            }
            assert!(b.content().get::<Landings>().is_none());
        }
        cast(&mut b);
        let start = (b.time() * 30.).round() as u32;
        step(&mut b, 23);
        let shots = &b.content().get::<Fired>().unwrap().0;
        let hits = &b.content().get::<Landings>().unwrap().0;
        let launched = usize::from(!before_release);
        assert_eq!(shots.len(), launched + 1);
        let (time, skill, count) = shots[launched];
        if index == 1 {
            assert!(skill);
            assert_eq!(count, 2);
            assert!((8..=11).contains(&(time - start)), "{shots:?}");
        } else {
            assert_eq!(count, 1);
            assert!((18..=20).contains(&(time - start)), "{shots:?}");
        }
        assert_eq!(hits.len(), launched + count);
        // Gold S2/S1 at skill level 7, without the cost reduction from Sunt.
        let duration = if index == 1 { 1050 } else { 600 };
        crate::spell_field::probe_sp_unlock(&mut b);
        step(&mut b, duration - 24);
        assert!(b.actors()[0].active);
        assert_eq!(b.actors()[0].skill_points(), 0.);
        step(&mut b, 1);
        assert!(!b.actors()[0].active);
        assert_eq!(b.actors()[0].skill_points(), 0.);
        step(&mut b, 1);
        assert!(b.actors()[0].skill_points() >= 1.);
        step(&mut b, 22);
        let shots = &b.content().get::<Fired>().unwrap().0;
        let after: Vec<_> = shots
            .iter()
            .filter(|s| s.0 >= start + duration as u32)
            .collect();

        assert_eq!(after.len(), 1);
        assert!((18..=20).contains(&(after[0].0 - start - duration as u32)));
        assert!(!after[0].1);
        assert_eq!(after[0].2, 1);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn final_attack_disables_regular_attacks() {
    let mut b = field("chess_char_3_01_a", 1);
    cast(&mut b);
    #[derive(Debug, Default)]
    struct Times(Vec<f64>);
    let start = b.time();
    b.hooks_mut().on_attack.on(0, false, |b, i, _, _, _| {
        if i == 0 {
            let now = b.time();
            b.content_mut().get_or_default::<Times>().0.push(now);
        }
    });
    step(&mut b, 599);
    let ts = &b.content().get::<Times>().unwrap().0;
    assert!(ts.len() > 4);
    assert!(ts.last().unwrap() - start < 18.6, "{start} {ts:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ready_cooldown_must_not_clip_a_running_attack() {
    for reset in [true, false] {
        let mut b = field("char_1041_angel2", 2);
        cast(&mut b);
        #[derive(Debug, Default)]
        struct Shots(usize);
        b.hooks_mut().on_attack.on(0, false, |b, i, _, skill, _| {
            if i == 0 && skill {
                b.content_mut().get_or_default::<Shots>().0 += 1;
            }
        });
        for _ in 0..180 {
            step(&mut b, 1);
            if b.content().get::<Shots>().is_some() {
                break;
            }
        }
        assert!(b.actors()[0].active);
        watch_impacts(&mut b);
        if reset {
            b.actor_mut(0).reset_attack_cooldown();
        }
        step(&mut b, 15);
        let ts = &b.content().get::<Impacts>().unwrap().0;
        assert_eq!(ts.len(), 5, "{ts:?}");
        assert_eq!(b.content().get::<Shots>().unwrap().0, 1);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mode_change_discards_an_old_attack() {
    for (id, index, interrupt) in [
        ("chess_char_6_17_a", 1, false),
        ("chess_char_4_18_a", 1, false),
        ("chess_char_2_09_a", 1, true),
        ("chess_char_2_01_a", 1, true),
    ] {
        let mut b = field(id, index);
        for _ in 0..70 {
            if b.actors()[0].in_attack_state(b.time()) {
                break;
            }
            step(&mut b, 1);
        }
        assert!(b.actors()[0].in_attack_state(b.time()), "{id}");
        #[derive(Debug)]
        struct Ended;
        b.hooks_mut().on_attack_end.on(0, false, |b, i| {
            if i == 0 {
                b.content_mut().insert(Ended);
            }
        });
        cast(&mut b);
        assert!(!b.actors()[0].in_attack_state(b.time()), "{id}");
        assert_eq!(b.content().get::<Ended>().is_some(), interrupt, "{id}");
        assert!(b.actors()[0].attack_cooldown() <= 0.);
    }
}

#[test]
fn restoring_the_default_can_mean_a_nonzero_slot() {
    use simcore_model::skill_cast_state::skill_modes;
    assert_eq!(skill_modes("skchr_aglina_2"), Some((3, Some(1))));
    assert_eq!(skill_modes("skchr_aglina_3"), Some((4, Some(1))));
    assert_eq!(skill_modes("skchr_mgllan_1"), Some((2, Some(1))));
    assert_eq!(skill_modes("skchr_kaitou_2"), Some((2, Some(0))));
    assert_eq!(skill_modes("skchr_ctrail_1"), Some((1, Some(3))));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_wrapped_passive_buff_can_leave_the_idle_mode() {
    for index in [1, 2] {
        let mut b = field("chess_char_4_13_a", index);
        step(&mut b, 40);
        let j = enemy(&b);
        let hp = b.actors()[j].hp();
        assert_eq!(hp, 10_000_000.);
        cast(&mut b);
        step(&mut b, 70);
        assert!(b.actors()[j].hp() < hp, "{index}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn alternate_buffs_only_share_an_unconditional_mode() {
    let mut b = field("chess_char_5_04_a", 2);
    for _ in 0..80 {
        if b.actors()[0].in_attack_state(b.time()) {
            break;
        }
        step(&mut b, 1);
    }
    assert!(b.actors()[0].in_attack_state(b.time()));
    cast(&mut b);
    assert!(b.actors()[0].active);
    assert!(b.actors()[0].attack_cooldown() <= 0.);
    assert!(!b.actors()[0].in_attack_state(b.time()));
    assert_eq!(
        simcore_model::skill_cast_state::skill_modes("skchr_buildr_2"),
        Some((1, Some(0)))
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn attack_mode_switch_waits_for_spell_pre_delay() {
    let mut b = field("char_1041_angel2", 0);
    b.actor_mut(0).set_attack_timing(3., None);
    cast(&mut b);
    assert!(b.actors()[0].spell_pending());
    step(&mut b, 8);
    assert!(b.actors()[0].attack_cooldown() > 2.);
    step(&mut b, 4);
    assert!(!b.actors()[0].spell_pending());
    assert!(b.actors()[0].attack_cooldown() < 2.);
    // A regular shot already winding up can still fire without using ammo.
    let mut b = setup(
        support::pack(),
        Some(("char_1041_angel2", 0)),
        &["enemy_1007_slime"],
        4,
        |_| {},
    );
    step(&mut b, 10);
    assert!(b.actors()[0].in_attack_state(b.time()));
    cast(&mut b);
    let ammo = b.actors()[0].skill_rounds();
    #[derive(Debug, Default)]
    struct Fired;
    b.hooks_mut().on_attack.on(0, false, |b, i, _, skill, _| {
        if i == 0 {
            assert!(!skill);
            b.content_mut().insert(Fired);
        }
    });
    step(&mut b, 8);
    assert!(b.content().get::<Fired>().is_some());
    assert_eq!(b.actors()[0].skill_rounds(), ammo);
    // Harold's skill has a wind-up too, but the attack does not wait for it.
    let mut b = field("chess_char_2_10_a", 1);
    b.actor_mut(0).set_attack_timing(3., None);
    cast(&mut b);
    step(&mut b, 7);
    assert!(!b.actors()[0].active && b.actors()[0].attack_cooldown() > 2.);
    open(&mut b);
    assert!(!b.actors()[0].spell_pending());
    assert!(b.actors()[0].attack_cooldown() < 2.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn first_sequence_enters_the_skill_attack_mode() {
    let mut missed = vec![];
    for (id, idx, key) in [
        ("chess_char_3_23_a", 1, "kazema_2"),
        ("chess_char_5_26_a", 1, "amiya3_2"),
        ("char_1050_chen3", 2, "chen3_3"),
    ] {
        let mut b = field(id, idx);
        assert_eq!(
            b.actors()[0].skill_definition().unwrap().id,
            format!("skchr_{key}")
        );
        b.actor_mut(0).set_attack_timing(4., None);
        cast(&mut b);
        open(&mut b);
        if b.actors()[0].attack_cooldown() >= 3. {
            missed.push(id);
        }
    }
    for (key, modes) in [
        ("skchr_qiubai_2", Some((1, Some(0)))),
        ("skchr_mudrok_3", Some((1, Some(0)))),
        ("skchr_ines_3", None),
    ] {
        assert_eq!(simcore_model::skill_cast_state::skill_modes(key), modes, "{key}");
    }
    assert!(missed.is_empty(), "{missed:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cast_buff_switches_on_entry_and_removal() {
    let mut b = field("char_4229_aphris", 1);
    b.actor_mut(0).set_attack_timing(4., None);
    cast(&mut b);
    open(&mut b);
    assert!(b.actors()[0].attack_cooldown() < 2.);
    step(&mut b, 10);
    b.actor_mut(0).set_attack_timing(4., None);
    control(&mut b);
    step(&mut b, 3);
    assert!(!b.actors()[0].active);
    assert!(b.actors()[0].attack_cooldown() < 2.);
    assert_eq!(simcore_model::skill_cast_state::skill_modes("skchr_aphris_3"), Some((0, Some(0))));
}
