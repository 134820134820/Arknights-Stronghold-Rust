use crate::healing_field::{Heals, build, heals, spec, step, unit};
use crate::operator_field::{advance, cast, close, scenario};
use crate::support;
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff, StatusEvent};
use simcore_model::combat::{DamageType, Status};

#[derive(Clone, Debug)]
struct Hit {
    time: f64,
    credit: Option<usize>,
    target: usize,
    amount: f64,
    kind: DamageType,
    tags: Vec<&'static str>,
}

#[derive(Debug, Default)]
struct Hits(Vec<Hit>);

fn watch(b: &mut Battle) {
    b.content_mut().insert(Hits::default());
    b.hooks_mut().on_damage_applied.on(999, false, |b, target, d, amount, _| {
        let hit = Hit {
            time: b.time(),
            credit: d.source.or(d.credit),
            target,
            amount,
            kind: d.kind,
            tags: d.tags.to_vec(),
        };
        b.content_mut().get_or_default::<Hits>().0.push(hit);
    });
}

fn hits(b: &Battle, tag: &str) -> Vec<Hit> {
    b.content().get::<Hits>().unwrap().0.iter().filter(|h| h.tags.contains(&tag)).cloned().collect()
}

/// Record every heal unit 0 gives: (time, target, amount before the HP cap).
fn watch_heals(b: &mut Battle) {
    b.hooks_mut().on_heal.observe_all(-1000, false, |b, source, target, amount, _| {
        if source == Some(0) {
            let t = b.time();
            b.content_mut().get_or_default::<Heals>().0.push((t, target, *amount));
        }
    });
}

fn foes(b: &Battle) -> Vec<usize> {
    (0..b.actors().len()).filter(|&j| b.actors()[j].is_enemy()).collect()
}

fn join(spec: &mut Value, unit: Value) {
    let units = spec["players"][0]["units"].as_array_mut().unwrap();
    let mut unit = unit;
    unit["uid"] = json!(units.len() + 1);
    units.push(unit);
}

fn diy(id: &str, skill: usize, row: i32, col: i32, dir: &str) -> Value {
    json!({"kind":"chess","chessId":"chess_char_6_diy1_b","row":row,"col":col,"dir":dir,"items":[],
        "skillIndex":skill,"potential":6,"diy":{"charId":id,"skillIndex":skill}})
}

fn flyer(b: &mut Battle, i: usize) {
    let mut buff = Buff::new("test:flags", Value::Null);
    buff.flags = json!({"float":true});
    buff.persist = true;
    b.actor_mut(i).put(buff);
}

fn mods(b: &mut Battle, i: usize, mods: Value) {
    let mut buff = Buff::new("test:mods", mods);
    buff.persist = true;
    b.actor_mut(i).put(buff);
}

fn has(b: &Battle, i: usize, key: &str) -> bool {
    b.actors()[i].buffs().iter().any(|buff| buff.key == key)
}

fn left(b: &Battle, i: usize, key: &str) -> f64 {
    b.actors()[i].buffs().iter().find(|buff| buff.key == key).unwrap().left
}

