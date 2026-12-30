//! Operator and bond effects that take a leader like any other enemy.
use crate::attack_field::{build_board, step};
use crate::summon_field::enemies;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DeathReason, SpGainOptions, SpSource, StatusEvent};
use simcore_model::combat::{DamageType, Status};

const SLIME: &str = "enemy_1007_slime";
const DRONE: &str = "enemy_1005_yokai";
/// The leaders without an immunity to luring, then one with it.
const LURED: [&str; 3] = ["enemy_9017_achunt", "enemy_9021_acduml", "enemy_9037_aceel"];
const IMMUNE: &str = "enemy_9029_acfnc";
const GNOSIS: &str = "chess_char_4_09_b";

/// The unit at (3,8), `foe` as the leader standing at (3,10), and a slime and a drone beside it.
fn board(chess: &str, skill: usize, foe: &str) -> Battle {
    pooled_board(chess, skill, foe, 99_600_000)
}

fn pooled_board(chess: &str, skill: usize, foe: &str, pool: i64) -> Battle {
    moded_board(chess, skill, foe, pool, "mode_single_20")
}

fn moded_board(chess: &str, skill: usize, foe: &str, pool: i64, mode: &str) -> Battle {
    let mut spec = json!({
        "modeId":mode,
        "version":"act3autochess@V3_1_1", "stageId":"act3autochess_m01", "seed":267030,
        "kind":"boss", "round":14, "rect":{"r0":0,"r1":5,"c0":0,"c1":20},
        "boss":{"poolMax":99_600_000,"poolHp":pool},
        "players":[{"playerId":"ai_0","seat":0,"side":"L","units":[{
            "uid":1,"kind":"chess","chessId":chess,"row":3,"col":8,
            "dir":"RIGHT","items":[],"skillIndex":skill,"potential":6
        }],
        // 谢拉格's second direction, which only the giant's case has.
        "bondEffectOverrides":{"bondeffect_kjerag":"bondeffect_kjerag_2"},
        "bonds":{"kjeragShip":{"count":6,"layers":160,"tier":i32::from(chess == GNOSIS),"active":chess == GNOSIS}}}],
        "spawns":[
            {"enemyKey":foe,"tag":"boss","routeIndex":0,"time":0,"count":1},
            {"enemyKey":SLIME,"routeIndex":1,"time":0,"count":1},
            {"enemyKey":DRONE,"routeIndex":2,"time":0,"count":1}
        ],
        "enemyOverrides":{},
        "routes":[
            {"motion":"WALK","start":[3,10],"end":[3,10],"steps":[{"t":"wait","s":999}]},
            {"motion":"WALK","start":[3,10],"end":[3,19],"checkpoints":[]},
            {"motion":"FLY","start":[3,10],"end":[3,19],"checkpoints":[]}
        ]
    });
    spec["enemyOverrides"][foe] = json!({"stats":{"atk":0}});
    for key in [SLIME, DRONE] {
        spec["enemyOverrides"][key] = json!({"stats":{"atk":0,"maxHp":10000000}});
    }
    // Company for the giant's splash.
    if chess == GNOSIS {
        let slime = spec["spawns"][1].clone();
        spec["spawns"].as_array_mut().unwrap().extend([slime.clone(), slime]);
    }
    if chess.starts_with("char_") {
        let unit = &mut spec["players"][0]["units"][0];
        unit["chessId"] = json!("chess_char_6_diy1_b");
        unit["diy"] = json!({"charId":chess,"skillIndex":skill});
    }
    build_board(spec)
}

fn of(b: &Battle, key: &str) -> usize {
    enemies(b).into_iter().find(|&j| b.actors()[j].key() == key).unwrap()
}

fn holds(b: &Battle, j: usize, key: &str) -> bool {
    b.actors()[j].buffs().iter().any(|f| f.status_key() == key)
}

