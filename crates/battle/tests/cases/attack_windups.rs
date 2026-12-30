//! Every operator's attack waits for the event of the clip its current state plays.
use crate::spell_field::{Landings, cast, enemy, setup, skill_timing, step, watch};
use crate::support;
use serde_json::Value;
use simcore_engine::engine::{Battle, Flag, SkillActivation, SpGainOptions, SpSource};

fn opponents(unit: &str, skill: usize) -> Battle {
    setup(
        support::pack(),
        Some((unit, skill)),
        &["enemy_1007_slime"],
        4,
        |_| {},
    )
}

/// Run `n` ticks and return, for each attack that takes effect in them, the ticks since it started.
fn waits(b: &mut Battle, n: usize) -> Vec<u32> {
    #[derive(Debug, Default)]
    struct Spells(usize);
    if b.content().get::<Spells>().is_none() {
        b.content_mut().insert(Spells::default());
        b.hooks_mut().on_attack.on(0, false, |b, i, _, _, _| {
            if i == 0 {
                b.content_mut().get_or_default::<Spells>().0 += 1;
            }
        });
    }
    let spells = |b: &Battle| b.content().get::<Spells>().unwrap().0;
    let (mut out, mut seen, mut start) = (Vec::new(), spells(b), None);
    let mut cooldown = b.actors()[0].attack_cooldown();
    for tick in 0..n as u32 {
        step(b, 1);
        let now = b.actors()[0].attack_cooldown();
        if now > cooldown + 1e-9 {
            start = Some(tick);
        }
        cooldown = now;
        if spells(b) > seen {
            // an attack under way when the count began is left out
            out.extend(start.map(|start| tick - start));
            seen = spells(b);
        }
    }
    out
}

/// The ticks of the unit's hits on enemies in the `n` ticks after it casts its skill.
fn hits(unit: &str, skill: usize, n: usize) -> Vec<u32> {
    let mut b = skilled(unit, skill);
    watch(&mut b);
    let start = (b.time() * 30.).round() as u32;
    step(&mut b, n);
    let landed = &b.content().get::<Landings>().unwrap().0;
    landed.iter().map(|t| t - start).collect()
}