fn set_ratio(b: &mut Battle, j: usize, ratio: f64) {
    let max = b.actors()[j].max_hp();
    b.actor_mut(j).set_current_hp(max * ratio);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn clemence_s2_splash_prefers_the_most_hated() {
    let mut b = scenario("chess_char_6_04_b", 1, 7, None, 30, |_| {});
    let foes = foes(&b);
    for &j in &foes[5..] {
        mods(&mut b, j, json!({"taunt":1}));
    }
    watch(&mut b);
    cast(&mut b);
    for _ in 0..160 {
        advance(&mut b, 1);
        let splash: Vec<_> = hits(&b, "clemnt:splash").iter().map(|h| h.target).collect();
        if !splash.is_empty() {
            assert_eq!(splash.len(), 4);
            assert_eq!(splash.iter().filter(|j| foes[5..].contains(j)).count(), 1, "{splash:?}");
            return;
        }
    }
    panic!("no splash");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn clemence_s3_bombs_hit_with_his_attack_of_then() {
    let mut b = scenario("chess_char_6_04_b", 2, 1, None, 30, |spec| {
        spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["def"] = json!(0);
        spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["maxHp"] = json!(1.0e8);
    });
    watch(&mut b);
    cast(&mut b);
    let bombs = |b: &Battle| -> Vec<_> {
        hits(b, "clemnt:bomb").into_iter().filter(|h| h.kind == DamageType::Phys).collect()
    };
    for _ in 0..200 {
        advance(&mut b, 1);
        if bombs(&b).len() == 1 {
            break;
        }
    }
    let first = bombs(&b)[0].clone();
    mods(&mut b, 0, json!({"atkMul":3.}));
    while bombs(&b).len() < 2 {
        advance(&mut b, 1);
        assert!(b.time() < first.time + 1.2);
    }
    let second = bombs(&b)[1].clone();
    assert!(second.amount > first.amount * 1.9, "{first:?} {second:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_slow_fields_leave_flyers_alone() {
    for (id, module, key) in [
        ("chess_char_3_18_b", "uniequip_002_ethan", "ethan:slow"),
        ("char_4246_dminon", "uniequip_002_dminon", "dminon:ambx"),
    ] {
        let mut b = scenario(id, 0, 2, Some(module), 20, |_| {});
        let [walker, flying] = foes(&b)[..] else { panic!() };
        assert!(has(&b, walker, key) && has(&b, flying, key), "{id}");
        let inside = b.actors()[flying].position();
        b.reposition_enemy(flying, (18., 9.));
        advance(&mut b, 2);
        flyer(&mut b, flying);
        b.reposition_enemy(flying, inside);
        advance(&mut b, 2);
        assert!(has(&b, walker, key), "{id}");
        assert!(!has(&b, flying, key), "{id}");
    }
}

const KINGDOM: &str = "char_4246_dminon";

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn kingdoms_do_not_share_their_domains() {
    let mut b = scenario(KINGDOM, 0, 1, None, 1, |spec| join(spec, diy(KINGDOM, 0, 10, 3, "LEFT")));
    let foe = foes(&b);
    assert!(foe.is_empty());
    watch(&mut b);
    advance(&mut b, 100);
    let foe = foes(&b)[0];
    assert!(b.in_current_range(0, foe) && !b.in_current_range(1, foe));
    let pulses = hits(&b, "dminon:collapse");
    assert!(pulses.len() >= 2);
    assert!(pulses.iter().all(|h| h.credit == Some(0)), "{pulses:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn kingdom_s1_does_not_halt_flyers() {
    let mut b = scenario(KINGDOM, 0, 2, None, 20, |_| {});
    let [walker, flying] = foes(&b)[..] else { panic!() };
    flyer(&mut b, flying);
    cast(&mut b);
    while !has(&b, walker, "dminon:halt#1") {
        assert!(b.time() < 5.);
        advance(&mut b, 1);
    }
    advance(&mut b, 1);
    assert!(!has(&b, flying, "dminon:halt#1"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn kingdom_cuts_attack_speed_with_each_pulse() {
    const CUT: &str = "dminon:collapse";
    let mut b = scenario(KINGDOM, 1, 1, None, 1, |_| {});
    watch(&mut b);
    while foes(&b).is_empty() {
        advance(&mut b, 1);
    }
    let foe = foes(&b)[0];
    while !has(&b, foe, CUT) {
        assert!(hits(&b, CUT).is_empty());
        advance(&mut b, 1);
    }
    assert_eq!(hits(&b, CUT).len(), 1, "the cut comes with the blow");
    for _ in 0..90 {
        advance(&mut b, 1);
        assert!(has(&b, foe, CUT));
    }
    assert_eq!(hits(&b, CUT).len(), 4);
    while hits(&b, CUT).len() < 5 {
        advance(&mut b, 1);
    }
    b.reposition_enemy(foe, (1., 9.));
    advance(&mut b, 25);
    assert!(has(&b, foe, CUT));
    advance(&mut b, 8);
    assert!(!has(&b, foe, CUT));

    b.reposition_enemy(foe, (7., 9.));
    advance(&mut b, 40);
    let before = hits(&b, CUT).len();
    assert!(b.move_redeploy(0, (10, 6), false));
    let start = b.time();
    advance(&mut b, 10);
    let pulses = hits(&b, CUT);
    assert!(pulses.len() > before && pulses[before].time <= start + 2. * b.dt() + 1e-6, "{pulses:?} {start}");
    b.knock_out(0);
    advance(&mut b, 2);
    assert!(!has(&b, foe, CUT));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn dorothys_resonators_do_not_look_for_the_enemies_path() {
    let mut off_path = 0;
    for seed in 1..=6 {
        let b = scenario("char_4048_doroth", 0, 1, None, 3, |spec| {
            spec["seed"] = json!(seed);
            spec["routes"][0]["end"] = json!([9, 9]);
            spec["routes"][0]["start"] = json!([9, 6]);
        });
        let traps: Vec<_> = b.actors().iter().filter(|a| a.alive && a.summon_owner() == Some(0)).collect();
        assert!(!traps.is_empty());
        off_path += traps.iter().filter(|a| a.tile().0 != 9).count();
    }
    assert!(off_path > 0);
}

const LUMEN: &str = "chess_char_4_06_a";
const ALLY: &str = "chess_char_4_02_a";

fn lumen(skill: usize, allies: &[(i64, i64)]) -> Battle {
    let mut units = vec![unit(1, LUMEN, 10, 4, skill)];
    for (k, &(r, c)) in allies.iter().enumerate() {
        units.push(unit(k as u64 + 2, ALLY, r, c, 0));
    }
    let mut spec = spec(json!(units));
    spec["spawns"] = json!([{"time": 0.1, "enemyKey": "enemy_1007_slime", "count": 1, "interval": 0.1, "routeIndex": 0}]);
    let mut b = build(support::pack(), &spec);
    step(&mut b);
    b
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lumens_far_heals_are_those_outside_range_2_3() {
    // Two ahead and diagonally ahead; behind him and diagonally behind him.
    let tiles = [(10, 6), (9, 5), (10, 3), (9, 3)];
    let mut b = lumen(0, &tiles);
    watch_heals(&mut b);
    for j in 1..=4 {
        set_ratio(&mut b, j, 0.1);
        b.heal(0, j, 100., false);
    }
    let amounts: Vec<_> = heals(&b).iter().map(|h| h.2).collect();
    assert_eq!(amounts.len(), 4);
    for (amount, want) in amounts.iter().zip([1., 1., 0.8, 0.8]) {
        close(amount / amounts[0], want);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lumens_resistance_goes_by_the_health_before_the_heal() {
    let duration = |ratio: f64, amount: f64| {
        let mut b = lumen(0, &[(10, 5)]);
        set_ratio(&mut b, 1, ratio);
        b.heal(0, 1, amount, false);
        left(&b, 1, "resist")
    };
    let long = duration(0.9, 1.);
    let short = duration(0.5, 1.);
    assert!(long > short);
    close(duration(0.75, 1.), long);
    close(duration(0.7, 1.0e6), short);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lumens_emergency_heal_starts_on_cooldown_and_wants_a_hurt_ally() {
    let mut b = lumen(0, &[(10, 5)]);
    mods(&mut b, 0, json!({"aspd":-90}));
    watch_heals(&mut b);
    let stun = |b: &mut Battle, ratio: f64| {
        set_ratio(b, 1, ratio);
        let before = heals(b).len();
        b.apply_status(None, 1, StatusEvent::new(Status::Stun, 0.1));
        heals(b).len() - before
    };
    assert_eq!(stun(&mut b, 0.5), 0, "on cooldown from the start");
    set_ratio(&mut b, 1, 1.);
    while b.time() < 25. {
        step(&mut b);
    }
    assert_eq!(stun(&mut b, 1.), 0, "unhurt");
    advance(&mut b, 10);
    assert_eq!(stun(&mut b, 0.5), 1, "the unhurt ally spent nothing");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lumens_rain_holds_whoever_stands_in_it() {
    const RAIN: &str = "lumen:rain:1";
    let mut b = lumen(0, &[(10, 5), (10, 7), (10, 6)]);
    set_ratio(&mut b, 1, 0.3);
    cast(&mut b);
    while !has(&b, 1, RAIN) {
        assert!(b.time() < 10.);
        step(&mut b);
    }
    assert!(!has(&b, 2, RAIN) && has(&b, 3, RAIN));
    advance(&mut b, 30);
    assert!(b.relocate_ally(2, (9, 6)));
    assert!(b.relocate_ally(3, (10, 8)));
    advance(&mut b, 2);
    assert!(has(&b, 2, RAIN), "one who comes in is rained on");
    assert!((left(&b, 2, RAIN) - left(&b, 1, RAIN)).abs() < 1.5 * b.dt());
    assert!(!has(&b, 3, RAIN), "one who leaves is not");
}

/// Turdus with S2 on (10,4) with three plain allies: A ahead of her, B and C behind her.
fn turdus() -> Battle {
    let mut b = build(
        support::pack(),
        &spec(json!([
            unit(1, "chess_char_3_03_b", 10, 4, 1),
            unit(2, "chess_char_5_25_a", 10, 5, 0),
            unit(3, "chess_char_2_20_b", 9, 3, 0),
            unit(4, "chess_char_3_25_b", 9, 2, 0),
        ])),
    );
    step(&mut b);
    b
}

/// The heals of the S2 chain, with everyone held at RATIOS until it lands.
fn turdus_s2(ratios: [f64; 4]) -> Vec<(usize, f64)> {
    let mut b = turdus();
    // No normal attack in between.
    mods(&mut b, 0, json!({"aspd":-90}));
    for _ in 0..60 {
        step(&mut b);
    }
    let hold = |b: &mut Battle| (0..4).for_each(|j| set_ratio(b, j, ratios[j]));
    hold(&mut b);
    cast(&mut b);
    watch_heals(&mut b);
    while heals(&b).is_empty() {
        hold(&mut b);
        step(&mut b);
    }
    let all = heals(&b);
    all.iter().filter(|h| h.0 == all[0].0).map(|h| (h.1, h.2)).collect()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn turdus_s2_chain_has_no_bonus_link() {
    let chain = turdus_s2([0.2, 0.1, 0.3, 0.4]);
    assert_eq!(chain.iter().map(|h| h.0).collect::<Vec<_>>(), [1, 0, 2, 3]);
    for (link, want) in [(1, 0.85), (2, 0.85), (3, 0.85 * 0.85)] {
        close(chain[link].1 / chain[0].1, want);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn turdus_s2_starts_at_the_exact_lowest_ratio_then_the_nearest() {
    assert_eq!(turdus_s2([0.8, 0.5004, 0.5002, 1.])[0].0, 2);
    assert_eq!(turdus_s2([1., 0.5, 0.5, 1.])[0].0, 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn papyrus_s2_waits_for_its_own_patient() {
    let mut b = build(
        support::pack(),
        &spec(json!([
            unit(1, "chess_char_2_04_b", 10, 4, 1),
            unit(2, ALLY, 10, 5, 0),
            unit(3, ALLY, 9, 5, 0),
        ])),
    );
    for _ in 0..60 {
        step(&mut b);
    }
    // The target is the one with the most HP.
    mods(&mut b, 1, json!({"hpFlat":5000}));
    set_ratio(&mut b, 1, 1.);
    cast(&mut b);
    watch_heals(&mut b);
    for _ in 0..150 {
        set_ratio(&mut b, 1, 1.);
        set_ratio(&mut b, 2, 0.5);
        step(&mut b);
    }
    assert!(b.actors()[0].active);
    assert!(heals(&b).is_empty(), "{:?}", heals(&b));
    for _ in 0..150 {
        set_ratio(&mut b, 1, 0.9);
        step(&mut b);
    }
    assert_eq!(heals(&b)[0].1, 1);
}

const PIECE: &str = "token_10050_monstr_prosts";

fn mon3tr(skill: usize, piece: (i32, i32)) -> (Battle, usize) {
    let mut b = build(
        support::pack(),
        &spec(json!([
            unit(1, "chess_char_5_20_b", 10, 4, skill),
            unit(2, ALLY, 10, 6, 0),
            unit(3, ALLY, 9, 6, 0),
            {"uid":4,"kind":"token","tokenId":PIECE,"ownerUid":1,"row":piece.0,"col":piece.1,"dir":"RIGHT","items":[]},
        ])),
    );
    for _ in 0..60 {
        step(&mut b);
    }
    let token = b.actors().iter().position(|a| a.key() == PIECE).unwrap();
    (b, token)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mon3trs_chain_lands_with_her_shot() {
    let (mut b, _) = mon3tr(0, (12, 8));
    watch_heals(&mut b);
    for _ in 0..200 {
        set_ratio(&mut b, 1, 0.2);
        set_ratio(&mut b, 2, 0.9);
        step(&mut b);
        let all = heals(&b);
        if !all.is_empty() {
            assert_eq!(all[0].1, 1, "{all:?}");
            assert_eq!(all[1].1, 2, "{all:?}");
            assert!(all.iter().all(|h| h.0 == all[0].0), "{all:?}");
            return;
        }
    }
    panic!("no heal");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mon3trs_s2_leaps_again_from_a_reconstruct_inside_the_chain() {
    let (mut b, piece) = mon3tr(1, (10, 7));
    assert!(!b.in_current_range(0, piece));
    cast(&mut b);
    watch_heals(&mut b);
    for _ in 0..200 {
        set_ratio(&mut b, 1, 0.2);
        set_ratio(&mut b, 2, 0.9);
        let max = b.actors()[piece].max_hp();
        b.actor_mut(piece).set_current_hp(max * 0.5);
        step(&mut b);
        if !heals(&b).is_empty() {
            break;
        }
    }
    let first = heals(&b)[0].0;
    assert!(heals(&b).iter().any(|h| h.1 == piece), "{:?}", heals(&b));
    advance(&mut b, 20);
    let extra: Vec<_> = heals(&b).into_iter().filter(|h| (h.0 - first - 0.6).abs() < 0.04).collect();
    assert!(extra.first().is_some_and(|h| h.1 == piece), "{piece} {first} {:?}", heals(&b));
    assert!(extra.len() > 1, "{extra:?}");
}