fn open(b: &mut Battle) {
    for _ in 0..600 {
        b.gain_skill_points(0, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        step(b, 1);
        if b.actors()[0].active {
            return;
        }
    }
    panic!("the skill never opened");
}

/// 圣聆初雪 S3 lures leaders and flyers too, all but the immune.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn sbell2_lures_every_enemy_not_immune_to_attract() {
    for foe in LURED.into_iter().chain([IMMUNE]) {
        let mut b = board("chess_char_5_07_b", 2, foe);
        step(&mut b, 5);
        let leader = of(&b, foe);
        assert!(b.actors()[leader].is_boss());
        let from = b.actors()[leader].position();
        open(&mut b);
        for key in [SLIME, DRONE] {
            assert!(holds(&b, of(&b, key), "attract"), "{foe}: {key}");
        }
        assert_eq!(holds(&b, leader, "attract"), foe != IMMUNE, "{foe}");
        step(&mut b, 45);
        let (x, _) = b.actors()[leader].position();
        // 管 has no movement speed.
        assert_eq!(x < from.0, foe == LURED[0] || foe == LURED[2], "{foe}: {from:?} to {x}");
        let drone = b.actors()[of(&b, DRONE)].position();
        assert!(drone.0 < 9.9, "{drone:?}");
    }
}

/// 隐德来希 can steal from leaders. Traps and her candles are excluded.
/// The shared HP pool stays fixed as the leader's max HP changes.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn entelechia_steals_max_hp_from_a_leader() {
    let mut b = board("chess_char_5_16_b", 0, IMMUNE);
    step(&mut b, 5);
    let leader = of(&b, IMMUNE);
    let full = |b: &Battle, i: usize| b.actors()[i].max_hp();
    let (own, theirs, ratio) = (full(&b, 0), full(&b, leader), b.actors()[leader].hp_ratio());
    let mut hit = crate::support::ordinary_damage(Some(0), DamageType::Phys, 1.);
    hit = b.unit_attack(0).bind(hit);
    b.deal_damage(leader, hit);
    let gained = full(&b, 0) - own;
    assert!(gained > 0.);
    assert!((theirs - full(&b, leader) - gained).abs() < 1e-6, "{gained}");
    assert!((b.actors()[leader].hp_ratio() - ratio).abs() < 1e-3);
}

/// One cap limits what each enemy loses and, apart from that, her own gain. Her gain does
/// not shrink with the enemy's death.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn entelechia_steals_up_to_the_cap_from_each_enemy() {
    let mut b = board("chess_char_5_16_b", 0, IMMUNE);
    step(&mut b, 5);
    let (slime, leader) = (of(&b, SLIME), of(&b, IMMUNE));
    let hit = |b: &mut Battle, j: usize, n: usize| {
        for _ in 0..n {
            let mut hit = crate::support::ordinary_damage(Some(0), DamageType::Phys, 1.);
            hit = b.unit_attack(0).bind(hit);
            b.deal_damage(j, hit);
        }
    };
    let full = |b: &Battle, i: usize| b.actors()[i].max_hp();
    let (own, soft, hard) = (full(&b, 0), full(&b, slime), full(&b, leader));
    hit(&mut b, slime, 1);
    let once = soft - full(&b, slime);
    assert!(once > 0.);
    hit(&mut b, slime, 60);
    let cap = soft - full(&b, slime);
    assert!((cap / once - 18.).abs() < 1e-6, "{cap} {once}");
    assert!((full(&b, 0) - own - cap).abs() < 1e-6);
    // Her gain is full, the leader still loses his share.
    hit(&mut b, leader, 60);
    assert!((hard - full(&b, leader) - cap).abs() < 1e-6);
    assert!((full(&b, 0) - own - cap).abs() < 1e-6);
    b.lose_hp(slime, 1e9, None, &[]);
    assert!(!b.actors()[slime].alive);
    assert!((full(&b, 0) - own - cap).abs() < 1e-6);
    // The losses last as long as she stays. A change of the maximum keeps the share of life.
    let ratio = b.actors()[leader].hp_ratio();
    b.retreat(0, DeathReason::Retreat, true, false);
    assert!((hard - full(&b, leader)).abs() < 1e-6);
    assert!((b.actors()[leader].hp_ratio() - ratio).abs() < 1e-9);
}