/// Each unit of the season with the skills it may carry.
fn roster() -> Vec<(String, usize)> {
    let file = std::path::Path::new(&std::env::var("SIMCORE_DATA").unwrap()).join("battle.json");
    let pack: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    let units = pack["units"].as_object().unwrap().iter();
    let picks = pack["diy"]["chess_char_6_diy1_a"]
        .as_object()
        .unwrap()
        .iter();
    let chess = units
        .filter(|(id, _)| id.ends_with("_a") && !id.contains("_diy"))
        .flat_map(|(id, unit)| {
            let skills = unit["skills"].as_array().unwrap().iter();
            skills
                .map(|k| (id.clone(), k.as_u64().unwrap_or(0) as usize))
                .collect::<Vec<_>>()
        });
    let picked = picks.flat_map(|(id, unit)| {
        let skills = unit["choices"].as_object().unwrap().keys();
        skills
            .map(|k| (id.clone(), k.parse().unwrap()))
            .collect::<Vec<_>>()
    });
    chess.chain(picked).collect()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn every_operator_fights_with_a_known_attack_timing() {
    let mut faults = Vec::new();
    for (unit, skill) in roster() {
        let run = std::panic::catch_unwind(|| {
            let mut b = opponents(&unit, skill);
            step(&mut b, 300);
            b.gain_skill_points(0, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
            b.activate_ready_skill(0, SkillActivation::StoredCharge);
            step(&mut b, 900);
        });
        if let Err(reason) = run {
            let text = reason.downcast_ref::<String>().cloned().unwrap_or_default();
            faults.push(format!("{unit} {skill}: {text}"));
        }
    }
    assert!(
        faults.is_empty(),
        "{} of them:\n{}",
        faults.len(),
        faults.join("\n")
    );
}

/// `unit` with its skill on, after at least 80 ticks.
fn skilled(unit: &str, skill: usize) -> Battle {
    let mut b = opponents(unit, skill);
    step(&mut b, 80);
    if !b.actors()[0].active {
        cast(&mut b);
    }
    b
}

/// The waits of the attacks made in the `n` ticks after `unit`'s skill.
fn skill_waits(unit: &str, skill: usize, n: usize) -> Vec<u32> {
    waits(&mut skilled(unit, skill), n)
}

// The skill plays an attack clip of its own, or none and a fixed pre-delay.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_attack_changed_by_a_skill_waits_for_its_own_event() {
    let mut got = Vec::new();
    for (unit, skill) in [
        ("chess_char_2_11_a", 0), // Vulcan's drones: 0.5333 s
        ("chess_char_2_11_a", 1),
        ("chess_char_4_03_a", 2), // Hellagur S3: a begin before the first swing only
        ("chess_char_5_22_a", 0), // 0.4 s
        ("chess_char_5_09_a", 1), // Gladiia S2: the event lies in the begin of a channel
        ("chess_char_5_15_a", 2), // Rosmontis S3: a pre-delay of 0.17 s
        ("chess_char_6_08_a", 1), // Logos S2: 0.466 s
        ("chess_char_6_07_a", 2), // 0.2 s
        ("chess_char_1_08_a", 0), // Indigo S1: 0.4 s
        ("chess_char_4_02_a", 2), // Eyjafjalla S3: no event at all, so one interval of 0.5 s
    ] {
        let mut w = skill_waits(unit, skill, 200);
        w.truncate(2);
        got.push(w);
    }
    let each = |w: u32| vec![w, w];
    assert_eq!(
        got,
        [
            each(17),
            each(17),
            vec![14, 10],
            each(13),
            each(14),
            each(5),
            each(14),
            each(6),
            each(12),
            each(15),
        ]
    );
}

// A skill cast before an attack, or one that replaces the attack by an action of its own, leaves the attack's clip.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_attack_a_skill_leaves_alone_keeps_the_default_event() {
    for (unit, skills, wait) in [
        ("chess_char_3_14_a", [0, 1], 9),  // Vigil calls his wolves
        ("chess_char_4_17_a", [1, 2], 13), // W lays her mine
    ] {
        assert_eq!(waits(&mut opponents(unit, skills[0]), 120)[0], wait);
        for skill in skills {
            assert_eq!(skill_waits(unit, skill, 120)[0], wait, "{unit} {skill}");
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_opening_clip_delays_the_first_of_a_run_of_attacks() {
    // Snowhunter: an opening clip, then the shot 0.0667 s into its loop.
    assert_eq!(
        waits(&mut opponents("chess_char_2_05_a", 1), 110),
        [7, 3, 3]
    );
    // SilverAsh the Reignfrost picks one of three swings, with events at 0.5, 0.5333 and 0.5667 s.
    let w = waits(&mut opponents("chess_char_5_08_a", 0), 1500);
    let swings: std::collections::BTreeSet<_> = w[1..].iter().copied().collect();
    assert_eq!(swings, [16, 17, 18].into());
    assert!(w[0] > 18, "{w:?}");
}

// Angelina's S2 and S3 attacks have no clip. They wait for the loop the skill plays under them, or one interval.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn attacks_under_a_channel_take_the_events_of_its_loop() {
    let mut b = skilled("chess_char_4_25_a", 1);
    let w = waits(&mut b, 200);
    // 0.264 s between attacks, 0.467 s between events: an attack that meets no event takes effect after the
    // interval.
    assert_eq!(w[..8], [8, 8, 5, 8, 2, 8, 8, 4]);
}

// Each hit of a multi-hit attack takes the next event of the clip, or a fixed delay.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_spells_of_one_attack_land_apart() {
    let gaps = |times: &[u32]| times.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>();
    for (unit, skill, spells, expected) in [
        ("char_222_bpipe", 1, 2, vec![5]),      // Bagpipe S2
        ("chess_char_3_24_a", 1, 2, vec![6]),   // S2, on three enemies
        ("char_4194_rmixer", 0, 3, vec![6, 6]), // S1
        ("char_222_bpipe", 0, 1, vec![]), // one hit
    ] {
        let mut times = hits(unit, skill, 60);
        times.dedup();
        assert_eq!(gaps(&times[..spells]), expected, "{unit} {times:?}");
    }
    // Irene's S1, after the last hit of the attack before it.
    assert_eq!(gaps(&hits("chess_char_5_03_a", 0, 60)[1..3]), [7]);
    // Crownslayer's S3 has an interval of its own, 0.1 s.
    let mut b = opponents("char_1502_crosly", 2);
    watch(&mut b);
    step(&mut b, 200);
    assert_eq!(b.content().get::<Landings>().unwrap().0, [3, 6, 186, 189]);
}

// Irene's S1: its first strike lifts the enemy for one second, its second, 7 ticks on, does not again. A lifted enemy
// it kills gives SP with her module, though the skill was spent on the first.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_second_strike_of_a_volley_is_still_its_skill() {
    let lifted = || {
        let mut b = setup(
            support::pack(),
            Some(("chess_char_5_03_a", 0)),
            &["enemy_1007_slime"],
            4,
            |data| {
                let bb = &mut data["unit"]["units"][0][0]["definition"]["namedTalents"][0]["bb"];
                bb["sp"] = 2.0.into();
            },
        );
        step(&mut b, 80);
        cast(&mut b);
        let foe = enemy(&b);
        while !b.actors()[foe].flag(Flag::Levitate) {
            step(&mut b, 1);
        }
        (b, foe)
    };
    let (mut b, foe) = lifted();
    let mut ticks = 0;
    while b.actors()[foe].flag(Flag::Levitate) {
        step(&mut b, 1);
        ticks += 1;
    }
    assert_eq!(1 + ticks, 30);
    let (mut b, foe) = lifted();
    b.lose_hp(foe, b.actors()[foe].hp() - 1., None, &[]);
    assert_eq!(b.actors()[0].skill_points(), 0.);
    for _ in 0..7 {
        step(&mut b, 1);
    }
    assert!(!b.actors()[foe].alive);
    assert_eq!(b.actors()[0].skill_points(), 2.);
}

