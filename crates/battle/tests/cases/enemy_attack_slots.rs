// An enemy has two basic attacks: one for the ground it walks, one for the unit that blocks it. Every expected
// number below is the frame of the clip's attack event, plus the frame that sees it.
use crate::attack_field::{board_spec, build_board, defender, step};
use crate::summon_field::enemies;
use crate::support;

use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff, RedeployCost};
use simcore_model::combat::DamageType;

/// One enemy walking up to the crate that stands on its route and blocks it, with the operator out of its reach.
/// Nothing takes damage. `free`: nothing can block the enemy, and the operator stands beside its route.
fn field(key: &str, free: bool) -> (Battle, usize) {
    field_beside(key, free, None)
}

fn field_beside(key: &str, free: bool, beside: Option<i32>) -> (Battle, usize) {
    attack_board(key, free, beside, false)
}

fn attack_board(key: &str, free: bool, beside: Option<i32>, later_wave: bool) -> (Battle, usize) {
    let mut spec = crate::base_spec();
    spec["spawns"] =
        json!([{"time": 0, "enemyKey": key, "count": 1, "interval": 0.5, "routeIndex": 0}]);
    if later_wave {
        spec["spawns"].as_array_mut().unwrap().push(json!({
            "time": 60, "enemyKey": "enemy_1007_slime", "count": 1, "interval": 0.5, "routeIndex": 0,
        }));
    }
    let unit = if free {
        json!({"row": 10, "col": 8})
    } else {
        json!({})
    };
    crate::apply_unit(&mut spec, unit);
    if let Some(col) = beside {
        let units = spec["players"][0]["units"].as_array_mut().unwrap();
        let mut second = units[0].clone();
        (second["uid"], second["col"]) = (json!(99), json!(col));
        units.push(second);
    }
    let data = crate::resolve(&spec);
    let mut b = support::build(&spec, &data).unwrap();
    if free {
        b.hooks_mut().on_enemy_spawn.on(0, false, |b, i, _| {
            let mut buff = Buff::new("test:free", Value::Null);
            buff.persist = true;
            buff.flags = json!({"unblockable": true});
            b.actor_mut(i).put(buff);
        });
    }
    loop {
        support::step(&mut b).unwrap();
        for i in 0..b.actors().len() {
            let mut buff = Buff::new("test:sturdy", json!({"physTakenMul": 0, "artsTakenMul": 0}));
            buff.persist = true;
            b.actor_mut(i).put(buff);
        }
        if let Some(i) = b.actors().iter().position(|a| a.key() == key) {
            if free {
                for _ in 0..SETTLE {
                    hold(&mut b, i);
                    support::step(&mut b).unwrap();
                }
                hold(&mut b, i);
            }
            return (b, i);
        }
    }
}

/// An enemy made unblockable leaves the crate within these frames.
const SETTLE: u32 = 3;

/// No attack under way, and the next one ready.
fn hold(b: &mut Battle, i: usize) {
    b.actor_mut(i).interrupt_swing();
    b.actor_mut(i).reset_attack_cooldown();
}

/// Locked targets and attacks made.
fn row(b: &Battle, i: usize) -> (usize, u64) {
    let actor = &b.dump()["actors"][i];
    let locked = actor["swingTargets"].as_array().unwrap().len();
    (locked, actor["stats"]["attacks"].as_u64().unwrap())
}

/// Frames from the cast to the strike of the first `n` attacks the enemy begins free, or blocked.
fn strikes(key: &str, free: bool, n: usize) -> Vec<u32> {
    let (mut b, i) = field(key, free);
    strikes_of(&mut b, i, free, n)
}