/// Alone, the leader's own HP decides the battle: with less of it, a hit takes a larger share. In co-op the
/// shared pool does, whatever the leader's maximum.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_lowered_maximum_speeds_up_the_kill_alone_but_not_in_co_op() {
    for (mode, alone) in [("mode_single_20", true), ("mode_multi_hard", false)] {
        let mut b = moded_board("chess_char_5_16_b", 0, IMMUNE, 99_600_000, mode);
        step(&mut b, 5);
        let leader = of(&b, IMMUNE);
        let whole = b.actors()[leader].max_hp();
        b.actor_mut(leader).put(Buff::new("test:less", json!({"hpFinal":-whole / 2.})));
        assert_eq!(b.actors()[leader].hp_ratio(), 1.);
        b.enable_match_events();
        b.lose_hp(leader, 200_000., None, &[]);
        let taken = if alone { 400_000. } else { 200_000. };
        let hit = b.take_match_events().into_iter().find(|e| e[0] == "hit").unwrap();
        assert_eq!(hit[1], json!(taken), "{mode}");
        let left = (99_600_000. - taken) / 99_600_000.;
        assert!((b.actors()[leader].hp_ratio() - left).abs() < 1e-9, "{mode}");
    }
}

/// 隐德来希 S3 picks the ground enemy with the highest max HP, leaders included.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn entelechia_makes_a_candle_of_a_leader() {
    let mut b = board("chess_char_5_16_b", 2, IMMUNE);
    step(&mut b, 5);
    let leader = of(&b, IMMUNE);
    open(&mut b);
    step(&mut b, 40);
    let candles: Vec<_> = enemies(&b).into_iter().filter(|&j| holds(&b, j, "etlchi:candle")).collect();
    assert_eq!(candles.len(), 2);
    let near = |j: usize, k: usize| (b.actors()[j].max_hp() / b.actors()[k].max_hp()).log2().abs() < 1.5;
    assert!(candles.iter().any(|&j| near(j, leader)), "{candles:?}");
    let hp = b.actors()[leader].hp();
    step(&mut b, 200);
    assert!(b.actors()[leader].hp() < hp);
}

/// 不眠雪山 pulls every enemy in reach, flyers and leaders included.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_kjerag_giant_lures_a_leader_not_immune_to_attract() {
    for foe in [LURED[0], IMMUNE] {
        let mut b = board(GNOSIS, 0, foe);
        step(&mut b, 5);
        let leader = of(&b, foe);
        let drone = of(&b, DRONE);
        let giant = (0..b.actors().len()).find(|&i| b.actors()[i].key() == "enemy_9024_acsgnt").expect("no giant");
        let mut lured = [false; 2];
        for _ in 0..900 {
            let (x, y) = b.actors()[giant].position();
            for j in [leader, drone] {
                if !holds(&b, j, "attract") {
                    b.reposition_enemy(j, (x + 0.7, y));
                }
            }
            step(&mut b, 1);
            lured[0] |= holds(&b, leader, "attract");
            lured[1] |= holds(&b, drone, "attract");
        }
        assert_eq!(lured, [foe != IMMUNE, true], "{foe}");
    }
}

/// 嵯峨's dying state holds an enemy's own HP: a leader falls with the shared pool.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn saga_does_not_keep_a_leader_dying() {
    let mut b = pooled_board("char_362_saga", 0, LURED[0], 200_000);
    step(&mut b, 5);
    let slime = of(&b, SLIME);
    b.deal_damage(slime, crate::support::ordinary_damage(Some(0), DamageType::True, 1e12));
    assert!(b.actors()[slime].is_alive() && holds(&b, slime, "saga:dying"));
    let leader = of(&b, LURED[0]);
    b.deal_damage(leader, crate::support::ordinary_damage(Some(0), DamageType::True, 250_000.));
    assert!(!b.actors()[leader].is_alive() && !holds(&b, leader, "saga:dying"));
}

/// A stunned Gnosis's 不眠雪山, the slimes and the drone.
pub(super) fn giant_board() -> (Battle, usize, Vec<usize>, usize) {
    let mut b = board(GNOSIS, 0, LURED[0]);
    step(&mut b, 5);
    let giant = (0..b.actors().len()).find(|&i| b.actors()[i].key() == "enemy_9024_acsgnt").unwrap();
    let mut idle = Buff::new("test:idle", json!({}));
    idle.flags = json!({"stun":true});
    b.actor_mut(0).put(idle);
    let slimes = enemies(&b).into_iter().filter(|&j| b.actors()[j].key() == SLIME).collect();
    let drone = of(&b, DRONE);
    (b, giant, slimes, drone)
}

