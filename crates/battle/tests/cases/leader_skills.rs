use crate::support;
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff};
use simcore_model::combat::{DamageType, Status};

#[derive(Clone, Copy, Debug)]
struct Hit {
    time: f64,
    target: usize,
    attack: bool,
    ignored: f64,
}
#[derive(Debug, Default)]
struct Hits(Vec<Hit>);

fn stage(key: &str, at: (f64, f64), tiles: &[(i64, i64)], skills: Value) -> (Battle, usize) {
    stage_with(&[key], at, tiles, skills)
}

/// `stage` with more enemies after the first of `keys`, waiting where they came in.
fn stage_with(keys: &[&str], at: (f64, f64), tiles: &[(i64, i64)], skills: Value) -> (Battle, usize) {
    let key = keys[0];
    let spawns: Vec<_> =
        keys.iter().map(|key| json!({"enemyKey": key, "routeIndex": 0, "time": 0, "count": 1})).collect();
    let units: Vec<_> = (0..tiles.len())
        .map(|i| {
            json!({"uid": i + 1, "kind": "chess", "chessId": "chess_char_1_10_a", "row": tiles[i].0,
                "col": tiles[i].1, "dir": "RIGHT", "items": []})
        })
        .collect();
    let mut row = json!({"stats": {"maxHp": 1e6}});
    if !skills.is_null() {
        row["skills"] = skills;
    }
    let spec = json!({
        "version":"act3autochess@V3_1_1", "stageId":"act3autochess_m01", "seed":7, "modeId":"mode_training_2",
        "kind":"boss", "round":14, "rect":{"r0":0,"r1":5,"c0":0,"c1":20},
        "boss":{"poolMax":996000,"poolHp":996000},
        "players":[{"playerId":"ai_0","seat":0,"side":"L","units":units}],
        "spawns":spawns,
        "routes":[{"motion":"WALK","start":[3,10],"end":[3,2],"steps":[{"t":"wait","s":999}]}],
        "enemyOverrides":{key:row}
    });
    let pack = support::pack();
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    let mut b = support::build(&spec, &data).unwrap();
    for i in 0..tiles.len() {
        let mut tank = Buff::new("test:tank", json!({"hpFlat": 1e9}));
        tank.persist = true;
        let a = b.actor_mut(i);
        a.put(tank);
        a.set_no_attack(true);
    }
    let mut enemy = None;
    while enemy.is_none() {
        support::step(&mut b).unwrap();
        enemy = (0..b.actors().len()).find(|&i| b.actors()[i].key() == key);
    }
    let e = enemy.unwrap();
    b.actor_mut(e).set_position(at);
    b.hooks_mut().on_damage_output.on(-900, false, move |b, target, d, _| {
        if d.source == Some(e) {
            let hit = Hit { time: b.time(), target, attack: d.is_attack(), ignored: d.def_ignore_pct };
            b.content_mut().get_or_default::<Hits>().0.push(hit);
        }
    });
    (b, e)
}

fn step(b: &mut Battle) {
    support::step(b).unwrap();
}

/// Step until `done`, for at most `seconds`: the time then.
fn until(b: &mut Battle, seconds: f64, done: impl Fn(&Battle) -> bool) -> f64 {
    let end = b.time() + seconds;
    while !done(b) {
        assert!(b.time() < end && b.result.is_none(), "not in {seconds} s: {:?}", hits(b));
        step(b);
    }
    b.time()
}

fn run(b: &mut Battle, seconds: f64) {
    let end = b.time() + seconds - 1e-6;
    while b.time() < end {
        step(b);
    }
}

fn hits(b: &Battle) -> Vec<Hit> {
    b.content().get::<Hits>().map_or_else(Vec::new, |h| h.0.clone())
}

fn has(b: &Battle, i: usize, key: &str) -> bool {
    b.actors()[i].buffs().iter().any(|buff| buff.key == key)
}

fn hurt(b: &mut Battle, i: usize, share: f64) {
    let mut hit = crate::support::ordinary_damage(None, DamageType::True, b.actors()[i].max_hp() * share);
    hit.ignore_select = true;
    b.deal_damage(i, hit);
}