fn strikes_of(b: &mut Battle, i: usize, free: bool, n: usize) -> Vec<u32> {
    let (mut cast, mut found, mut made, mut was_free) = (None, Vec::new(), row(b, i).1, b.actors()[i].blocker().is_none());
    for _ in 0..60 * 30 {
        let (locked, attacks) = row(b, i);
        if attacks > made {
            made = attacks;
            found.extend(cast.take().flatten().map(|cast| b.tick - cast));
            if found.len() == n {
                return found;
            }
        }
        if locked > 0 && cast.is_none() {
            // an attack the enemy begins on its way to the block does not count
            cast = Some((was_free == free).then_some(b.tick));
        }
        was_free = b.actors()[i].blocker().is_none();
        support::step(b).unwrap();
    }
    panic!("{}: {found:?} of {n} attacks", b.actors()[i].key());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_blocked_enemy_strikes_with_its_close_attack_and_a_free_one_with_its_ranged_attack() {
    // The skull shredder's close attack has no cap on its scale: over its 3 s interval the 2.566667 s clip plays
    // 1.17 times as long.
    let expected = [
        ("enemy_1500_skulsr", 15, 62),
        ("enemy_2005_axetro", 26, 14),
        ("enemy_1272_nhtank", 16, 12),
        ("enemy_1512_mcmstr", 22, 18),
        ("enemy_2048_smgrd", 32, 29),
    ];
    let found =
        expected.map(|(key, ..)| (key, strikes(key, true, 1)[0], strikes(key, false, 1)[0]));
    assert_eq!(found, expected);
}

/// Frames from an attack's strike to its first hit: on a blocker half a tile away, or `free` on the operator a tile away.
fn flight(key: &str, free: bool) -> u32 {
    let (mut b, i) = field(key, free);
    b.hooks_mut().on_damage_taken.on(0, false, move |b, j, d, _| {
        if d.source == Some(i) && d.is_attack() {
            let tick = b.tick;
            b.content_mut().get_or_default::<Vec<(usize, u32)>>().push((j, tick));
        }
    });
    let mut struck = None;
    for _ in 0..60 * 30 {
        let (made, blocker) = (row(&b, i).1, b.actors()[i].blocker());
        if let Some(blocker) = blocker {
            let (x, y) = b.actors()[blocker].position();
            b.actor_mut(i).set_position((x + 0.5, y));
        }
        support::step(&mut b).unwrap();
        if row(&b, i).1 > made && struck.is_none() && free == blocker.is_none() {
            let now = b.tick - 1;
            b.content_mut().get_or_default::<Vec<(usize, u32)>>().retain(|&(_, tick)| tick == now);
            struck = Some(now);
        }
        if let (Some(tick), Some(&(_, hit))) = (struck, b.content().get::<Vec<(usize, u32)>>().and_then(|v| v.first())) {
            return hit - tick;
        }
    }
    panic!("{key}: nothing hit");
}

// An enemy that shoots while blocked throws its projectile at a blocker it touches as well, at the projectile's own
// speed; one with a melee attack for its blocker, or only a melee attack with a range, strikes on the event.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_ranged_attack_flies_to_a_blocker_too() {
    let expected = [
        ("enemy_1305_mhslim", 7, 4),
        ("enemy_1168_dumage", 3, 2),
        ("enemy_1019_jshoot", 3, 0),
        ("enemy_2008_flking", 7, 0),
        ("enemy_1501_demonk", 0, 0),
    ];
    let found = expected.map(|(key, ..)| (key, flight(key, true), flight(key, false)));
    assert_eq!(found, expected);
}

// The two slugs strike 0.667 s into their clip.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_burning_slugs_strike_at_their_own_event() {
    for key in ["enemy_1305_mhslim", "enemy_1305_mhslim_2"] {
        assert_eq!((strikes(key, true, 1)[0], strikes(key, false, 1)[0]), (21, 21), "{key}");
    }
}

// Each mode has its own attacks.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_enemy_strikes_with_the_clip_of_its_present_mode() {
    let expected = [
        ("enemy_1213_mtrsnp", vec![16, 17]),
        ("enemy_1216_cansld", vec![41, 41, 26]),
        ("enemy_1219_mtrbty", vec![13, 16]),
        ("enemy_1388_wingnt", vec![18, 15]),
        ("enemy_10044_wintun", vec![15, 15]),
    ];
    let found = expected.clone().map(|(key, of)| (key, strikes(key, false, of.len())));
    assert_eq!(found, expected);
}