// Hoshiguma the Breacher's S3 strikes twice, and four times once it is stopped: another mode of the same clip, with
// the same 0.1 s between strikes.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn every_strike_of_the_mode_that_strikes_most_has_its_own_tick() {
    let gaps = |stop: bool| {
        let mut b = skilled("char_1044_hsgma2", 2);
        while !b.actors()[0].active {
            step(&mut b, 1);
        }
        if stop {
            b.stop_skill(0);
        }
        // past an attack begun before
        step(&mut b, 60);
        watch(&mut b);
        step(&mut b, 100);
        let times = &b.content().get::<Landings>().unwrap().0;
        times
            .windows(2)
            .map(|w| w[1] - w[0])
            .filter(|&gap| gap < 10)
            .collect::<Vec<_>>()
    };
    let (twice, four) = (gaps(false), gaps(true));
    assert!(
        twice.len() >= 2 && twice.iter().all(|&gap| gap == 3),
        "{twice:?}"
    );
    assert!(
        four.len() >= 6 && four.iter().all(|&gap| gap == 3),
        "{four:?}"
    );
}

// Mousse's second claw is another attack ability: the chance picks it as the attack starts, with its own two events.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_attack_that_strikes_twice_by_chance_plays_its_own_clip() {
    for (chance, wait, landings) in [(0., 15, vec![18, 56]), (1., 12, vec![15, 23, 54, 62])] {
        let field = || {
            setup(
                support::pack(),
                Some(("chess_char_1_05_a", 1)),
                &["enemy_1007_slime"],
                4,
                |data| {
                    let unit = &mut data["unit"]["units"][0][0]["definition"];
                    unit["namedTalents"][0]["bb"]["prob"] = chance.into();
                },
            )
        };
        assert_eq!(waits(&mut field(), 80), [wait, wait]);
        let mut b = field();
        watch(&mut b);
        step(&mut b, 80);
        assert_eq!(b.content().get::<Landings>().unwrap().0, landings);
    }
}

