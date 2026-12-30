use crate::operator_field::{advance, cast, close, scenario};
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Flag, SpGainOptions, SpSource};
use simcore_model::combat::{DamageType, Status};

#[derive(Debug, Default)]
struct Hits(Vec<(f64, usize, f64, Vec<&'static str>)>);

fn watch(b: &mut Battle) {
    b.content_mut().insert(Hits::default());
    b.hooks_mut().on_damage_applied.on(999, false, |b, target, d, amount, _| {
        let now = b.time();
        b.content_mut().get_or_default::<Hits>().0.push((now, target, amount, d.tags.to_vec()));
    });
}

/// The hits with `tag`: time, target and amount.
fn hits(b: &Battle, tag: &str) -> Vec<(f64, usize, f64)> {
    let hits = &b.content().get::<Hits>().unwrap().0;
    hits.iter().filter(|h| h.3.contains(&tag)).map(|h| (h.0, h.1, h.2)).collect()
}

fn foes(b: &Battle) -> Vec<usize> {
    (0..b.actors().len()).filter(|&j| b.actors()[j].is_enemy()).collect()
}

fn unit(uid: i32, id: &str, row: i32, col: i32) -> Value {
    json!({"uid":uid,"kind":"chess","chessId":id,"row":row,"col":col,"dir":"RIGHT","items":[],"skillIndex":0,"potential":1})
}

fn join(spec: &mut Value, unit: Value) {
    spec["players"][0]["units"].as_array_mut().unwrap().push(unit);
}

/// Closure far off with her base, a summon, at the tile.
fn summon(spec: &mut Value, row: i32, col: i32) {
    join(spec, unit(2, "chess_char_5_21_b", 3, 2));
    join(spec, json!({"uid":3,"kind":"token","tokenId":"token_10066_closur_ourbase","ownerUid":2,"row":row,"col":col,"dir":"RIGHT","items":[]}));
}

fn has(b: &Battle, i: usize, key: &str) -> bool {
    b.actors()[i].buffs().iter().any(|buff| buff.key == key)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mudrocks_shield_waits_a_whole_interval_after_breaking() {
    let mut b = scenario("char_311_mudrok", 0, 1, None, 20, |_| {});
    let e = foes(&b)[0];
    let layers = |b: &Battle| b.actors()[0].buffs().iter().find(|f| f.key == "mudrok:layers").map_or(0, |f| f.shield);
    advance(&mut b, 700);
    assert_eq!(layers(&b), 3);
    b.deal_damage(0, crate::support::ordinary_damage(Some(e), DamageType::Phys, 9000.));
    assert_eq!(layers(&b), 2);
    advance(&mut b, 265);
    assert_eq!(layers(&b), 2);
    advance(&mut b, 10);
    assert_eq!(layers(&b), 3);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mudrock_shrugs_off_control_while_she_sleeps() {
    let mut b = scenario("char_311_mudrok", 2, 1, None, 20, |_| {});
    let e = foes(&b)[0];
    b.status(e, 0, Status::Silence, 60.);
    assert!(has(&b, 0, "silence"));
    cast(&mut b);
    advance(&mut b, 3);
    assert!(has(&b, 0, "mudrok:dormant"));
    assert!(!has(&b, 0, "silence"));
    for status in [Status::Stun, Status::Freeze, Status::Silence] {
        b.status(e, 0, status, 5.);
        assert!(!has(&b, 0, status.key()));
    }
    advance(&mut b, 330);
    assert!(!has(&b, 0, "mudrok:dormant"));
    b.status(e, 0, Status::Stun, 5.);
    assert!(b.actors()[0].flag(Flag::Stun));
}

fn alone(id: &str, skill: usize, module: &str, key: &str) -> [bool; 2] {
    [false, true].map(|operator| {
        let b = scenario(id, skill, 1, Some(module), 20, |spec| {
            if operator {
                join(spec, unit(2, "chess_char_4_02_a", 9, 5));
            } else {
                summon(spec, 9, 5);
            }
        });
        let beside = b.actors().iter().find(|a| a.tile() == (9, 5)).unwrap();
        assert_eq!(beside.is_operator(), operator);
        has(&b, 0, key)
    })
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_summon_does_not_keep_mudrock_company() {
    assert_eq!(alone("char_311_mudrok", 0, "uniequip_003_mudrok", "mudrok:module"), [true, false]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn carnelian_attacks_through_her_charged_first_skill() {
    let mut b = scenario("chess_char_3_02_b", 0, 2, None, 20, |_| {});
    b.gain_skill_points(0, 300., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    cast(&mut b);
    advance(&mut b, 2);
    assert!(b.actors()[0].charged_cast());
    let near = foes(&b);
    let hp: Vec<_> = near.iter().map(|&j| b.actors()[j].hp()).collect();
    advance(&mut b, 90);
    assert!(near.iter().zip(hp).all(|(&j, hp)| b.actors()[j].hp() < hp));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn entelechia_outlives_a_fatal_hit_once() {
    let mut b = scenario("chess_char_5_16_b", 0, 1, None, 20, |_| {});
    let e = foes(&b)[0];
    let blow = |b: &mut Battle| {
        b.deal_damage(0, crate::support::ordinary_damage(Some(e), DamageType::True, 1e6));
    };
    blow(&mut b);
    blow(&mut b);
    assert!(b.actors()[0].is_alive());
    advance(&mut b, 2);
    assert!(b.actors()[0].hp_ratio() > 0.5);
    blow(&mut b);
    assert!(!b.actors()[0].is_alive());
}

fn candles(b: &Battle) -> Vec<usize> {
    foes(b).into_iter().filter(|&j| b.actors()[j].is_alive() && has(b, j, "etlchi:candle")).collect()
}

/// Casts and waits for the candle.
fn light(b: &mut Battle) -> usize {
    cast(b);
    for _ in 0..60 {
        advance(b, 1);
        if let Some(&candle) = candles(b).first() {
            return candle;
        }
    }
    panic!("no candle");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn only_entelechia_aims_at_her_candles() {
    let mut b = scenario("chess_char_5_16_b", 2, 1, None, 20, |spec| join(spec, unit(2, "chess_char_4_02_a", 9, 5)));
    let e = foes(&b)[0];
    let candle = light(&mut b);
    b.reposition_enemy(candle, (6.5, 9.));
    b.reposition_enemy(e, (18., 3.));
    advance(&mut b, 1);
    let grid = [[0, 0], [0, 1], [0, 2]];
    assert!(b.grid_targets(1, &grid, false).is_empty());
    watch(&mut b);
    let hp = b.actors()[candle].hp();
    advance(&mut b, 90);
    assert!(b.actors()[candle].hp() < hp);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn entelechias_bleeding_burns_through_a_candle() {
    let mut b = scenario("chess_char_5_16_b", 2, 1, None, 20, |_| {});
    let e = foes(&b)[0];
    let candle = light(&mut b);
    b.reposition_enemy(e, (18., 3.));
    let full = b.actors()[candle].max_hp();
    advance(&mut b, 40);
    assert!(has(&b, candle, "etlchi:dot:1") && !has(&b, candle, "etlchi:steal:1"));
    close(b.actors()[candle].max_hp(), full);
    watch(&mut b);
    advance(&mut b, 60);
    let dots: Vec<_> = hits(&b, "dot").into_iter().filter(|h| h.1 == candle).collect();
    assert!(!dots.is_empty());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn entelechia_stands_a_candle_on_a_tile_of_her_range() {
    let mut aside = Vec::new();
    for x in [6.5, 7.4] {
        let mut b = scenario("chess_char_5_16_b", 2, 1, None, 20, |_| {});
        let e = foes(&b)[0];
        b.reposition_enemy(e, (x, 9.));
        let candle = light(&mut b);
        let (cx, cy) = b.actors()[candle].position();
        let tile = b.actors()[e].tile();
        assert!(b.range_tiles_of(0).any(|t| t == tile));
        let (dx, dy) = (cx - f64::from(tile.1), cy - f64::from(tile.0));
        assert!(dx.abs() <= 0.35 && dy.abs() <= 0.35, "{dx} {dy}");
        aside.extend([dx, dy]);
    }
    assert!(aside.iter().all(|d| d.abs() > 1e-6), "{aside:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn fartooth_needs_ten_calm_seconds_to_focus() {
    let mut b = scenario("chess_char_4_12_b", 0, 1, None, 20, |_| {});
    assert!(!has(&b, 0, "fartth:focus"));
    advance(&mut b, 270);
    assert!(!has(&b, 0, "fartth:focus"));
    advance(&mut b, 25);
    assert!(has(&b, 0, "fartth:focus"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn specter_trades_her_life_with_operators_only() {
    let mut b = scenario("chess_char_4_10_b", 0, 1, None, 20, |spec| {
        summon(spec, 9, 5);
        join(spec, unit(4, "chess_char_4_02_a", 10, 6));
    });
    let at = |b: &Battle, tile: (i32, i32)| b.actors().iter().position(|a| !a.is_enemy() && a.tile() == tile).unwrap();
    let (base, mate) = (at(&b, (9, 5)), at(&b, (10, 6)));
    for (i, share) in [(base, 0.3), (mate, 0.6)] {
        let hp = b.actors()[i].max_hp() * share;
        b.actor_mut(i).set_current_hp(hp);
    }
    let hp = b.actors()[base].hp_ratio();
    cast(&mut b);
    advance(&mut b, 30);
    assert!((b.actors()[0].hp_ratio() - 0.6).abs() < 0.05, "{}", b.actors()[0].hp_ratio());
    assert!((b.actors()[base].hp_ratio() - hp).abs() < 0.05);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn specter_weighs_herself_against_each_target_in_turn() {
    let mut b = scenario("chess_char_4_10_b", 2, 2, None, 20, |_| {});
    let near = foes(&b);
    cast(&mut b);
    advance(&mut b, 2);
    let full = b.actors()[0].max_hp();
    for (&j, share) in near.iter().zip([0.2, 0.545]) {
        let hp = b.actors()[j].max_hp() * share;
        b.actor_mut(j).set_current_hp(hp);
    }
    b.actor_mut(0).set_current_hp(full * 0.55);
    watch(&mut b);
    let mut weighed = Vec::new();
    for _ in 0..90 {
        advance(&mut b, 1);
        weighed = hits(&b, "ghost2Weight");
        if b.actors()[0].hp_ratio() < 0.545 {
            break;
        }
    }
    let hit: Vec<_> = weighed.iter().map(|h| h.1).collect();
    assert_eq!(hit, [near[1]], "{}", b.actors()[0].hp_ratio());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mechanist_stresses_the_blocked_at_once_and_every_second() {
    let mut b = scenario("char_610_acfend", 2, 1, Some("uniequip_002_acfend"), 60, |_| {});
    let e = foes(&b)[0];
    b.reposition_enemy(e, (6.4, 9.));
    advance(&mut b, 5);
    assert_eq!(b.actors()[e].blocker(), Some(0));
    watch(&mut b);
    cast(&mut b);
    let opened = b.time();
    advance(&mut b, 65);
    let times: Vec<_> = hits(&b, "stress").iter().map(|h| h.0 - opened).collect();
    assert_eq!(times.len(), 3, "{times:?}");
    for (time, due) in times.iter().zip([0., 1., 2.]) {
        assert!((time - due).abs() < 0.07, "{times:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_summon_does_not_keep_misery_company() {
    assert_eq!(alone("char_615_acspec", 2, "uniequip_002_acspec", "acspec:module"), [true, false]);
}