/// Frames from the cast to the strike of the first attack an enemy begins after `change` and `seconds`.
fn strike_after(key: &str, free: bool, change: fn(&mut Battle, usize), seconds: usize) -> u32 {
    let (mut b, i) = field(key, free);
    change(&mut b, i);
    for _ in 0..30 * seconds {
        support::step(&mut b).unwrap();
    }
    strikes_of(&mut b, i, free, 1)[0]
}

// The jailer reborn plays its 1 s clip over all of its 2.5 s interval, and the wolf its 2 s one. The nucleus fights
// once it is hurt, the bone spike has another face while it is seen, and the translator strikes as a caster after four
// Arts hits.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_enemy_that_changed_its_form_strikes_with_the_clip_of_the_new_one() {
    let fall: fn(&mut Battle, usize) = |b, i| {
        b.lose_hp(i, 1e9, Some(0), &[]);
    };
    let found = [
        strike_after("enemy_1516_jakill", false, fall, 8),
        strike_after("enemy_1535_wlfmster", false, fall, 45),
        strike_after("enemy_1439_dslntf", false, |b, i| { b.lose_hp(i, 1., Some(0), &[]); }, 0),
        strike_after("enemy_9008_acbunn", true, |b, i| {
            let mut seen = Buff::new("test:seen", Value::Null);
            seen.persist = true;
            seen.flags = json!({"reveal": true});
            b.actor_mut(i).put(seen);
        }, 1),
    ];
    assert_eq!(found, [43, 24, 17, 23]);
    // Neighbour: unseen, the bone spike keeps its first face.
    assert_eq!(strikes("enemy_9008_acbunn", true, 2), [17, 17]);

    let mut b = build_board(board_spec(vec![defender(8)], "enemy_10081_mpplai", 10, 1));
    step(&mut b, 16);
    let i = enemies(&b)[0];
    for _ in 0..4 {
        b.deal_damage(i, crate::support::ordinary_damage(Some(0), DamageType::Arts, 10.));
    }
    assert_eq!(strikes_of(&mut b, i, true, 1), [21]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn tremble_interrupts_only_the_blocked_main_ability_on_application() {
    for (key, early, interrupted) in [
        ("enemy_1158_divman", true, false),
        ("enemy_1500_skulsr", false, false),
        ("enemy_1158_divman", false, true),
    ] {
        let mut spec = board_spec(vec![defender(4)], key, 5, 1);
        spec["enemyOverrides"][key]["stats"]["atk"] = json!(100);
        let mut b = build_board(spec);
        step(&mut b, 16);
        let i = enemies(&b)[0];
        hold(&mut b, i);
        let tremble = |b: &mut Battle| {
            assert!(b.status(0, i, simcore_model::combat::Status::Tremble, 5.));
        };
        if early {
            tremble(&mut b);
        }
        for _ in 0..90 {
            support::step(&mut b).unwrap();
            if row(&b, i).0 > 0 {
                break;
            }
        }
        let (locked, before) = row(&b, i);
        assert!(locked > 0 && b.actors()[i].blocker().is_none());
        b.reposition_enemy(i, (4.5, 9.));
        b.search_blockees(0);
        assert_eq!(b.actors()[i].blocker(), Some(0));
        if !early {
            tremble(&mut b);
        }
        for _ in 0..30 {
            support::step(&mut b).unwrap();
        }
        assert_eq!(row(&b, i).1 - before, u64::from(!interrupted), "{key} early={early}");
    }
}

// Neighbour: a shooter whose two attacks play the same clip keeps one timing.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_enemy_with_one_clip_strikes_alike_blocked_or_free() {
    let key = "enemy_1158_divman";
    assert_eq!(
        (strikes(key, true, 1), strikes(key, false, 1)),
        (vec![15], vec![15])
    );
}