// Executor's double attack is one too, in every mode. Its second shot is the kit's.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_executor_double_attack_starts_with_the_event_of_its_own_clip() {
    let first = |skill: usize, chance: f64| {
        let unit = Some(("char_1032_excu2", skill));
        let mut b = setup(support::pack(), unit, &["enemy_1007_slime"], 4, |data| {
            let bb = &mut data["unit"]["units"][0][0]["definition"]["namedTalents"][0]["bb"];
            bb["prob"] = chance.into();
            bb["prob_add"] = 0.0.into();
        });
        step(&mut b, 80);
        cast(&mut b);
        waits(&mut b, 100)[0]
    };
    // S2: the clips' events are at 0.4667 s and 0.4 s
    assert_eq!([first(1, 0.), first(1, 1.)], [15, 13]);
    // S1: both at 0.3 s
    assert_eq!([first(0, 0.), first(0, 1.)], [10, 10]);
}

// Mixer's S1 casts until its clip ends, after the third shot. Until then no damage taken gives SP.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_triple_shot_recovers_sp_only_after_its_last_spell() {
    #[derive(Debug, Default)]
    struct First(Option<f64>);
    // The skill casts as an attack starts.
    let mut b = opponents("char_4194_rmixer", 0);
    while !b.actors()[0].active {
        b.gain_skill_points(0, 1., SpSource::Hurt, SpGainOptions::default());
        step(&mut b, 1);
    }
    b.hooks_mut().on_attack.on(0, false, |b, i, _, _, _| {
        if i == 0 {
            let now = b.time();
            b.content_mut()
                .get_or_default::<First>()
                .0
                .get_or_insert(now);
        }
    });
    while b.actors()[0].skill_points() < 1. {
        step(&mut b, 1);
        b.gain_skill_points(0, 1., SpSource::Hurt, SpGainOptions::default());
    }
    let first = b.content().get::<First>().unwrap().0.unwrap();
    // the last of the three comes 0.4667 s of the clip after the first
    assert!(b.time() - first > 0.4, "{}", b.time() - first);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_healer_waits_for_the_event_of_the_skill_too() {
    let mut got = Vec::new();
    for (unit, skill) in [
        ("chess_char_4_20_a", 0), // Silence the Paradigmatic S1: 0.6667 s
        ("chess_char_6_11_a", 2), // Haruka S3: a pre-delay of 0.2 s
        ("chess_char_6_11_a", 0), // Haruka S1: the event of its loop, 0.2 s
    ] {
        let mut b = skilled(unit, skill);
        b.lose_hp(0, b.actors()[0].max_hp() * 0.85, None, &[]);
        got.push(waits(&mut b, 60).first().copied());
    }
    assert_eq!(got, [Some(21), Some(6), Some(5)]);
    let ticks = |unit, skill| {
        skill_timing(unit, skill).unwrap().strike_ticks(
            simcore_engine::engine::Frame::FIELD,
            2.85,
            1.,
        )
    };
    assert_eq!(ticks("chess_char_2_04_a", 1), 20); // Papyrus S2: a pre-delay of 0.66 s
    assert_eq!(ticks("chess_char_5_20_a", 2), 21); // Mon3tr S3: the event of its loop, 0.6667 s
}

// Haruka's S3 heals on a pre-delay of 0.2 s and shields on the clip's event at 0.3333 s, with or without the heal.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_shield_comes_with_the_event_of_the_clip() {
    let bubble = |b: &Battle| {
        b.actors()[0]
            .buffs()
            .iter()
            .any(|f| f.key == "haruka:bubble")
    };
    for hurt in [false, true] {
        let mut b = skilled("chess_char_6_11_a", 2);
        b.actor_mut(0).remove("haruka:bubble");
        if hurt {
            b.lose_hp(0, b.actors()[0].max_hp() * 0.85, None, &[]);
        }
        let mut start = None;
        for tick in 0..90 {
            let before = b.actors()[0].attack_cooldown();
            step(&mut b, 1);
            if b.actors()[0].attack_cooldown() > before {
                start = Some(tick);
            }
            if bubble(&b) {
                assert_eq!(start.map(|start| tick - start), Some(11), "{hurt}");
                break;
            }
        }
        assert!(bubble(&b));
    }
}

// Gladiia's S3 mode has no attack: she holds the tornado. S2, which has one, is the control.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_mode_without_an_attack_makes_none() {
    for (skill, attacks) in [(2, false), (1, true)] {
        let mut b = skilled("chess_char_5_09_a", skill);
        assert_eq!(!waits(&mut b, 200).is_empty(), attacks);
        assert!(b.actors()[0].active);
    }
}
