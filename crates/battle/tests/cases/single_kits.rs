//! Rules of one operator's kit each, on the smallest board that shows them.
use crate::attack_field::{board_spec, build_board, cast, exit, field as lane, op, step as lane_step};
use crate::cast_field::{Impacts, watch_impacts};
use crate::spell_field::{field, step};
use crate::summon_field::{enemies, token};
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, SpGainOptions, SpSource};
use simcore_model::combat::DamageType;

/// Chongyue S3: five counted casts, the charge as the sixth (one hit, switches the mode), then the charged
/// strike by itself: one windup, one round with the additional hit.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn chyue_awakens_after_the_fifth_cast() {
    let mut b = field("char_2024_chyue", 2);
    watch_impacts(&mut b);
    let mut rounds = vec![];
    for _ in 0..8 {
        b.gain_skill_points(0, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        let mut left = 120;
        while !b.actors()[0].active {
            step(&mut b, 1);
            left -= 1;
            assert!(left > 0);
        }
        let start = b.time();
        while b.actors()[0].active {
            step(&mut b, 1);
        }
        let hits = std::mem::take(&mut b.content_mut().get_or_default::<Impacts>().0);
        rounds.push(hits.len());
        for t in hits {
            // the hook sees the tick's opening time, one frame before `start`
            assert_eq!(((t - start) * 30.).round(), 10.);
        }
    }
    assert_eq!(rounds, [1, 1, 1, 1, 1, 2, 2, 2]);
}

const CAR: &str = "token_10037_mitm_trshrb";