// The greatswordsman draws back only for the first attack of a fight: 0.9 s, then 0.5 s.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_greatsword_opens_with_a_wind_up_and_goes_on_without_it() {
    assert_eq!(strikes("enemy_1010_demon", false, 3), [28, 16, 16]);
}

/// Frames from the enemy's first cast to its first strike, when its first choice of target leaves three frames in.
/// Two operators stand in its reach.
fn strike_after_the_first_target_left(key: &str, extra_targets: u32) -> u32 {
    strike_after_a_change(key, extra_targets, |b, j| b.knock_out(j))
}

fn strike_after_a_change(key: &str, extra_targets: u32, change: fn(&mut Battle, usize)) -> u32 {
    let mut spec = crate::base_spec();
    spec["spawns"] =
        json!([{"time": 0, "enemyKey": key, "count": 1, "interval": 0.5, "routeIndex": 0}]);
    spec["players"][0]["units"] = json!([(1, 10), (2, 9)].map(|(uid, row)| json!({
        "uid": uid, "kind": "chess", "chessId": "chess_char_1_10_a", "row": row, "col": 8, "dir": "RIGHT",
        "items": [], "skillIndex": 1, "potential": 6
    })));
    let data = crate::resolve(&spec);
    let mut b = support::build(&spec, &data).unwrap();
    let (mut cast, mut arrived) = (None, 0);
    for _ in 0..60 * 30 {
        support::step(&mut b).unwrap();
        let Some(i) = b.actors().iter().position(|a| a.key() == key) else {
            continue;
        };
        for i in 0..b.actors().len() {
            let mut buff = Buff::new("test:sturdy", json!({"physTakenMul": 0, "artsTakenMul": 0}));
            buff.persist = true;
            b.actor_mut(i).put(buff);
        }
        let mut buff = Buff::new("test:free", json!({ "maxTargets": extra_targets }));
        buff.persist = true;
        buff.flags = json!({"unblockable": true});
        b.actor_mut(i).put(buff);
        if arrived < SETTLE {
            arrived += 1;
            hold(&mut b, i);
            continue;
        }
        let (locked, attacks) = row(&b, i);
        if attacks > 0 {
            return b.tick - cast.unwrap();
        }
        if locked > 0 && cast.is_none() {
            cast = Some(b.tick);
        }
        if cast.is_some_and(|cast| b.tick == cast + 3) {
            let mut choice = vec![0, 1];
            b.sort_enemy_attack_targets(i, &mut choice);
            change(&mut b, choice[0]);
        }
    }
    panic!("{key}: no attack");
}

// The event is at 0.466667 s: the strike is the 15th frame. The target locked at the cast has left, so it hits
// nobody; two frames later, walking again, the enemy casts at the operator who stayed and strikes 15 frames later.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_attack_whose_target_left_hits_nobody_and_starts_again() {
    assert_eq!(
        strike_after_the_first_target_left("enemy_1158_divman", 0),
        32
    );
}

// A target nobody could choose any more is still struck by the attack that has locked it.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_locked_target_is_struck_though_it_can_no_longer_be_chosen() {
    let vanish = |b: &mut Battle, j: usize| {
        let mut buff = Buff::new("test:vanish", Value::Null);
        buff.persist = true;
        buff.flags = json!({"untargetable": true});
        b.actor_mut(j).put(buff);
        let gone = 1 - j;
        b.knock_out(gone);
    };
    assert_eq!(strike_after_a_change("enemy_1158_divman", 0, vanish), 15);
}

// Knocking out the target breaks the lock even if it redeploys before the strike.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_locked_target_deployed_again_is_not_struck() {
    let again = |b: &mut Battle, j: usize| {
        b.knock_out(j);
        assert!(b.redeploy_home(j, RedeployCost::Free));
    };
    assert_eq!(strike_after_a_change("enemy_1158_divman", 0, again), 32);
}