/// Runs `frames` with the named enemies at their offsets from the giant and everyone else far off.
pub(super) fn hold(b: &mut Battle, giant: usize, at: &[(usize, f64, f64)], frames: usize) {
    for _ in 0..frames {
        let (x, y) = b.actors()[giant].position();
        for j in enemies(b) {
            let place = at.iter().find(|(k, ..)| *k == j).map_or((19., 5.), |(_, dx, dy)| (x + dx, y + dy));
            b.reposition_enemy(j, place);
        }
        step(b, 1);
    }
}

/// Holds the slime near the seated giant until its first lure is over: it does not strike during the cast.
fn sit_out_the_lure(b: &mut Battle, giant: usize, slime: usize) {
    hold(b, giant, &[(slime, 0.7, 0.)], 2);
    while holds(b, giant, "bond:kjerag:luring") {
        hold(b, giant, &[(slime, 0.7, 0.)], 1);
    }
}

pub(super) fn seated(b: &Battle, giant: usize) -> bool {
    holds(b, giant, "bond:kjerag:seated")
}

/// The giant sits down for a ground enemy it could block, whom nobody holds or lures.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_kjerag_giant_sits_down_only_for_an_enemy_it_could_block() {
    let (mut b, giant, slimes, drone) = giant_board();
    hold(&mut b, giant, &[(drone, 0.5, 0.)], 60);
    assert!(!seated(&b, giant));
    for flag in ["unblockable", "attract", "levitate"] {
        let mut free = Buff::new("test:free", json!({}));
        free.flags = json!({flag: true});
        b.actor_mut(slimes[0]).put(free);
        hold(&mut b, giant, &[(slimes[0], 0.5, 0.)], 60);
        assert!(!seated(&b, giant), "{flag}");
        b.actor_mut(slimes[0]).remove("test:free");
    }
    let mut ghost = Buff::new(simcore_engine::engine::NO_COMBAT, json!({}));
    ghost.flags = json!({"unblockable": true});
    b.actor_mut(slimes[0]).put(ghost);
    hold(&mut b, giant, &[(slimes[0], 0.5, 0.)], 2);
    assert!(seated(&b, giant));
}

/// The walking form shoots at 2.4 tiles, flyers too, its splash on the ground alone. The seated form strikes ground
/// enemies within 1.5.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_kjerag_giant_shoots_flyers_walking_and_strikes_the_ground_seated() {
    let (mut b, giant, slimes, drone) = giant_board();
    let slime = slimes[0];
    // The HP each of the two loses while they stand there.
    let lost = |b: &mut Battle, at: &[(usize, f64, f64)], frames: usize| {
        let hp = |b: &Battle| [slime, drone].map(|j| b.actors()[j].hp());
        let before = hp(b);
        hold(b, giant, at, frames);
        let after = hp(b);
        [before[0] - after[0], before[1] - after[1]]
    };
    b.actor_mut(slime).put(Buff::new("test:taunt", json!({"taunt":1})));
    let [ground, air] = lost(&mut b, &[(slime, 2., 0.), (drone, 2., 0.5)], 120);
    assert!(!seated(&b, giant) && ground > 0. && air == 0., "{ground} {air}");
    assert!(lost(&mut b, &[(drone, 2., 0.)], 120)[1] > 0.);

    // The last shots land.
    hold(&mut b, giant, &[(slime, 0.7, 0.)], 60);
    assert!(seated(&b, giant));
    sit_out_the_lure(&mut b, giant, slime);
    let [ground, air] = lost(&mut b, &[(slime, 0.7, 0.), (drone, 0.7, 0.5)], 120);
    assert!(ground > 0. && air == 0., "{ground} {air}");
    // The one it blocks stays its target wherever it is put: another one stands out of reach.
    b.deal_damage(slime, crate::support::ordinary_damage(None, DamageType::True, 1e12));
    let far = slimes[2];
    let before = b.actors()[far].hp();
    hold(&mut b, giant, &[(far, -2., 0.), (slimes[1], 0.7, 0.)], 150);
    assert!(seated(&b, giant));
    assert_eq!(b.actors()[far].hp(), before);
}

fn freeze(b: &mut Battle, j: usize) {
    b.apply_status(None, j, StatusEvent::new(Status::Freeze, 60.));
    assert!(holds(b, j, "freeze"));
}