/// Cherry-3s in car form: the wrecks have no attack and one block.
fn cars(b: &Battle) -> Vec<usize> {
    (0..b.actors().len())
        .filter(|&i| {
            let a = &b.actors()[i];
            a.alive && a.key() == CAR && a.attack() > 0.
        })
        .collect()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mitm_keeps_the_placed_car_as_her_only_one() {
    for skill in [0, 1] {
        let mut b = lane(
            vec![op("chess_char_2_17_a", skill, 4), token(CAR, 6)],
            10,
            1,
        );
        assert_eq!(cars(&b), [1], "skill {skill}");
        assert_eq!(b.actors()[1].block_capacity(), 1., "skill {skill}");
        let def = b.actors()[1].defense();
        while !b.actors()[0].active {
            lane_step(&mut b, 1);
        }
        lane_step(&mut b, 12);
        if skill == 0 {
            // 遥控解体 blows it up
            assert!(cars(&b).is_empty());
        } else {
            assert_eq!(cars(&b), [1]);
            assert_eq!(b.actors()[1].block_capacity(), 2.);
            assert!(b.actors()[1].defense() > def * 1.9);
            while b.actors()[0].active {
                lane_step(&mut b, 1);
            }
            assert!(cars(&b).is_empty());
        }
        // back on its own tile 17 s after it went down
        lane_step(&mut b, 480);
        assert!(cars(&b).is_empty());
        lane_step(&mut b, 32);
        assert_eq!(cars(&b), [1]);
        assert_eq!(b.actors()[1].tile(), (9, 6));
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mitm_calls_a_car_when_none_is_placed() {
    let mut b = lane(vec![op("chess_char_2_17_a", 1, 4)], 10, 1);
    let list = cars(&b);
    assert_eq!(list.len(), 1);
    assert_eq!(b.actors()[list[0]].block_capacity(), 1.);
    exit(&mut b, 0, true);
    assert!(cars(&b).is_empty());
}

/// 矩兽 cannot be fetched: the farm marks it, but does not bring it back.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn shu_does_not_fetch_back_the_beast() {
    let farthest_return = |enemy: &str| {
        let mut unit = op("chess_char_5_05_b", 2, 6);
        unit["row"] = json!(10);
        let mut ally = op("chess_char_2_12_b", 0, 7);
        ally["row"] = json!(10);
        let mut spec = board_spec(vec![unit, ally], enemy, 8, 1);
        spec["enemyOverrides"][enemy]["stats"]["moveSpeed"] = json!(1);
        let mut b = build_board(spec);
        lane_step(&mut b, 16);
        cast(&mut b);
        // healing the ally sows the field
        b.lose_hp(1, 1000., None, &[]);
        let j = enemies(&b)[0];
        let (mut x, mut back) = (b.actors()[j].position().0, 0_f64);
        for _ in 0..600 {
            lane_step(&mut b, 1);
            if !b.actors()[j].alive {
                break;
            }
            let now = b.actors()[j].position().0;
            back = back.max(now - x);
            x = now;
        }
        back
    };
    assert!(farthest_return("enemy_1007_slime") > 1.);
    assert!(farthest_return("enemy_2124_dyjsfg") < 0.5);
}

/// The slowdown only asks for an enemy.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn closur_slows_a_leader_like_any_enemy() {
    let mut b = build_board(json!({
        "version":"act3autochess@V3_1_1", "stageId":"act3autochess_m01", "seed":267030,
        "kind":"boss", "round":14, "rect":{"r0":0,"r1":5,"c0":0,"c1":20},
        "boss":{"poolMax":99600000,"poolHp":99600000},
        "players":[{"playerId":"ai_0","seat":0,"side":"L","units":[{
            "uid":1,"kind":"chess","chessId":"chess_char_5_21_b","row":3,"col":8,
            "dir":"RIGHT","items":[],"skillIndex":2,"potential":6
        }]}],
        "spawns":[
            {"enemyKey":"enemy_9029_acfnc","tag":"boss","routeIndex":0,"time":0,"count":1},
            {"enemyKey":"enemy_1007_slime","routeIndex":0,"time":0,"count":1}
        ],
        "enemyOverrides":{
            "enemy_9029_acfnc":{"stats":{"atk":0}},
            "enemy_1007_slime":{"stats":{"atk":0,"maxHp":10000000}}
        },
        "routes":[{"motion":"WALK","start":[3,10],"end":[3,10],"steps":[{"t":"wait","s":999}]}]
    }));
    let mut slowed = [0_f64; 2];
    for _ in 0..900 {
        b.gain_skill_points(0, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        lane_step(&mut b, 1);
        for j in enemies(&b) {
            let a = &b.actors()[j];
            if let Some(slow) = a.buffs().iter().find(|f| f.key == "slowdown") {
                let best = &mut slowed[usize::from(a.is_boss())];
                *best = best.max(-slow.mods()["movePct"].as_f64().unwrap());
            }
        }
    }
    assert!(slowed.iter().all(|&best| best > 0.1), "{slowed:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cuttle_quickens_the_abyssals_even_after_she_falls() {
    let cuttle = "chess_char_2_23_b";
    let mut b = lane(
        vec![op(cuttle, 0, 3), op(cuttle, 0, 4), op("chess_char_3_11_a", 0, 5), op("chess_char_2_12_b", 0, 6)],
        12,
        1,
    );
    let grants = |b: &Battle, i: usize| -> Vec<f64> {
        let buffs = b.actors()[i].buffs().iter().filter(|f| f.key == "cuttle:abyss");
        buffs.map(|f| f.mods()["aspd"].as_f64().unwrap()).collect()
    };
    for fallen in [false, true] {
        assert_eq!(grants(&b, 2), [14., 14.], "fallen {fallen}");
        assert!(grants(&b, 3).is_empty());
        if !fallen {
            exit(&mut b, 0, true);
            exit(&mut b, 1, false);
            lane_step(&mut b, 60);
        }
    }
}

#[derive(Debug, Default)]
struct Landed(Vec<(usize, i32, &'static str)>);

/// (target, frame, last tag) of every hit of actor 0.
fn watch_landed(b: &mut Battle) {
    b.hooks_mut().on_damage_landing.on(0, false, |b, j, d, _| {
        if d.source == Some(0) {
            let hit = (j, (b.time() * 30.).round() as i32, d.tags.last().copied().unwrap_or(""));
            b.content_mut().get_or_default::<Landed>().0.push(hit);
        }
    });
}

fn landed(b: &mut Battle, tag: &str) -> Vec<(usize, i32)> {
    let all = std::mem::take(&mut b.content_mut().get_or_default::<Landed>().0);
    all.into_iter().filter(|hit| hit.2 == tag).map(|hit| (hit.0, hit.1)).collect()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn aosta_bleed_outlives_him() {
    let mut b = lane(vec![op("chess_char_2_08_b", 0, 4)], 6, 1);
    b.hooks_mut().on_damage_landing.on(0, false, |b, j, d, _| {
        if d.tags.contains(&"aosta:bleed") {
            b.content_mut().get_or_default::<Landed>().0.push((j, 0, "bleed"));
        }
    });
    let mut left = 200;
    while landed(&mut b, "bleed").is_empty() {
        lane_step(&mut b, 1);
        left -= 1;
        assert!(left > 0);
    }
    exit(&mut b, 0, true);
    lane_step(&mut b, 65);
    assert_eq!(landed(&mut b, "bleed").len(), 2);
}

/// Ch'en S3 looks for an enemy at each slash.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn chen_goes_on_when_the_next_enemy_arrives_before_the_next_slash() {
    let mut b = lane(vec![op("char_010_chen", 2, 4)], 5, 2);
    lane_step(&mut b, 10);
    let foes = enemies(&b);
    b.reposition_enemy(foes[1], (12., 9.));
    watch_landed(&mut b);
    cast(&mut b);
    lane_step(&mut b, 19);
    b.lose_hp(foes[0], 1e9, None, &[]);
    lane_step(&mut b, 2);
    b.reposition_enemy(foes[1], (5., 9.));
    lane_step(&mut b, 80);
    let hits: Vec<_> = landed(&mut b, "slash").iter().map(|hit| hit.0).collect();
    assert_eq!(hits, [&[foes[0]][..], &[foes[1]; 9]].concat());
}

/// Qiubai S1's burst comes when its bearer dies, whether or not she still stands.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn qiubai_feather_bursts_when_its_bearer_leaves() {
    for (kill, through, leave) in
        [(false, false, false), (true, false, false), (false, true, false), (false, false, true), (true, false, true)]
    {
        let mut b = lane(vec![op("chess_char_4_23_b", 0, 4)], 6, 2);
        lane_step(&mut b, 5);
        cast(&mut b);
        let mut left = 60;
        let bearer = loop {
            lane_step(&mut b, 1);
            let foes = enemies(&b);
            if let Some(j) = foes.into_iter().find(|&j| b.actors()[j].buffs().iter().any(|f| f.key == "bind")) {
                break j;
            }
            left -= 1;
            assert!(left > 0);
        };
        let other = enemies(&b).into_iter().find(|&j| j != bearer).unwrap();
        watch_landed(&mut b);
        if leave {
            exit(&mut b, 0, true);
        }
        let start = (b.time() * 30.).round() as i32;
        if kill {
            b.lose_hp(bearer, 1e9, None, &[]);
        }
        if through {
            b.actor_mut(bearer).remove("bind");
            b.reposition_enemy(bearer, (2., 9.));
            b.reposition_enemy(other, (3.2, 9.));
        }
        lane_step(&mut b, 85);
        assert_eq!(b.actors()[bearer].alive, !kill && !through);
        let bursts: Vec<_> = landed(&mut b, "skill").into_iter().filter(|hit| hit.0 == other).collect();
        if leave {
            assert!(bursts.is_empty(), "{bursts:?}");
            continue;
        }
        assert_eq!(bursts.len(), 1, "{kill} {through}");
        assert_eq!(bursts[0].1 - start > 60, !kill && !through, "{kill} {through} {bursts:?} {start}");
    }
}

/// The feather on a defeated enemy strikes the others within 1.7 tiles of it.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn qiubai_feather_bursts_within_its_radius() {
    for (away, hits) in [(1.6, 1), (1.8, 0)] {
        let mut b = lane(vec![op("chess_char_4_23_b", 0, 4)], 6, 2);
        lane_step(&mut b, 5);
        cast(&mut b);
        let bound = |b: &Battle, j: usize| b.actors()[j].buffs().iter().any(|f| f.key == "bind");
        let mut left = 60;
        while !enemies(&b).into_iter().any(|j| bound(&b, j)) {
            lane_step(&mut b, 1);
            left -= 1;
            assert!(left > 0);
        }
        let (bearer, other): (Vec<_>, Vec<_>) = enemies(&b).into_iter().partition(|&j| bound(&b, j));
        let (x, y) = b.actors()[bearer[0]].position();
        b.reposition_enemy(other[0], (x + away, y));
        watch_landed(&mut b);
        b.lose_hp(bearer[0], 1e9, None, &[]);
        lane_step(&mut b, 1);
        let bursts = landed(&mut b, "skill").into_iter().filter(|hit| hit.0 == other[0]).count();
        assert_eq!(bursts, hits, "{away}");
    }
}

/// A barrier made from nothing gets two shares, a standing one gets one.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn thumpy_barrier_starts_with_two_shares() {
    let mut b = lane(vec![op("char_4235_thumpy", 0, 4)], 5, 1);
    lane_step(&mut b, 200);
    let foe = enemies(&b)[0];
    let shield = |b: &Battle| {
        let held = b.actors()[0].buffs().iter().find(|f| f.key == "talent:thumpy:barrier");
        held.map_or(0., Buff::absorption)
    };
    let burst = |b: &mut Battle| {
        let mut hit = crate::support::ordinary_damage(Some(0), DamageType::Element, 5000.);
        hit.element = Some("erosion");
        b.deal_damage(foe, hit);
    };
    assert_eq!(shield(&b), 0.);
    burst(&mut b);
    let first = shield(&b);
    assert!(first > 0.);
    lane_step(&mut b, 400);
    burst(&mut b);
    assert!((shield(&b) - first * 1.5).abs() < 1e-6, "{first} {}", shield(&b));
    b.deal_damage(0, crate::support::ordinary_damage(Some(foe), DamageType::True, first * 1.5));
    assert_eq!(shield(&b), 0.);
    lane_step(&mut b, 400);
    burst(&mut b);
    assert!((shield(&b) - first).abs() < 1e-6);
}

/// The foam reaches the enemy at frame 12, then 20 frames later, then every 21.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn thumpy_foam_first_ticks_once_spread() {
    let mut b = lane(vec![op("char_4235_thumpy", 1, 4)], 5, 1);
    watch_landed(&mut b);
    cast(&mut b);
    let start = (b.time() * 30.).round() as i32;
    lane_step(&mut b, 1);
    while b.actors()[0].active {
        lane_step(&mut b, 1);
    }
    let ticks: Vec<_> = landed(&mut b, "thumpy:glue").iter().map(|hit| hit.1 - start).collect();
    let expected: Vec<_> = [12].into_iter().chain((0..28).map(|k| 32 + 21 * k)).collect();
    assert_eq!(ticks, expected);
}

/// A smaller barrier leaves what is left of the bigger one and renews its time.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn papyrs_keeps_the_bigger_barrier() {
    let mut b = lane(vec![op("chess_char_2_04_b", 1, 3), op("chess_char_2_12_b", 0, 4)], 12, 1);
    let held = |b: &Battle| {
        let f = b.actors()[1].buffs().iter().find(|f| f.key == "papyrs:shield").unwrap();
        (f.absorption(), f.left)
    };
    b.lose_hp(1, 500., None, &[]);
    b.actor_mut(0).put(Buff::new("test:atk", json!({"atkPct": 2.})));
    b.heal(0, 1, 10., false);
    let big = held(&b);
    b.actor_mut(0).remove("test:atk");
    lane_step(&mut b, 30);
    assert!(held(&b).1 < big.1);
    b.heal(0, 1, 10., false);
    assert_eq!(held(&b), big);
    b.actor_mut(0).put(Buff::new("test:atk", json!({"atkPct": 5.})));
    b.heal(0, 1, 10., false);
    assert!(held(&b).0 > big.0 * 1.5);
}