// Neighbours: an attack at two targets still strikes the one who stayed, and the artillery spotter takes its
// target only at the strike.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_attack_with_a_target_left_strikes_on_time() {
    assert_eq!(
        strike_after_the_first_target_left("enemy_1158_divman", 1),
        15
    );
    assert_eq!(
        strike_after_the_first_target_left("enemy_1112_emppnt", 0),
        11
    );
}

/// Who the attacks of 昆图斯 hit.
#[derive(Debug, Default)]
struct Struck(Vec<usize>);

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn quintus_strikes_only_the_two_she_began_with() {
    let struck = |leaves: bool, taunt: i32| {
        let key = "enemy_1521_dslily";
        let mut spec = crate::base_spec();
        spec["spawns"] =
            json!([{"time": 0, "enemyKey": key, "count": 1, "interval": 0.5, "routeIndex": 0}]);
        spec["players"][0]["units"] = json!([(1, 10), (2, 9), (3, 11)].map(|(uid, row)| json!({
            "uid": uid, "kind": "chess", "chessId": "chess_char_1_10_a", "row": row, "col": 8, "dir": "RIGHT",
            "items": [], "skillIndex": 1, "potential": 6
        })));
        let data = crate::resolve(&spec);
        let mut b = support::build(&spec, &data).unwrap();
        for i in 0..3 {
            let mut buff = Buff::new("test:sturdy", json!({"defFlat": 1000 * i, "physTakenMul": 0, "artsTakenMul": 0}));
            buff.persist = true;
            b.actor_mut(i).put(buff);
        }
        let mut provoking = Buff::new("test:taunt", json!({"taunt": taunt}));
        provoking.persist = true;
        b.actor_mut(0).put(provoking);
        b.hooks_mut().on_damage_hit.on(-1000, false, |b, target, d| {
            if d.is_attack() && d.source.is_some_and(|i| b.actors()[i].is_enemy()) {
                b.content_mut().get_or_default::<Struck>().0.push(target);
            }
        });
        let boss = loop {
            support::step(&mut b).unwrap();
            if let Some(i) = b.actors().iter().position(|a| a.key() == key)
                && row(&b, i).0 > 0
            {
                break i;
            }
        };
        b.content_mut().insert(Struck::default());
        for frame in 0..40 {
            if frame == 3 && leaves {
                b.knock_out(2);
            }
            support::step(&mut b).unwrap();
        }
        assert_eq!(row(&b, boss).1, 1);
        std::mem::take(&mut b.content_mut().get_or_default::<Struck>().0)
    };
    assert_eq!((struck(false, 0), struck(true, 0)), (vec![2, 1], vec![1]));
    // The lowest defence of the three, but a taunt of 1.
    assert_eq!(struck(false, 1), [0, 2]);
}

/// Frames from the first cast to its strike under a 迟钝 of 40%.
fn slowed_strike(key: &str) -> u32 {
    let (mut b, i) = field(key, true);
    let mut quiet = Buff::new("test:no-blink", Value::Null);
    quiet.flags = json!({"disarm": true});
    b.actor_mut(0).put(quiet);
    for _ in 0..60 * 30 {
        b.apply_strongest(
            i,
            "slowdown",
            5.,
            0.4,
            json!({"movePct": -0.4, "aspdPct": -0.4}),
            None,
        );
        let (locked, attacks) = row(&b, i);
        assert_eq!(attacks, 0, "{key}");
        if locked > 0 {
            let cast = b.tick;
            while row(&b, i).1 == 0 {
                assert!(b.tick < cast + 300 && b.result.is_none(), "{key}: no strike");
                support::step(&mut b).unwrap();
            }
            return b.tick - cast;
        }
        support::step(&mut b).unwrap();
    }
    panic!("{key}: no attack");
}

// Slowed to 0.6 a clip takes 1 / 0.6 times as long, except the two whose attack a slowdown does not touch: those
// keep their clip, which 聆风猎手 only plays 1.2 / 1.3 as long while its interval is that short.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_slowdown_stretches_an_attack_only_where_its_record_says_so() {
    let keys = ["enemy_1517_xi", "enemy_2135_shkrbt", "enemy_1158_divman"];
    assert_eq!(keys.map(|key| strikes(key, true, 1)[0]), [16, 13, 15]);
    assert_eq!(keys.map(slowed_strike), [16, 14, 24]);
}