/// The seated form breaks the ice of a splash target too.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_seated_kjerag_giant_breaks_the_ice_of_splash_targets() {
    let (mut b, giant, slimes, _) = giant_board();
    let [main, frozen, plain] = slimes[..] else { panic!("{slimes:?}") };
    // Away again before it is blocked.
    while !seated(&b, giant) {
        hold(&mut b, giant, &[(main, 0.7, 0.)], 1);
    }
    freeze(&mut b, frozen);
    b.actor_mut(main).put(Buff::new("test:taunt", json!({"taunt":1})));
    let hp = [frozen, plain].map(|j| b.actors()[j].hp());
    // Out of the power attack's reach and within the plain attack's.
    hold(&mut b, giant, &[(main, 1.4, 0.), (frozen, 1.4, 0.8), (plain, 1.4, -0.8)], 40);
    let [broken, usual] = [(frozen, hp[0]), (plain, hp[1])].map(|(j, hp)| hp - b.actors()[j].hp());
    // Gnosis's fragility on the frozen comes on top.
    assert!(usual > 0. && broken / usual >= 3.5, "{broken} {usual}");
    assert!(!holds(&b, frozen, "freeze"));
}

/// With a main target within 1.1 tiles, the splash takes frozen enemies alone.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_seated_kjerag_giant_splashes_only_the_frozen_around_a_near_target() {
    for ice in [true, false] {
        let (mut b, giant, slimes, _) = giant_board();
        let [main, frozen, plain] = slimes[..] else { panic!("{slimes:?}") };
        while !seated(&b, giant) {
            hold(&mut b, giant, &[(main, 0.7, 0.)], 1);
        }
        freeze(&mut b, frozen);
        if ice {
            freeze(&mut b, main);
        }
        b.actor_mut(main).put(Buff::new("test:taunt", json!({"taunt":1})));
        let hp = [main, frozen, plain].map(|j| b.actors()[j].hp());
        hold(&mut b, giant, &[(main, 0.7, 0.), (frozen, 0.7, 0.8), (plain, 0.7, -0.8)], 40);
        let hit = [0, 1, 2].map(|n| b.actors()[slimes[n]].hp() < hp[n]);
        // An unfrozen main target takes the one frozen enemy's place.
        assert_eq!(hit, [true, ice, false]);
    }
}

/// The walking form strikes 0.733 s into its attack, the seated form 0.8 s; sitting down cuts the walking form's attack off.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_kjerag_giant_strikes_on_its_clips_events() {
    let (mut b, giant, slimes, _) = giant_board();
    let slime = slimes[0];
    let frames_to_hit = |b: &mut Battle, dx: f64| {
        let hp = b.actors()[slime].hp();
        (1..100)
            .find(|_| {
                hold(b, giant, &[(slime, dx, 0.)], 1);
                b.actors()[slime].hp() < hp
            })
            .unwrap()
    };
    // Nobody in reach until its attack is ready again.
    hold(&mut b, giant, &[], 70);
    // The shot flies 2 tiles at 10 tiles a second.
    let walking = f64::from(frames_to_hit(&mut b, 2.)) * b.dt();
    assert!((0.9..1.05).contains(&walking), "{walking}");
    // Into the next swing, then close enough to sit down for.
    hold(&mut b, giant, &[(slime, 2., 0.)], 45);
    let hp = b.actors()[slime].hp();
    while !seated(&b, giant) {
        hold(&mut b, giant, &[(slime, 0.7, 0.)], 1);
    }
    assert_eq!(b.actors()[slime].hp(), hp);
    sit_out_the_lure(&mut b, giant, slime);
    let sitting = f64::from(frames_to_hit(&mut b, 0.7)) * b.dt();
    assert!((0.8..0.92).contains(&sitting), "{sitting}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn giant_cannot_freeze_in_either_form() {
    let (mut b, giant, slimes, _) = giant_board();
    for sit in [false, true] {
        if sit {
            hold(&mut b, giant, &[(slimes[0], 0.5, 0.)], 60);
        }
        assert_eq!(seated(&b, giant), sit);
        b.apply_status(None, giant, StatusEvent::new(Status::Freeze, 1.));
        assert!(!b.actors()[giant].flag(simcore_engine::engine::Flag::Freeze));
    }
}
