//! What is thrown takes its projectile's time to arrive, and an attack's aftershocks follow on a clock of their
//! own.
use crate::attack_field::{board_spec, build_board, cast, defender, field, op, step};
use crate::summon_field::enemies;
use serde_json::json;
use simcore_engine::engine::Battle;
use simcore_model::combat::Status;

#[derive(Clone, Debug)]
struct Hit {
    frame: i64,
    target: usize,
    skill: bool,
    tags: Vec<&'static str>,
}

#[derive(Debug, Default)]
struct Log {
    unit: usize,
    spells: Vec<i64>,
    hits: Vec<Hit>,
    /// (frame, target) of the heals and of the main attack hits.
    heals: Vec<(i64, usize)>,
    main: Vec<(i64, usize)>,
}

fn frame(b: &Battle) -> i64 {
    (b.time() * 30.).round() as i64
}

/// Everything unit `i` does from now on.
fn watch(b: &mut Battle, i: usize) {
    b.content_mut().insert(Log { unit: i, ..Log::default() });
    b.hooks_mut().on_skill_spell.on(0, false, |b, source, _| {
        let now = frame(b);
        if source == log(b).unit {
            b.content_mut().get_or_default::<Log>().spells.push(now);
        }
    });
    b.hooks_mut().on_damage_hit.on(-1000, false, |b, target, d| {
        let now = frame(b);
        if d.credit == Some(log(b).unit) {
            let hit = Hit { frame: now, target, skill: d.is_skill, tags: d.tags.clone() };
            b.content_mut().get_or_default::<Log>().hits.push(hit);
        }
    });
    b.hooks_mut().on_main_attack_hit.on(0, false, |b, source, target, _| {
        let now = frame(b);
        if source == log(b).unit {
            b.content_mut().get_or_default::<Log>().main.push((now, target));
        }
    });
    b.hooks_mut().on_heal.observe_all(1000, false, |b, source, target, _, _| {
        let now = frame(b);
        if source == Some(log(b).unit) {
            b.content_mut().get_or_default::<Log>().heals.push((now, target));
        }
    });
}

fn log(b: &Battle) -> &Log {
    b.content().get::<Log>().unwrap()
}

/// Frames a projectile takes from actor `i` to actor `j` at `speed` tiles a second. One thrown by an attack, a
/// skill or a heal already moves on that frame, so it shows one less; one thrown as another lands starts on the
/// next frame.
fn flight(b: &Battle, i: usize, j: usize, speed: f64) -> i64 {
    let ((x, y), (ex, ey)) = (b.actors()[i].position(), b.actors()[j].position());
    ((ex - x).hypot(ey - y) * 30. / speed - 1e-6).ceil() as i64
}

fn tagged(b: &Battle, tag: &str) -> Vec<(i64, usize)> {
    log(b).hits.iter().filter(|h| h.tags.contains(&tag)).map(|h| (h.frame, h.target)).collect()
}