fn struck_after_a_taunt(key: &str) -> (usize, Vec<usize>) {
    let mut spec = crate::base_spec();
    spec["spawns"] =
        json!([{"time": 0, "enemyKey": key, "count": 1, "interval": 0.5, "routeIndex": 0}]);
    spec["players"][0]["units"] = json!([(1, 10), (2, 9)].map(|(uid, row)| json!({
        "uid": uid, "kind": "chess", "chessId": "chess_char_1_10_a", "row": row, "col": 8, "dir": "RIGHT",
        "items": [], "skillIndex": 1, "potential": 6
    })));
    let data = crate::resolve(&spec);
    let mut b = support::build(&spec, &data).unwrap();
    b.hooks_mut().on_damage_hit.on(-1000, false, |b, target, d| {
        if d.is_attack() && d.source.is_some_and(|i| b.actors()[i].is_enemy()) {
            b.content_mut().get_or_default::<Struck>().0.push(target);
        }
    });
    let (mut cast, mut arrived) = (None, 0);
    for _ in 0..60 * 30 {
        support::step(&mut b).unwrap();
        let Some(i) = b.actors().iter().position(|a| a.key() == key) else {
            continue;
        };
        let mut buff = Buff::new("test:free", Value::Null);
        buff.persist = true;
        buff.flags = json!({"unblockable": true});
        b.actor_mut(i).put(buff);
        if arrived < SETTLE {
            arrived += 1;
            hold(&mut b, i);
            continue;
        }
        if row(&b, i).0 > 0 && cast.is_none() {
            let mut choice = vec![0, 1];
            b.sort_enemy_attack_targets(i, &mut choice);
            b.actor_mut(choice[1]).put(Buff::new("test:taunt", json!({"taunt": 1})));
            cast = Some(choice[0]);
        }
        let struck = &b.content_mut().get_or_default::<Struck>().0;
        if !struck.is_empty() {
            return (cast.unwrap(), struck.clone());
        }
    }
    panic!("{key}: nobody hit");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_attack_that_searches_again_keeps_the_target_it_began_with() {
    let (first, struck) = struck_after_a_taunt("enemy_10123_uareap");
    assert_eq!(struck[0], first);
}

// The unblocked sniper targets ground units only.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_walk_only_attack_passes_a_flying_operator_over() {
    let struck = |flying: bool| {
        let (mut b, i) = field("enemy_1183_mlasrt", true);
        for _ in 0..10 * 30 {
            b.actor_mut(0).set_flying_ally(flying);
            support::step(&mut b).unwrap();
            if row(&b, i).1 > 0 {
                return true;
            }
        }
        false
    };
    assert_eq!((struck(false), struck(true)), (true, false));
}

// The shell flies on to where its target stood: the operator beside that place is hit though the target has left.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_shell_lands_where_its_target_fell() {
    #[derive(Debug, Default)]
    struct Hit(Vec<usize>);
    for key in ["enemy_10122_uacann_2", "enemy_1203_sfhu", "enemy_1216_cansld"] {
        let (mut b, i) = field_beside(key, true, Some(7));
        b.hooks_mut().on_damage_landing.on(0, false, |b, j, d, _| {
            if d.source.is_some_and(|i| b.actors()[i].is_enemy()) {
                b.content_mut().get_or_default::<Hit>().0.push(j);
            }
        });
        let mut target = None;
        for _ in 0..30 * 30 {
            b.edit_projectiles(|shot| {
                target = target.or(shot.target.filter(|_| shot.source == Some(i)));
                true
            });
            if target.is_some() {
                break;
            }
            support::step(&mut b).unwrap();
        }
        let target = target.unwrap();
        let other = (0..b.actors().len()).find(|&j| b.actors()[j].is_operator() && j != target).unwrap();
        b.lose_hp(target, 20_000_000., None, &[]);
        for _ in 0..60 {
            support::step(&mut b).unwrap();
        }
        assert_eq!(b.content().get::<Hit>().map(|h| h.0.clone()), Some(vec![other]), "{key}");
    }
}