fn disarmed(b: &mut Battle, i: usize) {
    let mut calm = Buff::new("test:calm", Value::Null);
    calm.persist = true;
    calm.flags = json!({"disarm": true, "noMove": true});
    b.actor_mut(i).put(calm);
}

const MOUSEK: &str = "enemy_1509_mousek";

/// The king with only `skill`, and the first operator the one it aims at (the highest or the lowest maximum HP).
fn mousek(skill: Value, tiles: &[(i64, i64)], hp: f64) -> (Battle, usize) {
    let (mut b, e) = stage(MOUSEK, (10., 3.), tiles, json!([skill]));
    let mut aim = Buff::new("test:aim", json!({"hpFlat": hp}));
    aim.persist = true;
    b.actor_mut(0).put(aim);
    (b, e)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mousek_drift_sand_reaches_three_tiles_each_way() {
    let skill = json!({"prefabKey": "DriftSand", "initCooldown": 2, "cooldown": 99, "bb": {"damage": 800}});
    let (mut b, _) = mousek(skill, &[(3, 8), (3, 11), (4, 3), (3, 12), (4, 9)], 1e9);
    b.actor_mut(2).set_position((8., 0.));
    until(&mut b, 20., |b| hits(b).iter().any(|h| !h.attack));
    let mut struck: Vec<_> = hits(&b).iter().filter(|h| !h.attack).map(|h| h.target).collect();
    struck.sort();
    assert_eq!(struck, [0, 1, 2]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mousek_sand_storm_stays_where_it_fell() {
    let skill = json!({"prefabKey": "SandStorm", "initCooldown": 2, "cooldown": 99,
        "bb": {"damage": 70, "atk": -0.7, "duration": 15}});
    let (mut b, e) = mousek(skill, &[(3, 8), (3, 1), (4, 1)], -5e8);
    let mut strong = Buff::new("test:strong", json!({"atkPct": 1.}));
    strong.persist = true;
    b.actor_mut(1).put(strong);
    let attack = b.actors()[1].attack();
    let first = until(&mut b, 20., |b| hits(b).iter().any(|h| !h.attack));
    run(&mut b, 0.5);
    // Its first target walks off and the second comes, after the king is gone.
    b.actor_mut(0).set_position((2., 3.));
    b.actor_mut(1).set_position((9., 4.));
    hurt(&mut b, e, 2.);
    assert!(!b.actors()[e].is_alive());
    run(&mut b, 1.);
    assert!((b.actors()[1].attack() - attack * 0.3).abs() < 1e-6, "{} of {attack}", b.actors()[1].attack());
    run(&mut b, 14.);
    assert!(has(&b, 1, "ab:sandStorm"));
    run(&mut b, 1.);
    let strikes = |target| {
        hits(&b).iter().filter(|h| !h.attack && h.target == target).map(|h| (h.time - first).round() as i32).collect::<Vec<_>>()
    };
    assert_eq!((strikes(0), strikes(1), strikes(2)), (vec![0], (1..15).collect(), vec![]));
    // The hit at 1 s set the expiry at 16 s, even though the last hit was at 14 s.
    assert!(!has(&b, 1, "ab:sandStorm"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn jakill_frees_the_prisoners_once_it_is_reborn() {
    let key = "enemy_1516_jakill";
    let prisoner = "enemy_1116_liprr";
    let (mut b, e) = stage_with(&[key, prisoner], (10., 3.), &[(3, 1)], Value::Null);
    until(&mut b, 5., |b| b.actors().iter().any(|a| a.key() == prisoner));
    let p = b.actors().iter().position(|a| a.key() == prisoner).unwrap();
    hurt(&mut b, e, 2.);
    assert!(has(&b, e, "ab:reborn"));
    step(&mut b);
    assert!(!has(&b, p, "ab:liberty"));
    until(&mut b, 10., |b| !has(b, e, "ab:reborn"));
    step(&mut b);
    assert!(has(&b, p, "ab:liberty"));
}

const MACE: &str = "enemy_1525_blkswb";

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mace_second_blow_is_a_basic_attack_on_the_next_frame() {
    let (mut b, e) = stage(MACE, (9.5, 3.), &[(3, 9)], json!([]));
    hurt(&mut b, e, 2.);
    until(&mut b, 10., |b| !has(b, e, "ab:reborn"));
    until(&mut b, 10., |b| hits(b).len() >= 2);
    let blows = hits(&b);
    assert!(blows[0].attack && blows[1].attack, "{blows:?}");
    assert!((blows[1].time - blows[0].time - b.dt()).abs() < 1e-6, "{blows:?}");
}

fn circles(second: &str) -> Value {
    json!([{"prefabKey": second, "initCooldown": 1, "cooldown": 99, "bb": {"atk_scale": 1, "range_radius": 1.5}}])
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mace_circle_attack_strikes_on_its_clip_and_twice_in_the_second_form() {
    for (skill, second, strikes, ignored) in [("CircleAttack", false, 1, 0.2), ("CircleAttack2", true, 2, 0.4)] {
        let (mut b, e) = stage(MACE, (9., 3.), &[(3, 9), (4, 9)], circles(skill));
        if second {
            hurt(&mut b, e, 2.);
            until(&mut b, 10., |b| !has(b, e, "ab:reborn"));
        }
        until(&mut b, 20., |b| hits(b).iter().any(|h| !h.attack && h.target == 1));
        run(&mut b, 1.);
        let struck: Vec<_> = hits(&b).into_iter().filter(|h| !h.attack && h.target == 1).collect();
        assert_eq!(struck.len(), strikes, "{struck:?}");
        assert!(struck.iter().all(|h| h.ignored == 0.));
        let blocker = hits(&b).into_iter().filter(|h| h.target == 0 && h.time == struck[0].time).last().unwrap();
        assert!((blocker.ignored - ignored).abs() < 1e-9, "{blocker:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mace_blink_hurts_its_blocker_alone_and_a_little_later() {
    for (key, second, strikes) in [("Blink", false, 1), ("Blink2", true, 2)] {
        let skill = json!([{"prefabKey": key, "initCooldown": 1, "cooldown": 99, "bb": {"dist": 1.5, "atk_scale": 1.5}}]);
        let (mut b, e) = stage(MACE, (9.5, 3.), &[(3, 9), (3, 8)], skill);
        if second {
            hurt(&mut b, e, 2.);
            until(&mut b, 10., |b| !has(b, e, "ab:reborn"));
        }
        let gone = until(&mut b, 10., |b| has(b, e, "ab:blink"));
        let origin = b.actors()[e].position();
        run(&mut b, 0.2);
        assert_eq!(b.actors()[e].position(), origin);
        run(&mut b, 0.15);
        assert!((origin.0 - b.actors()[e].position().0 - 1.5).abs() < 1e-6);
        run(&mut b, 0.25);
        assert!(!has(&b, e, "ab:blink"));
        let struck: Vec<_> = hits(&b).into_iter().filter(|h| !h.attack && h.time > gone).collect();
        assert_eq!(struck.iter().map(|h| h.target).collect::<Vec<_>>(), vec![0; strikes]);
        assert!(struck.iter().all(|h| (h.time - gone - 0.3).abs() < 0.05), "{struck:?} after {gone}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mace_blink_waits_for_the_next_combat_turn() {
    let skill = json!([{"prefabKey":"Blink","initCooldown":1,"cooldown":99,"bb":{"dist":1.5}}]);
    let (mut b, e) = stage(MACE, (9.5, 3.), &[(3, 9)], skill);
    let gone = until(&mut b, 10., |b| has(b, e, "ab:blink"));
    assert!(hits(&b).iter().any(|h| h.attack));
    assert!(gone >= b.actors()[e].interval() - b.dt(), "{gone}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mace_clears_skill_points_past_each_quarter_and_stops_them() {
    let (mut b, e) = stage(MACE, (9., 3.), &[(3, 8)], json!([]));
    hurt(&mut b, e, 2.);
    until(&mut b, 10., |b| !has(b, e, "ab:reborn"));
    until(&mut b, 15., |b| !has(b, e, "ab:reborn:inv"));
    b.hooks_mut().on_status_applied.on(0, false, |b, _, _, event, _| {
        if event.status == Status::Disarm {
            *b.content_mut().get_or_default::<u32>() += 1;
        }
    });
    let waves = |b: &Battle| b.content().get::<u32>().copied().unwrap_or(0);
    let lost = |b: &mut Battle, hp: f64| {
        let now = b.actors()[e].hp();
        b.deal_damage(e, crate::support::ordinary_damage(None, DamageType::True, now - hp));
    };
    let max = b.actors()[e].max_hp();
    b.actor_mut(e).set_enemy_hp(max);
    lost(&mut b, max * 0.75);
    assert_eq!(waves(&b), 0);
    lost(&mut b, max * 0.75 - 10.);
    assert_eq!(waves(&b), 1);
    let sp = b.actors()[0].skill_points();
    run(&mut b, 9.5);
    assert_eq!(b.actors()[0].skill_points(), sp);
    run(&mut b, 3.);
    assert!(b.actors()[0].skill_points() > sp);
    lost(&mut b, max * 0.2);
    assert_eq!(waves(&b), 2);
}

const WOLF: &str = "enemy_1535_wlfmster";

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wolf_cages_the_latest_deployed_and_recovers_sp_meanwhile() {
    let (mut b, e) = stage(WOLF, (10., 3.), &[(3, 1), (3, 2), (3, 3), (3, 4)], Value::Null);
    let caged = |b: &Battle| (0..4).filter(|&i| has(b, i, "ab:fearCage")).collect::<Vec<_>>();
    let first = until(&mut b, 70., |b| !caged(b).is_empty());
    assert_eq!(caged(&b), [1, 2, 3]);
    assert!((first - 59.4).abs() < 0.3, "{first}");
    run(&mut b, 10.);
    hurt(&mut b, e, 0.25);
    assert!(caged(&b).is_empty());
    // From the cast's end at 60 s: 55 s less the 15 SP given back, and 4.4 s of the next cast.
    let second = until(&mut b, 60., |b| !caged(b).is_empty());
    assert!((second - 104.4).abs() < 0.5, "{second}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wolf_waits_only_when_damage_breaks_the_cage() {
    for broken in [false, true] {
        let skills = json!([{"prefabKey":"FearCage","spCost":5,"bb":{
            "max_target":1,"sp":5,"hp_ratio_offset":-0.2,"duration_wait":7,"duration_s":5
        }}]);
        let (mut b, e) = stage(WOLF, (10., 3.), &[(3, 1), (3, 2)], skills);
        until(&mut b, 12., |b| has(b, 1, "ab:fearCage"));
        run(&mut b, 2.);
        let released = b.time();
        if broken {
            hurt(&mut b, e, 0.21);
        } else {
            hurt(&mut b, 1, 2.);
            assert!(!b.actors()[1].is_alive());
        }
        let next = until(&mut b, 14., |b| has(b, usize::from(broken), "ab:fearCage")) - released;
        let expected = if broken { 11.367 } else { 4.367 };
        assert!((next - expected).abs() < 0.3, "broken={broken}, next={next}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wolf_refunds_the_cage_on_the_captives_exit_frame() {
    for offset in 0..3 {
        let next = |kill| {
            let skills = json!([{"prefabKey":"FearCage","spCost":5,"bb":{
                "max_target":1,"sp":5,"hp_ratio_offset":-0.2,"duration_wait":0,"duration_s":5
            }}]);
            let (mut b, e) = stage(WOLF, (10., 3.), &[(3, 1), (3, 2)], skills);
            until(&mut b, 12., |b| has(b, 1, "ab:fearCage"));
            run(&mut b, 2.);
            for _ in 0..offset {
                step(&mut b);
            }
            if kill {
                hurt(&mut b, 1, 2.);
            } else {
                hurt(&mut b, e, 0.21);
            }
            until(&mut b, 12., |b| has(b, usize::from(!kill), "ab:fearCage"));
            b.tick
        };
        assert_eq!(next(true), next(false), "offset {offset}");
    }
}

const REID: &str = "enemy_1539_reid";

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn reid_rushes_to_its_target_first() {
    let mut spec = crate::base_spec();
    spec["stageId"] = json!("act3autochess_m04");
    spec["players"][0]["units"] = json!([{"uid": 1, "kind": "chess", "chessId": "chess_char_1_10_a", "row": 9, "col": 4,
        "dir": "RIGHT", "items": []}]);
    spec["routes"] = json!([{"motion": "WALK", "start": [9, 10], "end": [9, 2], "checkpoints": []}]);
    spec["spawns"] = json!([{"time": 0, "enemyKey": REID, "count": 1, "interval": 1, "routeIndex": 0}]);
    let mut b = support::build(&spec, &crate::resolve(&spec)).unwrap();
    until(&mut b, 30., |b| b.actors().iter().any(|a| a.key() == REID));
    let e = b.actors().iter().position(|a| a.key() == REID).unwrap();
    until(&mut b, 9., |b| b.actors()[e].position().0 < 9.5);
    // It stands for the wind-up of 0.567 s, during which the operator steps aside.
    loop {
        let from = b.actors()[e].position();
        step(&mut b);
        if b.actors()[e].position() == from {
            break;
        }
    }
    assert!(!has(&b, e, "ab:rush"));
    b.actor_mut(0).set_position((5., 11.));
    until(&mut b, 1., |b| has(b, e, "ab:rush"));
    until(&mut b, 10., |b| b.actors()[e].tile() == (11, 5));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn rockman_throws_at_the_nearest() {
    let (mut b, e) = stage("enemy_2003_rockman", (8., 3.), &[(3, 9), (3, 10)], Value::Null);
    let mut free = Buff::new("test:free", Value::Null);
    free.persist = true;
    free.flags = json!({"unblockable": true, "noMove": true});
    b.actor_mut(e).put(free);
    until(&mut b, 30., |b| has(b, 0, "stun") || has(b, 1, "stun"));
    assert!(has(&b, 0, "stun") && !has(&b, 1, "stun"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn balloon_takes_off_once_its_trigger_finds_it_blocked() {
    let (mut b, e) = stage("enemy_2004_balloon", (9.5, 3.), &[(3, 9)], Value::Null);
    let cast = until(&mut b, 10., |b| has(b, e, "ab:takeoffTrigger"));
    assert!(!has(&b, e, "ab:takeoff"));
    let mut free = Buff::new("test:free", Value::Null);
    free.persist = true;
    free.flags = json!({"unblockable": true, "noMove": true});
    b.actor_mut(e).put(free);
    b.release(e);
    run(&mut b, 2.);
    assert!(!has(&b, e, "ab:takeoff"), "cast at {cast}");
    b.actor_mut(e).remove("test:free");
    let blocked = until(&mut b, 3., |b| b.actors()[e].blocker().is_some());
    let up = until(&mut b, 3., |b| has(b, e, "ab:takeoff"));
    assert!(up - blocked < 0.4 && !has(&b, e, "ab:takeoffTrigger"), "{blocked} {up}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn axetro_stacks_as_its_axe_strikes_and_keeps_them_in_combat() {
    let (mut b, e) = stage("enemy_2005_axetro", (11., 3.), &[(3, 9)], Value::Null);
    let stacked = until(&mut b, 10., |b| has(b, e, "ab:axeStack"));
    assert!(hits(&b).len() == 1 && stacked - hits(&b)[0].time < 0.04, "{:?} {stacked}", hits(&b));
    b.actor_mut(e).set_position((9.5, 3.));
    until(&mut b, 5., |b| b.actors()[e].blocker().is_some());
    disarmed(&mut b, e);
    run(&mut b, 9.);
    assert!(b.actors()[e].blocker().is_some() && has(&b, e, "ab:axeStack"));
    b.actor_mut(e).set_position((14., 3.));
    b.release(e);
    run(&mut b, 3.9);
    assert!(has(&b, e, "ab:axeStack"));
    run(&mut b, 0.3);
    assert!(!has(&b, e, "ab:axeStack"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn quintus_cannot_summon_on_a_random_operator_without_a_level_branch() {
    let skills = json!([{"prefabKey":"SummonTentac","initCooldown":0,"cooldown":5,
        "bbStr":{"branch_id":"absent"}}]);
    let (mut b, _) = stage("enemy_1521_dslily", (10., 3.), &[(3, 1)], skills);
    run(&mut b, 16.);
    assert!(!b.actors().iter().any(|a| a.key() == "trap_039_dstnta"));
}
