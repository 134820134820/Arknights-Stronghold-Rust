use crate::spell_field::{Landings, cast, enemy, field, impacts, setup, skill_timing, step, watch};
use crate::support;
use simcore_engine::engine::{SkillActivation, SpGainOptions, SpSource};
use simcore_model::combat::DamageType;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn chen_dash_waits_for_the_opening_then_slashes_every_twelve_frames() {
    let mut b = field("char_1050_chen3", 1);
    let j = enemy(&b);
    for _ in 0..1000 {
        if b.actors()[0].active {
            break;
        }
        step(&mut b, 1);
    }
    assert!(b.actors()[0].active);
    let mut times = Vec::new();
    for t in 1..=50 {
        let hp = b.actors()[j].hp();
        step(&mut b, 1);
        if b.actors()[j].hp() < hp {
            times.push(t);
        }
    }
    assert_eq!(times, [17, 29, 41]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skill_modes_belong_to_the_buff_owner_and_keep_normal_attacks_separate() {
    for (chess, k, evt) in [
        ("char_112_siege", 2, 32. / 30.),
        ("char_245_cello", 1, 26. / 30.),
        ("char_2013_cerber", 1, 7. / 30.),
        ("char_2013_cerber", 2, 29. / 30.),
        ("char_017_huang", 1, 0.6),
        ("char_4195_radian", 1, 4. / 30.),
        ("chess_char_4_15_b", 1, 14. / 30.),
        ("char_4212_nasti", 2, 0.5),
        ("char_1035_wisdel", 2, 16. / 30.),
        ("chess_char_5_11_a", 1, 0.3),
    ] {
        assert_eq!(
            skill_timing(chess, k).and_then(|x| x.event),
            Some(evt),
            "{chess}"
        );
    }
    assert_eq!(impacts("char_112_siege", 2, true)[0], 113);
    assert_eq!(impacts("char_017_huang", 1, true)[0], 141);
    assert_eq!(
        field("char_017_huang", 1).actors()[0]
            .unit_content()
            .unwrap()
            .attack_windup
            .as_ref()
            .unwrap()
            .default
            .unwrap()
            .event,
        Some(10. / 30.)
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn fixed_trigger_delays_repeat_the_skill_hit_after_the_scaled_wait() {
    for (chess, gap) in [("chess_char_6_07_b", 12), ("chess_char_6_20_b", 2)] {
        let mut b = field(chess, 0);
        watch(&mut b);
        for _ in 0..800 {
            if b.actors()[0].active {
                break;
            }
            step(&mut b, 1);
        }
        assert!(b.actors()[0].active);
        b.content_mut().get_or_default::<Landings>().0.clear();
        step(&mut b, 36);
        let times = &b.content().get::<Landings>().unwrap().0;
        assert!(
            times.len() >= 2 && times[1] - times[0] == gap,
            "{chess} {times:?}"
        );
    }
    // Varkis's three spells come at fixed points of the clip.
    assert_eq!(
        skill_timing("chess_char_1_10_b", 0).unwrap().follow,
        [Some(0.5), Some(16. / 30.)]
    );
    assert_eq!(
        skill_timing("chess_char_3_25_b", 0).unwrap().follow,
        [Some(16. / 30.), None]
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn grouped_replacements_wait_for_the_child_that_plays_the_attack() {
    let mut observed = Vec::new();
    for (unit, until) in [
        ("char_1035_wisdel", 300),
        ("chess_char_5_11_a", 175),
        ("chess_char_3_12_a", 210),
    ] {
        let mut b = field(unit, 0);
        watch(&mut b);
        step(&mut b, until - 14);
        let hits = &b.content().get::<Landings>().unwrap().0;
        let start = if unit == "char_1035_wisdel" {
            250
        } else if unit == "chess_char_5_11_a" {
            150
        } else {
            180
        };
        observed.push((hits[0], *hits.iter().find(|&&t| t >= start).unwrap()));
    }
    assert_eq!(observed, [(25, 277), (14, 166), (19, 199)]);
    assert_eq!(
        skill_timing("char_4039_horn", 0).unwrap().event,
        Some(11. / 30.)
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gladiia_replacement_waits_for_the_begin_event_of_the_channel() {
    let mut b = field("chess_char_5_09_a", 0);
    watch(&mut b);
    step(&mut b, 235);
    assert_eq!(
        &b.content().get::<Landings>().unwrap().0[..5],
        &[24, 78, 132, 186, 233]
    );
    let t = skill_timing("chess_char_5_09_a", 0).unwrap();
    assert_eq!(
        t.strike_ticks(simcore_engine::engine::Frame::FIELD, 1.8, 1.),
        11
    );
    assert_eq!(
        t.strike_ticks(simcore_engine::engine::Frame::FIELD, 0.9, 1.),
        6
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn zuole_replacement_uses_its_loop_event_when_already_attacking() {
    let mut b = field("char_4121_zuole", 0);
    watch(&mut b);
    step(&mut b, 135);
    assert_eq!(
        &b.content().get::<Landings>().unwrap().0[..4],
        &[21, 54, 90, 125]
    );
    let t = skill_timing("char_4121_zuole", 0).unwrap();
    assert_eq!(t.three.unwrap().begin, 7. / 30.);
    assert_eq!(t.continued().three.unwrap().begin, 0.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ranged_salvos_use_later_events_or_fixed_waits() {
    // The three shots leave at 0.066667, 0.233333 and 0.4 s. At this attack speed
    // each follow-up launches five frames after the previous one.
    let grey = "chess_char_1_07_a";
    let storm = "char_611_acnipe";
    for (id, slot, expected) in [
        (grey, 1, vec![11, 35, 63, 90, 95, 100]),
        // The high-HP bonus remains attached to the first projectile.
        (storm, 2, vec![24, 54, 101, 101, 105]),
    ] {
        let mut b = setup(
            support::pack(),
            Some((id, slot)),
            &["enemy_1007_slime"],
            4,
            |_| {},
        );
        watch(&mut b);
        step(&mut b, 80);
        cast(&mut b);
        step(&mut b, 37);
        assert_eq!(b.content().get::<Landings>().unwrap().0, expected, "{id}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn replacement_volley_staggers_the_second_arrow_and_freeze() {
    let mut observed = vec![];
    for id in ["chess_char_1_07_a", "chess_char_4_09_a"] {
        let mut b = setup(
            support::pack(),
            Some((id, 0)),
            &["enemy_1007_slime"],
            4,
            |_| {},
        );
        watch(&mut b);
        step(&mut b, 79);
        b.gain_skill_points(0, 200., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        step(&mut b, 38);
        if id == "chess_char_4_09_a" {
            use simcore_engine::engine::Flag;
            let j = enemy(&b);
            assert!(b.actors()[j].flag(Flag::Cold));
            assert!(!b.actors()[j].flag(Flag::Freeze));
            step(&mut b, 20);
            assert!(b.actors()[j].flag(Flag::Freeze));
        } else {
            step(&mut b, 18);
        }
        observed.push(b.content().get::<Landings>().unwrap().0.clone());
    }
    // GreyThroat's follow-up shots come 0.066667 and 0.266667 s later, scaled by her own attack speed.
    // Gnosis waits 0.2 seconds following the first projectile.
    assert_eq!(
        observed,
        [vec![11, 35, 63, 91, 97, 119], vec![22, 70, 116, 122]]
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn exusiai_uses_the_blackboard_for_three_four_and_five_shots() {
    let mut observed = vec![];
    for n in 0..3 {
        let mut b = setup(
            support::pack(),
            Some(("char_103_angel", n)),
            &["enemy_1007_slime"],
            4,
            |_| {},
        );
        watch(&mut b);
        step(&mut b, 79);
        b.gain_skill_points(0, 200., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        if n == 1 {
            b.activate_ready_skill(0, SkillActivation::StoredCharge);
        }
        step(&mut b, 26);
        observed.push(b.content().get::<Landings>().unwrap().0.clone());
    }
    assert_eq!(
        observed,
        [
            vec![11, 37, 63, 90, 91, 92],
            vec![11, 37, 63, 88, 89, 90, 91],
            // her third skill does not wait for an attack
            vec![11, 37, 63, 88, 89, 90, 91, 92]
        ]
    );
}

/// Archetto S3 takes its two targets before the first arrow only. With three enemies, the first arrow
/// hits two; one of them dies, and the later arrows still go to the survivor alone.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn archet_three_arrows_keep_the_first_spell_targets() {
    #[derive(Debug, Default)]
    struct Hits(Vec<(u32, usize)>);
    let id = "chess_char_3_16_a";
    assert_eq!(impacts(id, 2, false), [21, 51, 81]);
    let t = skill_timing(id, 2).unwrap();
    assert_eq!(t.select, 3);
    let mut b = setup(
        support::pack(),
        Some((id, 2)),
        &["enemy_1007_slime"; 3],
        4,
        |_| {},
    );
    b.hooks_mut().on_damage_landing.on(0, false, |b, j, d, _| {
        if d.source == Some(0) && b.actors()[j].is_enemy() && d.kind == DamageType::Phys {
            let frame = (b.time() * 30.).round() as u32;
            b.content_mut().get_or_default::<Hits>().0.push((frame, j));
        }
    });
    // The arrow of the last normal attack lands before the skill opens.
    step(&mut b, 82);
    cast(&mut b);
    b.content_mut().get_or_default::<Hits>().0.clear();
    while b.content().get::<Hits>().is_none_or(|h| h.0.len() < 2) {
        step(&mut b, 1);
    }
    let first = b.content().get::<Hits>().unwrap().0.clone();
    assert_eq!(first.len(), 2, "{first:?}");
    assert_eq!(first[0].0, 97);
    let (dead, kept) = (first[0].1, first[1].1);
    let hp = b.actors()[dead].max_hp() * 2.;
    b.lose_hp(dead, hp, None, &[]);
    step(&mut b, 10);
    let rest = b.content().get::<Hits>().unwrap().0[2..].to_vec();
    assert_eq!(rest, [(101, kept), (105, kept)]);
}

/// New Covenant Exusiai S3: the first shot leaves at the end of the wind-up,
/// then four more follow, one every scaled 0.1 s.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn new_covenant_volley_spaces_its_five_shots() {
    let on = impacts("char_1041_angel2", 2, true);
    // Delivery takes the first action. The radio bomb goes off nine frames after the first round leaves (frame 132),
    // one frame before the fourth lands.
    assert_eq!(on, [93, 133, 136, 139, 141, 142, 145]);
    assert_eq!(impacts("char_1041_angel2", 2, false), [16, 51]);
}

/// Ho'olheyak S2 has no clip: the first of nine spells waits the unscaled 0.5 s
/// pre-delay, then one spell, each on its own random target, every 0.05 s
/// (two frames). The cast stays open until the last spell.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hoolheyak_spells_follow_the_pre_delay_and_trigger_interval() {
    let id = "chess_char_4_18_a";
    assert_eq!(
        impacts(id, 1, true),
        [
            98, 100, 102, 104, 106, 108, 110, 112, 114, 147, 149, 151, 153, 155, 157, 159, 161, 163
        ]
    );
    assert_eq!(impacts(id, 1, false), [19, 67]);
    assert_eq!(impacts(id, 0, true), [115, 163]);
}