/// Cast unit 0's skill, run `n` frames, and return the frames from its spell to its first skill hit.
fn spell_to_hit(b: &mut Battle, n: usize) -> i64 {
    watch(b, 0);
    cast(b);
    step(b, n);
    let spell = log(b).spells[0];
    let hit = log(b).hits.iter().find(|h| h.skill && !h.tags.contains(&"aftershock"));
    hit.unwrap_or_else(|| panic!("{:?}", log(b))).frame - spell
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn greyy_ball_flies_to_its_target() {
    for col in [7, 8] {
        let mut b = field(vec![op("chess_char_2_14_b", 1, 6)], col, 1);
        let want = flight(&b, 0, enemies(&b)[0], 8.);
        assert_eq!(spell_to_hit(&mut b, 50), want, "{col}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn meteorite_bomb_flies_to_its_target() {
    for col in [7, 9] {
        let mut b = field(vec![op("chess_char_1_17_b", 1, 6)], col, 1);
        let want = flight(&b, 0, enemies(&b)[0], 8.);
        assert_eq!(spell_to_hit(&mut b, 60), want, "{col}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_stopped_meteorite_bomb_hits_only_its_target() {
    for how in ["land", "stun", "fall"] {
        let mut b = field(vec![op("chess_char_1_17_b", 1, 6)], 9, 2);
        let ids = enemies(&b);
        let (x, y) = b.actors()[ids[0]].position();
        b.actor_mut(ids[1]).set_position((x, y + 1.));
        watch(&mut b, 0);
        cast(&mut b);
        while log(&b).spells.is_empty() {
            step(&mut b, 1);
        }
        match how {
            "stun" => assert!(b.status(ids[0], 0, Status::Stun, 1.)),
            "fall" => b.knock_out(0),
            _ => {}
        }
        step(&mut b, 2);
        let struck = |b: &Battle| log(b).hits.iter().filter(|h| h.skill).map(|h| h.target).collect::<Vec<_>>();
        assert_eq!(struck(&b).len(), usize::from(how != "land"), "{how}");
        step(&mut b, 25);
        let hit = struck(&b);
        let cut = ids.iter().filter(|&&j| b.actors()[j].buffs().iter().any(|f| f.key.starts_with("meteo:def"))).count();
        if how == "land" {
            assert_eq!((hit.len(), cut), (2, 2));
        } else {
            assert_eq!((hit.len(), cut), (1, 1), "{how}");
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn czernys_last_burst_strikes_whoever_stood_there_as_it_began() {
    let mut b = field(vec![op("chess_char_3_01_a", 1, 6)], 7, 2);
    let ids = enemies(&b);
    let (near, far) = ((7., 9.), (12., 9.));
    b.reposition_enemy(ids[1], far);
    cast(&mut b);
    let start = b.time();
    while b.time() < start + 18.8 {
        step(&mut b, 1);
    }
    b.reposition_enemy(ids[0], far);
    b.reposition_enemy(ids[1], near);
    let before = [0, 1].map(|k| b.actors()[ids[k]].hp());
    step(&mut b, 12);
    assert!(b.actors()[ids[0]].hp() < before[0]);
    assert_eq!(b.actors()[ids[1]].hp(), before[1]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gavial_pulls_when_the_harpoon_arrives() {
    let mut b = field(vec![op("char_1026_gvial2", 1, 6)], 8, 1);
    let j = enemies(&b)[0];
    watch(&mut b, 0);
    cast(&mut b);
    let (mut hit, mut at) = (None, b.actors()[j].position().0);
    for _ in 0..120 {
        step(&mut b, 1);
        let now = frame(&b);
        if hit.is_none() && !log(&b).main.is_empty() {
            hit = Some(now);
        }
        let x = b.actors()[j].position().0;
        // far more in one frame than the slime walks
        if at - x > 0.02 {
            let pulled = now - hit.expect("pulled before the hit");
            // 2 tiles at 10 a second
            assert!((5..=7).contains(&pulled), "{pulled}");
            return;
        }
        at = x;
    }
    panic!("never pulled: {:?}", log(&b));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn taraxa_splash_heals_fly_from_the_healed_unit() {
    let mut b = field(vec![op("chess_char_3_06_b", 1, 4), defender(5), defender(6)], 12, 1);
    for (j, ratio) in [(1, 0.2), (2, 0.4)] {
        let max = b.actors()[j].max_hp();
        b.actor_mut(j).set_current_hp(max * ratio);
    }
    watch(&mut b, 0);
    cast(&mut b);
    for _ in 0..300 {
        step(&mut b, 1);
        for (j, ratio) in [(1, 0.2), (2, 0.4)] {
            let max = b.actors()[j].max_hp();
            b.actor_mut(j).set_current_hp(max * ratio);
        }
    }
    let main = log(&b).heals.iter().find(|h| h.1 == 1).unwrap_or_else(|| panic!("{:?} {:?}", log(&b), b.actors().iter().map(|a| (a.key().to_string(), a.position())).collect::<Vec<_>>())).0;
    let splash = log(&b).heals.iter().find(|h| h.1 == 2).unwrap().0;
    assert_eq!(splash - main, flight(&b, 1, 2, 5.), "{:?}", log(&b).heals);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn brigid_bounces_slower_than_she_throws() {
    let mut b = field(vec![op("chess_char_3_15_b", 0, 6)], 8, 2);
    let ids = enemies(&b);
    let (x, y) = b.actors()[ids[0]].position();
    b.actor_mut(ids[1]).set_position((x, y + 1.6));
    watch(&mut b, 0);
    cast(&mut b);
    step(&mut b, 60);
    let first = |j| log(&b).hits.iter().find(|h| h.skill && h.target == j).unwrap().frame;
    assert_eq!(first(ids[1]) - first(ids[0]), flight(&b, ids[0], ids[1], 6.), "{:?}", log(&b).hits);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn fiammetta_shell_bursts_a_fixed_time_after_the_shot() {
    let mut b = field(vec![op("char_300_phenxi", 2, 4)], 8, 1);
    let far = b.range_tiles_of(0).map(|(_, c)| c).max().unwrap();
    let j = enemies(&b)[0];
    let (_, y) = b.actors()[j].position();
    b.actor_mut(j).set_position((f64::from(far), y));
    watch(&mut b, 0);
    cast(&mut b);
    step(&mut b, 60);
    let hit = tagged(&b, "phenxi:s3")[0].0;
    // The loop starts on the frame after the skill opens; two frames of its clip, then 0.7 s on the tile.
    assert_eq!(hit - log(&b).spells[0], 1 + 2 + 21, "{:?}", log(&b));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn archet_pursuit_hits_015_apart_and_bounces_at_once() {
    let mut b = field(vec![op("chess_char_3_16_b", 1, 6)], 8, 2);
    let ids = enemies(&b);
    let (x, y) = b.actors()[ids[0]].position();
    b.actor_mut(ids[1]).set_position((x, y + 1.2));
    watch(&mut b, 0);
    cast(&mut b);
    step(&mut b, 70);
    let hits = tagged(&b, "archetPursuit");
    let on = |j| hits.iter().filter(|h| h.1 == j).map(|h| h.0).collect::<Vec<_>>();
    let (one, two) = (on(ids[0]), on(ids[1]));
    assert_eq!(one[0] - log(&b).spells[0], flight(&b, 0, ids[0], 10.));
    // the arrow may come back to the first target for its third
    assert_eq!(one[..5].iter().map(|f| f - one[0]).collect::<Vec<_>>(), [0, 5, 9, 14, 18]);
    assert_eq!(two[0] - one[0], flight(&b, ids[0], ids[1], 6.));
    assert_eq!(two[..4].iter().map(|f| f - two[0]).collect::<Vec<_>>(), [0, 5, 9, 14]);
}

/// Frames from the first main hit to each aftershock of the same attack on the one enemy.
fn aftershocks(b: &mut Battle) -> Vec<i64> {
    watch(b, 0);
    while log(b).main.is_empty() {
        step(b, 1);
    }
    step(b, 25);
    let main = log(b).main[0].0;
    tagged(b, "aftershock").iter().map(|h| h.0 - main).collect()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn aftershocks_follow_the_projectile_that_carries_them() {
    // Greyy's bolt lets them go as it stops, 0.15 s after it arrives.
    let greyy = aftershocks(&mut field(vec![op("chess_char_2_14_b", 0, 6)], 8, 1));
    assert!(!greyy.is_empty() && greyy.iter().all(|&f| f == 5), "{greyy:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wisdel_aftershocks_land_together_as_her_bolt_stops() {
    let wisdel = aftershocks(&mut field(vec![op("char_1035_wisdel", 2, 6)], 8, 1));
    assert!(!wisdel.is_empty() && wisdel.iter().all(|&f| f == 5), "{wisdel:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn rosmontis_aftershocks_come_one_by_one_at_her_attack_speed() {
    let rosmon = |aspd: f64| {
        let mut b = field(vec![op("chess_char_5_15_b", 0, 6)], 8, 1);
        if aspd != 0. {
            let mut buff = simcore_engine::engine::Buff::new("test:aspd", json!({"aspd":aspd}));
            buff.persist = true;
            b.actor_mut(0).put(buff);
        }
        aftershocks(&mut b)
    };
    let slow = rosmon(0.);
    assert_eq!(slow[0], 5, "{slow:?}");
    for (k, f) in slow.iter().enumerate() {
        assert_eq!(*f, 5 * (k as i64 + 1), "{slow:?}");
    }
    // Her clip is 2.1 s; an attack every 2.1 / 3 s plays it, and the 0.15 s, three times as fast.
    let fast = rosmon(200.);
    assert!(fast[0] < 5, "{fast:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wisdel_s1_shocks_wait_for_each_projectile_and_do_not_stun_again() {
    let mut b = field(vec![op("char_1035_wisdel", 0, 6)], 8, 1);
    watch(&mut b, 0);
    #[derive(Debug, Default)]
    struct Stuns(Vec<i64>);
    b.hooks_mut().on_status_applied.on(0, false, |b, _, target, event, _| {
        let now = frame(b);
        if b.actors()[target].is_enemy() && event.status == simcore_model::combat::Status::Stun {
            b.content_mut().get_or_default::<Stuns>().0.push(now);
        }
    });
    cast(&mut b);
    step(&mut b, 100);
    let spell = log(&b).spells[0];
    let main = log(&b).main.iter().find(|h| h.0 >= spell).unwrap_or_else(|| panic!("{:?}", log(&b))).0;
    let shocks: Vec<_> = tagged(&b, "aftershock").iter().map(|h| h.0 - main).filter(|f| (0..=25).contains(f)).collect();
    let own = shocks.iter().filter(|&&f| f == 5).count();
    assert!(own > 0, "{shocks:?}");
    assert_eq!(shocks[own..], [15, 20], "{shocks:?}");
    assert_eq!(b.content().get::<Stuns>().unwrap().0, [main]);
}

const PIPE: &str = "enemy_9021_acduml";
const STRING: &str = "enemy_9022_acdumm";

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_pipes_shots_fly_to_their_target() {
    for (key, event) in [(PIPE, 25. / 30.), (STRING, 0.5)] {
        let mut frames = Vec::new();
        for col in [4, 7] {
            let mut spec = board_spec(vec![defender(col)], key, 10, 1);
            spec["enemyOverrides"][key]["stats"]["atk"] = json!(1);
            let mut b = build_board(spec);
            while enemies(&b).is_empty() {
                step(&mut b, 1);
            }
            let j = enemies(&b)[0];
            watch(&mut b, j);
            let born = frame(&b);
            step(&mut b, 100);
            let first = log(&b).hits[0].frame;
            frames.push((first - born, flight(&b, j, 0, 10.)));
            if key == PIPE {
                let later: Vec<_> = log(&b).hits.iter().map(|h| h.frame - first).take(3).collect();
                assert_eq!(later, [0, 8, 15], "{:?}", log(&b).hits);
            }
        }
        let [(far, far_flight), (near, near_flight)] = frames[..] else { unreachable!() };
        assert!(((far - near) - (far_flight - near_flight)).abs() <= 1, "{key} {frames:?}");
        // `born` is read at the end of the frame that starts the attack, and the shot moves on its own frame.
        let shot = (event * 30f64 - 1e-3).ceil() as i64 - 2;
        assert!((shot..=shot + 1).contains(&(near - near_flight)), "{key} {frames:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn quintus_hits_04_after_her_attack_at_any_distance() {
    #[derive(Debug, Default)]
    struct Strikes(Vec<i64>);
    for col in [5, 7] {
        let key = "enemy_1521_dslily";
        let mut spec = board_spec(vec![defender(col)], key, 8, 1);
        spec["enemyOverrides"][key]["stats"]["atk"] = json!(1);
        let mut b = build_board(spec);
        step(&mut b, 16);
        let j = enemies(&b)[0];
        watch(&mut b, j);
        b.hooks_mut().on_attack.on(0, false, |b, source, _, _, _| {
            let now = frame(b);
            if source == log(b).unit {
                b.content_mut().get_or_default::<Strikes>().0.push(now);
            }
        });
        step(&mut b, 300);
        let strikes = &b.content().get::<Strikes>().unwrap().0;
        let hits: Vec<_> = log(&b).hits.iter().filter(|h| !h.skill).map(|h| h.frame).collect();
        assert!(!strikes.is_empty());
        assert!(strikes.iter().all(|t| hits.contains(&(t + 12))), "{col} {strikes:?} {hits:?}");
    }
}