fn through_shield(unit: &str, skill: usize, kind: DamageType, element: &'static str, tag: &'static str) {
    let mut b = lane(vec![op(unit, skill, 4), op("chess_char_2_12_b", 0, 3)], 5, 1);
    let target = enemies(&b)[0];
    cast(&mut b);
    lane_step(&mut b, 60);
    assert!(b.actors()[0].active);
    #[derive(Debug, Default)]
    struct BuildUp(Vec<(Option<usize>, f64)>);
    #[derive(Debug)]
    struct Expected(usize, &'static str, &'static str);
    b.content_mut().insert(Expected(target, element, tag));
    b.hooks_mut().on_element_hit.on(100, false, |b, j, d| {
        let &Expected(target, element, tag) = b.content().get::<Expected>().unwrap();
        if j == target && d.element == Some(element) && d.tags.contains(&tag) {
            b.content_mut().get_or_default::<BuildUp>().0.push((d.source, d.amount));
        }
    });
    let mut shield = Buff::new("test:shield", serde_json::Value::Null);
    shield.set_absorption(1e7);
    b.actor_mut(target).put(shield);
    let hit = |source| crate::support::ordinary_damage(Some(source), kind, 500.);
    assert_eq!(b.deal_damage(target, hit(0)), 0.);
    assert!(b.content().get::<BuildUp>().is_none());
    assert_eq!(b.deal_damage(target, hit(1)), 0.);
    let first = &b.content().get::<BuildUp>().expect("absorbed hit still builds element").0;
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].0, Some(0));
    assert!(first[0].1 > 0.);
    b.actor_mut(target).remove("test:shield");
    b.actor_mut(target).set_current_hp(1.);
    b.deal_damage(target, hit(1));
    assert!(!b.actors()[target].alive);
    assert_eq!(b.content().get::<BuildUp>().unwrap().0.len(), 2);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn yu_observes_cross_wall_arts_before_hp() {
    through_shield("chess_char_4_07_a", 2, DamageType::Arts, "burn", "firewall");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn thumpy_observes_others_physical_hits_before_hp() {
    through_shield("char_4235_thumpy", 1, DamageType::Phys, "erosion", "thumpy:glue");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lethal_firewall_burst_preempts_hp_settlement() {
    let mut b = lane(vec![op("chess_char_4_07_a", 2, 4), op("chess_char_2_12_b", 0, 3)], 5, 1);
    let target = enemies(&b)[0];
    cast(&mut b);
    lane_step(&mut b, 60);
    let fill = 999. - b.actors()[target].element_gauge("burn");
    let mut gauge = crate::support::ordinary_damage(None, DamageType::Element, fill);
    gauge.element = Some("burn");
    b.deal_damage(target, gauge);
    b.actor_mut(target).set_current_hp(100.);
    b.hooks_mut().on_hp_damage.from_unit(1, 0, false, |_, _, _, _, _| {
        panic!("the burst already killed the recipient");
    });
    let hit = crate::support::ordinary_damage(Some(1), DamageType::Arts, 500.);
    assert_eq!(b.deal_damage(target, hit), 0.);
    assert!(!b.actors()[target].alive);
}