/// Frames between the two blows of the enemy's first attack on operator 0 after `change` and `seconds`; with `stun`, the
/// enemy is stunned between them.
fn blows_of_one_attack(key: &str, change: fn(&mut Battle, usize), seconds: usize, stun: bool) -> Vec<u32> {
    #[derive(Debug, Default)]
    struct Blows(Vec<u32>);
    let (mut b, i) = field(key, false);
    change(&mut b, i);
    step(&mut b, 30 * seconds);
    b.hooks_mut().on_damage_hit.on(-1000, false, move |b, _, d| {
        let tick = b.tick;
        if d.source == Some(i) && d.is_attack() {
            b.content_mut().get_or_default::<Blows>().0.push(tick);
        }
    });
    let made = row(&b, i).1;
    while row(&b, i).1 == made {
        b.content_mut().insert(Blows::default());
        step(&mut b, 1);
    }
    if stun {
        assert!(b.status(0, i, simcore_model::combat::Status::Stun, 0.5));
    }
    step(&mut b, 20);
    let blows = &b.content().get::<Blows>().unwrap().0;
    blows.iter().map(|t| t - blows[0]).collect()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_two_blows_of_an_attack_come_on_their_own_events() {
    let fall: fn(&mut Battle, usize) = |b, i| {
        b.lose_hp(i, 1e9, Some(0), &[]);
    };
    let blows = |stun| {
        [
            blows_of_one_attack("enemy_1535_wlfmster", fall, 45, stun),
            blows_of_one_attack("enemy_10118_ymgprc", |_, _| {}, 0, stun),
        ]
    };
    assert_eq!(blows(false), [vec![0, 12], vec![0, 12]]);
    assert_eq!(blows(true), [vec![0], vec![0]]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn shell_keeps_its_splash_after_launcher_leaves() {
    #[derive(Debug, Default)]
    struct Contacts(Vec<(usize, Option<usize>, Option<usize>, f64)>);
    let mut broken = Vec::new();
    for key in [
        "enemy_1203_sfhu", "enemy_10122_uacann_2", "enemy_1216_cansld",
        "enemy_2008_flking", "enemy_1500_skulsr", "enemy_1512_mcmstr",
    ] {
        let (mut b, i) = attack_board(key, true, Some(7), true);
        let mut target = None;
        for _ in 0..900 {
            support::step(&mut b).unwrap();
            b.edit_projectiles(|p| {
                if p.source == Some(i) { target = p.target; }
                true
            });
            if target.is_some() { break; }
        }
        let target = target.unwrap_or_else(|| panic!("{key} never fired"));
        let other = b.actors().iter().enumerate().find(|(j, a)| *j != target && a.is_operator()).unwrap().0;
        b.absorb_enemy(i);
        assert!(!b.actors()[i].alive, "{key}");
        b.hooks_mut().on_damage_hit.on(0, false, move |b, j, hit| {
            if hit.credit == Some(i) && (hit.is_attack() || hit.tags.contains(&"splash")) {
                assert!(hit.source_attack().is_some(), "every contact carries the cast");
                b.content_mut().get_or_default::<Contacts>().0.push((j, hit.source, hit.killer, hit.amount));
            }
        });
        step(&mut b, 60);
        let hits = &b.content_mut().get_or_default::<Contacts>().0;
        if hits.len() != 2 || hits[0].0 != other || hits[1].0 != target
            || hits.iter().any(|(_, s, k, n)| s.is_some() || k.is_some() || *n <= 0.)
            || (hits[0].3 - hits[1].3).abs() > 1e-6
        {
            broken.push((key, hits.clone()));
        }
    }
    assert!(broken.is_empty(), "{broken:?}");
}
