use crate::cast_field::{Impacts, open};
use crate::spell_field::{Landings, cast, enemy, field, setup, step, watch};
use crate::support;
use serde_json::json;

/// W S1 takes its targets at the cast's start and does not look again at the spell. If its target dies
/// before the strike the spell finds nobody, the clip still plays out and the skill ends with its SP
/// spent.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn start_targeted_spell_ends_with_its_clip_when_the_target_dies_first() {
    for kill in [true, false] {
        // A second enemy arrives much later, so the round does not end with the kill.
        let mut spec = crate::base_spec();
        spec["players"][0]["units"] = json!([{
            "uid": 1, "kind": "chess", "chessId": "chess_char_4_17_b", "row": 9, "col": 3,
            "dir": "RIGHT", "items": [], "skillIndex": 0, "potential": 6
        }]);
        spec["routes"][0]["start"] = json!([9, 4]);
        spec["routes"][0]["end"] = json!([9, 2]);
        spec["spawns"] = json!([0.1, 60.].map(|time| json!({
            "time": time, "enemyKey": "enemy_1007_slime", "count": 1, "interval": 0.1, "routeIndex": 0
        })));
        spec["enemyOverrides"] = json!({"enemy_1007_slime":
            {"stats": {"maxHp": 10_000_000, "atk": 0, "moveSpeed": 0.0001}}});
        let pack = support::pack();
        let mut data = pack.resolve(&spec).unwrap();
        data["effect"] = pack.effects().clone();
        let mut b = support::build(&spec, &data).unwrap();
        step(&mut b, 14);
        let j = enemy(&b);
        for _ in 0..1000 {
            if b.actors()[0].active {
                break;
            }
            step(&mut b, 1);
        }
        assert!(b.actors()[0].active);
        if kill {
            let hp = b.actors()[j].max_hp() * 2.;
            b.lose_hp(j, hp, None, &[]);
            assert!(!b.actors()[j].alive);
        }
        let mut end = None;
        for tick in 1..=60 {
            step(&mut b, 1);
            if !b.actors()[0].active {
                end.get_or_insert(tick);
            }
        }
        assert_eq!(end, Some(45), "kill {kill}");
        assert!(b.actors()[0].skill_points() < 1.5, "kill {kill}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hoolheyak_picks_again_after_each_interval() {
    for replacement in [true, false] {
        let mut b = setup(
            support::pack(),
            Some(("chess_char_4_18_a", 1)),
            &["enemy_1007_slime"; 2],
            4,
            |_| {},
        );
        step(&mut b, 14);
        let first = enemy(&b);
        let next = b
            .actors()
            .iter()
            .rposition(|a| a.is_enemy() && a.alive)
            .unwrap();
        assert_ne!(first, next);
        b.actor_mut(next).set_position((9., 9.));
        step(&mut b, 66);
        cast(&mut b);
        watch(&mut b);
        step(&mut b, 20);
        assert_eq!(b.content().get::<Landings>().unwrap().0, [98]);
        b.lose_hp(first, 20_000_000., None, &[]);
        assert!(!b.actors()[first].alive);
        if replacement {
            b.actor_mut(next).set_position((4., 9.));
        }
        step(&mut b, 20);
        let hits = &b.content().get::<Landings>().unwrap().0;
        // Shots two and three have already left. Only the six still to be fired may seek the new enemy.
        if replacement {
            assert_eq!(hits, &[98, 104, 106, 108, 110, 112, 114]);
        } else {
            assert_eq!(hits, &[98]);
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hoolheyak_cannot_start_a_second_cast_during_the_first_volley() {
    for aspd in [0., 100.] {
        let mut b = field("chess_char_4_18_a", 1);
        b.actor_mut(0).put(simcore_engine::engine::Buff::new(
            "test:aspd",
            json!({"aspd":aspd}),
        ));
        cast(&mut b);
        watch(&mut b);
        #[derive(Debug, Default)]
        struct Fired(Vec<u32>);
        b.hooks_mut().on_attack.on(0, false, |b, i, _, skill, _| {
            if i == 0 && skill {
                let now = (b.time() * 30.).round() as u32;
                b.content_mut().get_or_default::<Fired>().0.push(now);
            }
        });
        step(&mut b, 125);
        let fired = &b.content().get::<Fired>().unwrap().0;
        let hits = &b.content().get::<Landings>().unwrap().0;
        let times: Vec<_> = hits
            .iter()
            .copied()
            .filter(|x| *x >= fired[0] && *x < fired[1])
            .collect();
        assert_eq!(times.len(), 9, "{aspd}: {fired:?} {hits:?}");
        assert!(times.windows(2).all(|pair| pair[1] - pair[0] == 2));
        // At +100 ASPD the cooldown is just 24 frames. The ability
        // still needs 15 pre-delay frames and eight two-frame waits.
        assert!(fired[1] - fired[0] >= 31, "{aspd}: {fired:?}");
        if aspd == 0. {
            assert_eq!(fired[1] - fired[0], 49);
        }
    }
}

/// W S1 takes a single target at start. An enemy arriving during the
/// windup is not a substitute for a dead target. Talulah S1, on the
/// other hand, selects at the spell and can hit the newcomer.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn start_targeted_spell_does_not_pick_a_late_arrival() {
    for (chess, kill, locked) in [
        ("chess_char_4_17_b", true, true),
        ("chess_char_4_17_b", false, true),
        ("chess_char_6_16_a", true, false),
    ] {
        let mut b = setup(
            support::pack(),
            Some((chess, 0)),
            &["enemy_1007_slime"; 2],
            4,
            |_| {},
        );
        step(&mut b, 14);
        let first = enemy(&b);
        let next = b
            .actors()
            .iter()
            .rposition(|a| a.is_enemy() && a.alive)
            .unwrap();
        assert_ne!(first, next);
        b.actor_mut(next).set_position((9., 9.));
        for _ in 0..1000 {
            if b.actors()[0].active {
                break;
            }
            step(&mut b, 1);
        }
        assert!(b.actors()[0].active);
        assert_eq!(b.targets_filtered(0, false, false, false), [first]);
        if kill {
            b.lose_hp(first, 20_000_000., None, &[]);
        }
        b.actor_mut(next).set_position((4., 9.));
        watch(&mut b);
        step(&mut b, 35);
        let hits = b.content().get::<Landings>().map_or(0, |l| l.0.len());
        if kill && locked {
            assert_eq!(hits, 0);
        } else {
            assert!(hits > 0);
        }
        if !locked {
            continue;
        }
        assert!(b.actors()[0].active);
        step(&mut b, 10);
        assert!(!b.actors()[0].active);
        assert!(b.actors()[0].skill_points() < 1.);
    }
}

/// If Nymph S2 loses its primary target, one blast still lands where that target was, with no direct hit
/// on a substitute.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn nymph_blast_stays_at_the_original_target_if_it_dies() {
    let mut counts = vec![];
    for (kill, col) in [(false, 4.), (true, 4.), (true, 6.)] {
        let mut b = setup(
            support::pack(),
            Some(("chess_char_6_10_a", 1)),
            &["enemy_1007_slime"; 2],
            4,
            |_| {},
        );
        step(&mut b, 14);
        let first = enemy(&b);
        let next = b
            .actors()
            .iter()
            .rposition(|a| a.is_enemy() && a.alive)
            .unwrap();
        assert_ne!(first, next);
        b.actor_mut(next).set_position((9., 9.));
        cast(&mut b);
        assert_eq!(b.targets_filtered(0, false, false, false), [first]);
        if kill {
            b.lose_hp(first, 20_000_000., None, &[]);
        }
        b.actor_mut(next).set_position((col, 9.));
        watch(&mut b);
        step(&mut b, 29);
        counts.push(b.content().get::<Landings>().map_or(0, |l| l.0.len()));
    }
    assert_eq!(counts, [3, 1, 0]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn slashes_follow_the_living_target_only() {
    for kill in [false, true] {
        let mut b = setup(
            support::pack(),
            Some(("char_010_chen", 2)),
            &["enemy_1007_slime"; 2],
            4,
            |_| {},
        );
        step(&mut b, 14);
        let j = enemy(&b);
        let other = b.actors().iter().rposition(|a| a.is_enemy()).unwrap();
        b.actor_mut(other).set_position((9., 9.));
        cast(&mut b);
        step(&mut b, 25);
        let hp = b.actors()[j].hp();
        assert!(hp < 10_000_000.);
        b.actor_mut(j).set_position((9., 9.));
        if kill {
            b.lose_hp(j, 20_000_000., None, &[]);
        }
        b.actor_mut(other).set_position((4., 9.));
        step(&mut b, 75);
        assert_eq!(b.actors()[other].hp() < 10_000_000., kill);
        assert!(b.actors()[if kill { other } else { j }].flag(simcore_engine::engine::Flag::Stun));
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn seven_start_lists_ignore_live_target_leaving_range() {
    let mut wrong = vec![];
    for (id, index) in [
        ("chess_char_4_17_a", 0),
        ("char_2023_ling", 1),
        ("chess_char_6_10_a", 1),
        ("chess_char_5_23_a", 1),
        ("char_2024_chyue", 0),
        ("char_245_cello", 0),
        ("char_4152_morphs", 0),
    ] {
        let mut b = setup(
            support::pack(),
            Some((id, index)),
            &["enemy_1007_slime"; 2],
            4,
            |_| {},
        );
        step(&mut b, 14);
        let j = enemy(&b);
        let other = b.actors().iter().rposition(|a| a.is_enemy()).unwrap();
        b.actor_mut(other).set_position((9., 9.));
        open(&mut b);
        b.actor_mut(j).set_position((8., 9.));
        b.actor_mut(other).set_position((4., 9.));
        #[derive(Debug, Default)]
        struct Chosen(Vec<usize>);
        b.hooks_mut()
            .on_attack
            .on(0, false, |b, i, targets, skill, _| {
                if i == 0 && skill {
                    b.content_mut()
                        .get_or_default::<Chosen>()
                        .0
                        .extend_from_slice(targets);
                }
            });
        step(&mut b, 26);
        let picked = b
            .content()
            .get::<Chosen>()
            .map(|c| c.0.clone())
            .unwrap_or_default();
        if picked != [j] {
            wrong.push((id, picked));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn overload_spreads_four_primary_hits() {
    let mut b = field("char_1035_wisdel", 1);
    open(&mut b);
    let start = b.time();
    b.hooks_mut().on_damage_landing.on(0, false, |b, j, d, _| {
        if d.source == Some(0) && b.actors()[j].is_enemy() && d.is_attack() && !d.off_target {
            let now = b.time();
            b.content_mut().get_or_default::<Impacts>().0.push(now);
        }
    });
    step(&mut b, 490);
    let times = &b.content().get::<Impacts>().unwrap().0;
    let half = times.partition_point(|&t| t - start < 12.5);
    // A single enemy receives one main projectile per cast before overload.
    assert!(
        half > 3 && times[..half].windows(2).all(|pair| pair[1] - pair[0] > 0.5),
        "{times:?}"
    );
    let ts = &times[half..];
    assert!(ts.len() >= 8, "{ts:?}");
    for pair in ts[..4].windows(2) {
        assert!(((pair[1] - pair[0]) * 30. - 3.).abs() < 1.1, "{ts:?}");
    }
    assert!(ts[4] - ts[3] > 0.5);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn chen_keeps_the_first_target_list() {
    for kill in [false, true] {
        let mut b = setup(
            support::pack(),
            Some(("char_010_chen", 1)),
            &["enemy_1007_slime"; 2],
            4,
            |_| {},
        );
        step(&mut b, 14);
        let j = enemy(&b);
        let other = b.actors().iter().rposition(|a| a.is_enemy()).unwrap();
        b.actor_mut(other).set_position((9., 9.));
        step(&mut b, 1);
        cast(&mut b);
        open(&mut b);
        step(&mut b, 3);
        let hp = b.actors()[j].hp();
        assert_eq!(hp, 10_000_000.);
        b.actor_mut(j).set_position((9., 9.));
        if kill {
            b.lose_hp(j, 20_000_000., None, &[]);
        }
        b.actor_mut(other).set_position((4., 9.));
        step(&mut b, 16);
        assert_eq!(b.actors()[other].hp(), 10_000_000.);
        if !kill {
            assert!(b.actors()[j].hp() < hp);
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn overload_reselects_a_live_target_between_shots() {
    for swap in [false, true] {
        let mut b = setup(
            support::pack(),
            Some(("char_1035_wisdel", 1)),
            &["enemy_1007_slime"; 2],
            4,
            |_| {},
        );
        step(&mut b, 14);
        let j = enemy(&b);
        let other = b.actors().iter().rposition(|a| a.is_enemy()).unwrap();
        b.actor_mut(other).set_position((9., 5.));
        open(&mut b);
        step(&mut b, 380);
        #[derive(Debug, Default)]
        struct Fired;
        #[derive(Debug, Default)]
        struct Primary(Vec<usize>);
        b.hooks_mut().on_attack.on(0, false, |b, i, _, _, _| {
            if i == 0 {
                b.content_mut().insert(Fired);
            }
        });
        for _ in 0..70 {
            step(&mut b, 1);
            if b.content().get::<Fired>().is_some() {
                break;
            }
        }
        assert!(b.content().get::<Fired>().is_some());
        b.hooks_mut().on_damage_landing.on(0, false, |b, j, d, _| {
            if d.source == Some(0) && b.actors()[j].is_enemy() && d.is_attack() && !d.off_target {
                b.content_mut().get_or_default::<Primary>().0.push(j);
            }
        });
        if swap {
            b.actor_mut(j).set_position((9., 5.));
            b.actor_mut(other).set_position((4., 9.));
        }
        step(&mut b, 21);
        let hits = &b.content().get::<Primary>().unwrap().0;
        let follow = if swap { other } else { j };
        assert_eq!(
            hits.iter().filter(|&&id| id == follow).count(),
            // Each shot draws among the enemies in range.
            if swap { 2 } else { 4 },
            "{hits:?}"
        );
    }
}

#[derive(Debug, Default)]
struct Struck(Vec<usize>);

/// `unit` with two slimes in reach and its skill cast. Its skill hits land in Struck; the snow
/// hunter's beast is not one of them. Returns the slime it prefers, then the other one.
fn two_slimes(unit: &str, skill: usize) -> (simcore_engine::engine::Battle, usize, usize) {
    let mut b = setup(
        support::pack(),
        Some((unit, skill)),
        &["enemy_1007_slime"; 2],
        4,
        |_| {},
    );
    step(&mut b, 14);
    let first = enemy(&b);
    let next = b
        .actors()
        .iter()
        .rposition(|a| a.is_enemy() && a.alive)
        .unwrap();
    assert_ne!(first, next);
    b.actor_mut(next).set_position((5., 9.));
    b.hooks_mut().on_damage_landing.on(0, false, |b, j, d, _| {
        if d.source == Some(0) && d.is_skill && !d.tags.contains(&"cloudbeast") {
            b.content_mut().get_or_default::<Struck>().0.push(j);
        }
    });
    cast(&mut b);
    (b, first, next)
}

fn struck(b: &simcore_engine::engine::Battle) -> Vec<usize> {
    b.content().get::<Struck>().map_or(vec![], |s| s.0.clone())
}

/// A kept target is still struck out of reach, and replaced once it is dead.
/// A skill with a trigger (both Ch'ens) has its target from the cast's start; one without
/// (Tulip, Snowhunt) picks it on its first spell. All of them strike one enemy at a time.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn kept_target_is_struck_out_of_reach_and_replaced_only_when_dead() {
    for (unit, skill, hits, triggered) in [
        ("char_608_acpion", 2, 8, false),
        ("chess_char_2_05_a", 1, 2, false),
        ("char_010_chen", 2, 10, true),
        ("char_1050_chen3", 1, 10, true),
    ] {
        // it leaves before the first spell
        let (mut b, first, next) = two_slimes(unit, skill);
        step(&mut b, 1);
        b.actor_mut(first).set_position((9., 9.));
        step(&mut b, 150);
        let hit = if triggered { first } else { next };
        let mut seen = struck(&b);
        seen.truncate(hits);
        assert_eq!(seen, vec![hit; hits], "{unit} leaves early");

        // it leaves, or dies, after the first strike
        for dies in [false, true] {
            let (mut b, first, next) = two_slimes(unit, skill);
            for _ in 0..60 {
                if !struck(&b).is_empty() {
                    break;
                }
                step(&mut b, 1);
            }
            let before = struck(&b).len();
            assert_eq!(struck(&b), vec![first; before], "{unit}");
            if dies {
                b.lose_hp(first, 20_000_000., None, &[]);
            } else {
                b.actor_mut(first).set_position((9., 9.));
            }
            step(&mut b, 150);
            let mut seen = struck(&b);
            seen.truncate(hits);
            let then = if dies { next } else { first };
            // a bolt whose target dies in flight is lost
            assert_eq!(seen[..before], vec![first; before], "{unit} dies {dies}");
            assert!(seen.len() > before, "{unit} dies {dies}: {seen:?}");
            assert!(
                seen[before..].iter().all(|&j| j == then),
                "{unit} dies {dies}: {seen:?} {first} {next}"
            );
        }
    }
}

/// Tulip S3 ends as soon as a slash finds nobody: an enemy that arrives afterwards is
/// left alone, and she blocks and can be hurt again.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn tulip_s3_ends_when_a_slash_finds_nobody() {
    let (mut b, first, next) = two_slimes("char_608_acpion", 2);
    b.actor_mut(next).set_position((9., 9.));
    while struck(&b).len() < 2 {
        step(&mut b, 1);
    }
    assert!(b.actors()[0].flag(simcore_engine::engine::Flag::Invulnerable));
    b.lose_hp(first, 20_000_000., None, &[]);
    step(&mut b, 6);
    assert!(!b.actors()[0].active);
    assert!(!b.actors()[0].flag(simcore_engine::engine::Flag::Invulnerable));
    b.actor_mut(next).set_position((5., 9.));
    step(&mut b, 40);
    assert_eq!(struck(&b), [first, first]);
}

fn struck_after_the_first_moved(chess: &str, kill: bool, near: bool) -> Vec<usize> {
    let mut b = setup(support::pack(), Some((chess, 0)), &["enemy_1007_slime"; 2], 4, |_| {});
    step(&mut b, 14);
    let ids: Vec<_> = (0..b.actors().len()).filter(|&j| b.actors()[j].is_enemy()).collect();
    b.hooks_mut().on_damage_landing.on(0, false, |b, j, d, _| {
        if d.source == Some(0) && d.is_attack() {
            b.content_mut().get_or_default::<Landings>().0.push(j as u32);
        }
    });
    for _ in 0..120 {
        if b.actors()[0].attack_cooldown() > 0. {
            break;
        }
        step(&mut b, 1);
    }
    assert!(b.actors()[0].attack_cooldown() > 0.);
    let first = b.targets_filtered(0, false, false, false)[0];
    let other = *ids.iter().find(|&&j| j != first).unwrap();
    let (x, y) = b.actors()[first].position();
    if kill {
        b.lose_hp(first, 20_000_000., None, &[]);
    } else {
        b.actor_mut(first).set_position((x + 6., y));
    }
    b.actor_mut(other).set_position(if near { (x, y) } else { (3., 9.) });
    let mut left = b.actors()[0].attack_cooldown();
    for _ in 0..60 {
        step(&mut b, 1);
        if let Some(l) = b.content().get::<Landings>().filter(|l| !l.0.is_empty()) {
            return l.0.iter().map(|&j| usize::from(j as usize != first)).collect();
        }
        // the attack is over once the next one has begun
        let now = b.actors()[0].attack_cooldown();
        if now <= 0. || now > left {
            break;
        }
        left = now;
    }
    vec![]
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_input_target_attack_takes_no_substitute() {
    assert_eq!(struck_after_the_first_moved("chess_char_4_03_a", false, true), [0]);
    assert!(struck_after_the_first_moved("chess_char_4_03_a", true, true).is_empty());
}

/// A splash caster casts around the input target: those beside it are hit after its death.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_splash_goes_off_around_a_target_that_died() {
    for chess in ["chess_char_2_07_a", "chess_char_6_17_a"] {
        assert_eq!(struck_after_the_first_moved(chess, true, true), [1], "{chess}");
    }
    assert!(struck_after_the_first_moved("chess_char_2_07_a", true, false).is_empty());
}

/// Whom the shot a unit's skill has in the air hits when its target dies on the way: 0 that target, 1 the enemy
/// half a tile behind it.
fn struck_after_the_target_died_in_flight(id: &str, skill: usize) -> Vec<usize> {
    let mut b = setup(support::pack(), Some((id, skill)), &["enemy_1007_slime"; 2], 4, |_| {});
    step(&mut b, 14);
    let (source, options) = (simcore_engine::engine::SpSource::Init, simcore_engine::engine::SpGainOptions::IGNORE_LOCK);
    b.gain_skill_points(0, 200., source, options);
    let full = b.actors()[0].skill_points();
    b.hooks_mut().on_damage_landing.on(0, false, |b, j, d, _| {
        if d.source == Some(0) {
            b.content_mut().get_or_default::<Landings>().0.push(j as u32);
        }
    });
    for _ in 0..240 {
        let mut target = None;
        b.edit_projectiles(|shot| {
            target = target.or(shot.target.filter(|_| shot.source == Some(0)));
            true
        });
        if let Some(first) = target.filter(|_| b.actors()[0].active || b.actors()[0].skill_points() < full) {
            b.content_mut().get_or_default::<Landings>().0.clear();
            let (x, y) = b.actors()[first].position();
            let other = (0..b.actors().len()).find(|&j| b.actors()[j].is_enemy() && j != first).unwrap();
            b.actor_mut(other).set_position((x + 0.5, y));
            b.lose_hp(first, 20_000_000., None, &[]);
            for _ in 0..60 {
                step(&mut b, 1);
                let mut flying = false;
                b.edit_projectiles(|shot| {
                    flying |= shot.source == Some(0);
                    true
                });
                if !flying {
                    break;
                }
            }
            let seen = &b.content().get::<Landings>().unwrap().0;
            return seen.iter().map(|&j| usize::from(j as usize != first)).collect();
        }
        step(&mut b, 1);
    }
    panic!("{id} never shot");
}

/// A projectile flies on to the last place of a target that died, and what its landing does there goes off.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_landing_goes_off_where_the_target_died() {
    for (id, skill) in [
        ("chess_char_5_18_a", 0),
        ("chess_char_5_18_a", 1),
        ("chess_char_3_16_a", 0),
        ("char_1052_kalts2", 1),
        ("chess_char_4_02_a", 1),
    ] {
        let seen = struck_after_the_target_died_in_flight(id, skill);
        assert!(!seen.is_empty() && seen.iter().all(|&j| j == 1), "{id} {skill}: {seen:?}");
    }
    assert!(struck_after_the_target_died_in_flight("char_340_shwaz", 1).is_empty());
}

fn shot_damage(id: &str, skill: usize, end: &str) -> f64 {
    let mut b = setup(support::pack(), Some((id, skill)), &["enemy_1007_slime"], 4, |_| {});
    step(&mut b, 14);
    if skill == 2 {
        cast(&mut b);
    }
    b.actor_mut(0).put(simcore_engine::engine::Buff::new("test:atk", json!({"atkPct": 1})));
    let j = enemy(&b);
    let airborne = |b: &mut simcore_engine::engine::Battle| {
        let mut n = 0;
        b.edit_projectiles(|shot| {
            n += usize::from(shot.source == Some(0));
            true
        });
        n
    };
    for _ in 0..240 {
        let before = airborne(&mut b);
        step(&mut b, 1);
        if before == 0 && airborne(&mut b) > 0 {
            break;
        }
    }
    assert!(airborne(&mut b) > 0);
    let hp = b.actors()[j].hp();
    match end {
        "stays" => {}
        "buff" => {
            b.actor_mut(0).remove("test:atk");
        }
        _ => {
            b.lose_hp(0, 20_000_000., None, &[]);
        }
    }
    for _ in 0..60 {
        step(&mut b, 1);
        if b.actors()[j].hp() < hp {
            break;
        }
    }
    hp - b.actors()[j].hp()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_shot_keeps_the_atk_of_an_operator_that_left() {
    let full = shot_damage("chess_char_2_02_a", 0, "stays");
    assert!(full > 0.);
    assert_eq!(shot_damage("chess_char_2_02_a", 0, "leaves"), full);
    assert!(shot_damage("chess_char_2_02_a", 0, "buff") < full);
    let full = shot_damage("chess_char_6_02_a", 2, "stays");
    assert!(full > 0.);
    assert_eq!(shot_damage("chess_char_6_02_a", 2, "buff"), full);
}
