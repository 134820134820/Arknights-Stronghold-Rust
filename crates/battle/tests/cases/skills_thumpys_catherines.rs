use crate::operator_field::{advance, cast, close, scenario};
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff, DeathReason, SpGainOptions, SpSource};
use simcore_model::combat::{DamageType, Status};

/// One hit: the frame, who took it, how much and the tags.
type Hit = (u64, usize, f64, Vec<&'static str>);

#[derive(Debug, Default)]
struct Hits(Vec<Hit>);

fn watch(b: &mut Battle) {
    b.content_mut().insert(Hits::default());
    b.hooks_mut().on_damage_applied.on(999, false, |b, target, d, amount, _| {
        let hit = (u64::from(b.tick), target, amount, d.tags.to_vec());
        b.content_mut().get_or_default::<Hits>().0.push(hit);
    });
}

fn tagged(b: &Battle, tag: &str) -> Vec<Hit> {
    let hits = &b.content().get::<Hits>().unwrap().0;
    hits.iter().filter(|h| h.3.contains(&tag)).cloned().collect()
}

fn all(b: &Battle) -> &[Hit] {
    &b.content().get::<Hits>().unwrap().0
}

fn frames(hits: &[Hit], from: u64) -> Vec<u64> {
    hits.iter().map(|h| h.0 - from).collect()
}

fn foes(b: &Battle) -> Vec<usize> {
    (0..b.actors().len()).filter(|&j| b.actors()[j].is_enemy()).collect()
}

fn join(spec: &mut Value, id: &str, row: i32, col: i32) {
    let units = spec["players"][0]["units"].as_array_mut().unwrap();
    let uid = units.len() + 1;
    units.push(json!({"uid":uid,"kind":"chess","chessId":id,"row":row,"col":col,"dir":"RIGHT","items":[],"skillIndex":0,"potential":1}));
}

fn bring(spec: &mut Value, token: &str, row: i32, col: i32) {
    let units = spec["players"][0]["units"].as_array_mut().unwrap();
    let uid = units.len() + 1;
    units.push(json!({"kind":"token","uid":uid,"tokenId":token,"ownerUid":1,"row":row,"col":col,"dir":"RIGHT","items":[]}));
}

fn flags(b: &mut Battle, i: usize, flags: Value) {
    let mut buff = Buff::new("test:flags", Value::Null);
    buff.flags = flags;
    buff.persist = true;
    b.actor_mut(i).put(buff);
}

fn has(b: &Battle, i: usize, key: &str) -> bool {
    b.actors()[i].buffs().iter().any(|buff| buff.key == key)
}

fn hurt_element(b: &mut Battle, from: usize, target: usize, amount: f64, element: &'static str) {
    let mut d = crate::support::ordinary_damage(Some(from), DamageType::Element, amount);
    d.element = Some(element);
    b.deal_damage(target, d);
}

fn shield(b: &Battle, i: usize) -> f64 {
    b.actors()[i].buffs().iter().find(|f| f.key == "cathy:shield").map_or(0., |f| f.absorption())
}

fn fill(b: &mut Battle, i: usize) {
    b.gain_skill_points(i, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn thumpys_foam_holds_whom_she_blocks_on_any_tile() {
    let mut b = scenario("char_4235_thumpy", 1, 1, None, 20, |_| {});
    let e = foes(&b)[0];
    b.reposition_enemy(e, (5.45, 9.));
    advance(&mut b, 5);
    assert_eq!(b.actors()[e].blocker(), Some(0));
    cast(&mut b);
    let from = u64::from(b.tick);
    watch(&mut b);
    advance(&mut b, 80);
    let glued = frames(&tagged(&b, "thumpy:glue"), from);
    assert_eq!(glued.len(), 4, "{glued:?}");
    assert_eq!(glued[0], 7);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn yus_shelter_recovers_whole_hp_and_elemental_damage() {
    let mut b = scenario("chess_char_4_07_b", 2, 1, None, 20, |spec| {
        for col in 2..5 {
            join(spec, "chess_char_4_02_a", 9, col);
        }
    });
    let e = foes(&b)[0];
    hurt_element(&mut b, e, 0, 500., "burn");
    b.lose_hp(0, 1000., None, &[]);
    let (hp, max) = (b.actors()[0].hp(), b.actors()[0].max_hp());
    let mut gauge = vec![];
    for f in 1..=9 {
        advance(&mut b, 1);
        let recovered = b.actors()[0].hp() - hp;
        let expected = max * 0.02 / 30. * f64::from(f);
        assert_eq!(recovered.fract(), 0.);
        assert!(recovered == expected.floor() || recovered == expected.ceil());
        gauge.push(b.actors()[0].element_total());
    }
    gauge.dedup();
    assert!(gauge.len() >= 3 && gauge[0] - gauge.last().unwrap() < 30., "{gauge:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn yu_sears_each_enemy_from_its_own_block() {
    let mut b = scenario("chess_char_4_07_b", 0, 2, None, 20, |_| {});
    let near = foes(&b);
    watch(&mut b);
    let mut blocks = vec![];
    for &e in &near {
        b.reposition_enemy(e, (6.4, 9.));
        while b.actors()[e].blocker() != Some(0) {
            advance(&mut b, 1);
        }
        blocks.push(u64::from(b.tick));
        advance(&mut b, 20);
    }
    advance(&mut b, 60);
    for (&e, from) in near.iter().zip(blocks) {
        let hits: Vec<_> = tagged(&b, "dot").into_iter().filter(|h| h.1 == e).collect();
        assert_eq!(frames(&hits, from)[..3], [14, 44, 74]);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn degenbrecher_pulls_three_times_and_no_more_than_she_cuts() {
    let mut b = scenario("chess_char_6_14_b", 2, 9, None, 60, |_| {});
    let near = foes(&b);
    assert_eq!(near.len(), 9);
    for &j in &near {
        flags(&mut b, j, json!({"unblockable": true}));
    }
    cast(&mut b);
    let mut pulls = vec![];
    let mut still = 0;
    for f in 0..125 {
        if f % 30 == 0 || f == 96 {
            for &j in &near {
                b.reposition_enemy(j, (7.4, 9.));
            }
        }
        let at: Vec<_> = near.iter().map(|&j| b.actors()[j].position().0).collect();
        advance(&mut b, 1);
        let moved = near.iter().zip(at).filter(|&(&j, x)| x - b.actors()[j].position().0 > 0.02).count();
        if moved > 0 && still > 1 {
            pulls.push(moved);
        }
        still = if moved > 0 { 0 } else { still + 1 };
    }
    assert_eq!(pulls, [6; 4]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn highmore_restores_her_gauge_one_heal_at_a_time() {
    let mut b = scenario("chess_char_3_04_b", 0, 3, None, 20, |_| {});
    let near = foes(&b);
    hurt_element(&mut b, near[0], 0, 500., "neural");
    // her own first attack is over by then
    advance(&mut b, 10);
    let full = b.actors()[0].element_total();
    assert_eq!(b.actors()[0].block_capacity(), 2.);
    for &j in &near {
        let mut hit = crate::support::ordinary_damage(Some(0), DamageType::Phys, 1000.);
        hit = b.unit_attack(0).bind(hit);
        b.deal_damage(j, hit);
    }
    let gauge: Vec<_> = (0..9)
        .map(|_| {
            advance(&mut b, 1);
            full - b.actors()[0].element_total()
        })
        .collect();
    assert_eq!(gauge, [35., 35., 35., 35., 70., 70., 70., 70., 70.]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn nymphs_soul_loss_strikes_as_it_starts() {
    let mut b = scenario("chess_char_6_10_b", 1, 1, None, 20, |_| {});
    let e = foes(&b)[0];
    b.reposition_enemy(e, (12., 9.));
    hurt_element(&mut b, 0, e, 5000., "apoptosis");
    watch(&mut b);
    let from = u64::from(b.tick);
    let mut hit = crate::support::ordinary_damage(Some(0), DamageType::Arts, 100.);
    hit = b.unit_attack(0).bind(hit);
    b.deal_damage(e, hit.clone());
    advance(&mut b, 20);
    hit.is_skill = true;
    b.deal_damage(e, hit);
    advance(&mut b, 40);
    let hits = tagged(&b, "elementDmg");
    assert_eq!(frames(&hits, from), [3, 20, 50]);
    assert!(hits[1].2 > 2. * hits[0].2 && hits[2].2 == hits[1].2, "{hits:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mantras_overflows_strike_on_the_enemys_own_trigger() {
    let mut b = scenario("chess_char_6_09_b", 2, 1, None, 20, |_| {});
    let e = foes(&b)[0];
    cast(&mut b);
    advance(&mut b, 60);
    watch(&mut b);
    for _ in 0..6 {
        b.status(0, e, Status::Palsy, 30.);
    }
    assert!(tagged(&b, "mantraOverflow").is_empty());
    advance(&mut b, 200);
    let struck = frames(&tagged(&b, "mantraOverflow"), 0);
    assert_eq!(struck.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>(), [51; 3]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mantra_picks_the_gate_she_faces() {
    let pack = crate::support::pack();
    let mut spec =
        serde_json::from_str::<Value>(include_str!("../fixtures/crate.json")).unwrap()["spec"].take();
    spec["players"][0]["units"] = json!([{"uid":1,"kind":"chess","chessId":"chess_char_6_09_b","row":9,"col":6,"dir":"RIGHT","items":[],"skillIndex":2,"potential":6}]);
    let mut route = spec["routes"][0].clone();
    route["end"] = json!([9, 2]);
    let (mut ahead, mut behind) = (route.clone(), route);
    (ahead["start"], behind["start"]) = (json!([9, 8]), json!([9, 4]));
    spec["routes"] = json!([ahead, behind]);
    spec["spawns"] = json!([0, 1].map(|i| json!({"time":0.1,"enemyKey":"enemy_1007_slime","count":1,"interval":0.1,"routeIndex":i})));
    for seed in 0..8 {
        spec["seed"] = json!(1000 + seed);
        let mut data = pack.resolve(&spec).unwrap();
        data["effect"] = pack.effects().clone();
        data["tileSpecialByCell"][9 * 21 + 8] = json!("start");
        data["tileSpecialByCell"][9 * 21 + 4] = json!("start");
        let mut b = crate::support::build(&spec, &data).unwrap();
        advance(&mut b, 15);
        let near = foes(&b);
        assert_eq!(near.len(), 2);
        for j in near {
            assert_eq!(has(&b, j, "palsy"), b.actors()[j].position().0 > 6., "{seed} {:?}", b.actors()[j].position());
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn christine_casts_on_any_enemy_tile() {
    let mut struck = std::collections::BTreeSet::new();
    for seed in 0..12 {
        let mut b = scenario("chess_char_2_09_b", 1, 2, None, 20, |spec| spec["seed"] = json!(1000 + seed));
        let near = foes(&b);
        for (&j, x) in near.iter().zip([7.4, 9.4]) {
            flags(&mut b, j, json!({"unblockable": true}));
            b.reposition_enemy(j, (x, 9.));
        }
        cast(&mut b);
        watch(&mut b);
        advance(&mut b, 80);
        struck.extend(all(&b).iter().map(|h| h.1 - near[0]));
    }
    assert_eq!(struck.into_iter().collect::<Vec<_>>(), [0, 1]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lins_glass_stays_with_the_allies_it_reached_until_she_ends() {
    let mut b = scenario("char_4080_lin", 1, 1, None, 20, |spec| join(spec, "chess_char_4_02_a", 9, 5));
    b.actor_mut(1).set_flying_ally(true);
    cast(&mut b);
    advance(&mut b, 40);
    assert!(!has(&b, 1, "lin:glass"));
    b.actor_mut(1).set_flying_ally(false);
    advance(&mut b, 1);
    assert!(has(&b, 1, "lin:glass"));
    b.actor_mut(1).set_position((2., 9.));
    advance(&mut b, 1);
    assert!(has(&b, 1, "lin:glass"));
    b.end_skill(0);
    advance(&mut b, 1);
    assert!(!has(&b, 1, "lin:glass"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lemuens_second_skill_spends_no_round_on_normal_attacks() {
    let mut b = scenario("chess_char_6_18_b", 1, 1, None, 20, |_| {});
    let e = foes(&b)[0];
    cast(&mut b);
    advance(&mut b, 1);
    let rounds = b.actors()[0].skill_rounds();
    watch(&mut b);
    for _ in 0..200 {
        b.actor_mut(e).remove("lemuen:wanted");
        advance(&mut b, 1);
    }
    assert!(all(&b).len() >= 3);
    assert_eq!(b.actors()[0].skill_rounds(), rounds);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lemuen_takes_a_newcomer_once_and_starts_over() {
    let mut b = scenario("chess_char_6_18_b", 2, 2, None, 20, |_| {});
    let near = foes(&b);
    for &j in &near {
        flags(&mut b, j, json!({"unblockable": true}));
    }
    b.actor_mut(near[1]).put(Buff::new("test:def", json!({"defFlat": 100})));
    b.reposition_enemy(near[0], (8., 9.));
    b.reposition_enemy(near[1], (1., 9.));
    watch(&mut b);
    cast(&mut b);
    advance(&mut b, 1);
    while b.actors()[0].skill_rounds() != 3 {
        advance(&mut b, 1);
    }
    b.reposition_enemy(near[1], (11., 9.));
    advance(&mut b, 200);
    let order: Vec<_> = tagged(&b, "bombard").iter().map(|h| h.1 - near[0]).collect();
    assert_eq!(order, [0, 0, 1, 0, 1]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn narantuya_calms_six_seconds_after_she_comes_in() {
    let mut b = scenario("char_4138_narant", 2, 1, Some("uniequip_003_narant"), 1, |spec| {
        spec["spawns"][0]["time"] = json!(60.);
    });
    let since = b.actors()[0].deployed_at();
    while !has(&b, 0, "talent:narant:calm") {
        advance(&mut b, 1);
    }
    let waited = b.time() - since;
    assert!((6. ..6.1).contains(&waited), "{waited}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn narantuyas_recall_burst_robs_and_gains_up_close() {
    let mut scales = vec![];
    for module in ["uniequip_002_narant", "uniequip_003_narant"] {
        let mut b = scenario("char_4138_narant", 2, 1, Some(module), 20, |_| {});
        let e = foes(&b)[0];
        b.actor_mut(e).put(Buff::new("test:def", json!({"defFlat": -10000})));
        cast(&mut b);
        watch(&mut b);
        let mut before = 0.;
        while tagged(&b, "narant:blast").is_empty() {
            before = b.actors()[0].attack();
            advance(&mut b, 1);
        }
        assert!(b.actors()[0].attack() > before);
        scales.push(tagged(&b, "narant:blast")[0].2 / before);
    }
    close(scales[0] / scales[1], 1.1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn narantuya_counts_one_return_a_throw() {
    #[derive(Debug, Default)]
    struct Caught(u32);
    let mut b = scenario("char_4138_narant", 2, 1, Some("uniequip_003_narant"), 20, |_| {});
    b.hooks_mut()
        .on_boomerang_caught
        .on(999, false, |b, _, _, _| b.content_mut().get_or_default::<Caught>().0 += 1);
    let caught = |b: &Battle| b.content().get::<Caught>().map_or(0, |c| c.0);
    cast(&mut b);
    while caught(&b) == 0 {
        advance(&mut b, 1);
    }
    b.end_skill(0);
    b.actor_mut(0).put(simcore_engine::engine::Buff::new("test:no-time", json!({"spRecoveryFinal":-10.})));
    let mut paid = vec![];
    while caught(&b) < 10 {
        let sp = b.actors()[0].skill_points();
        advance(&mut b, 1);
        if b.actors()[0].skill_points() - sp > 0.5 {
            paid.push(caught(&b));
        }
    }
    assert_eq!(paid, [5, 10]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn nastis_finished_platform_outlives_her() {
    for (upgrades, stays) in [(2, false), (3, true)] {
        let mut b = scenario("char_4212_nasti", 2, 1, None, 3, |spec| {
            spec["spawns"][0]["time"] = json!(60.);
            bring(spec, "token_10061_nasti_nstbld", 9, 4);
        });
        let p = b.actors().iter().rposition(|a| a.key() == "token_10061_nasti_nstbld").unwrap();
        assert_eq!(b.actors()[p].tile(), (9, 5));
        for _ in 0..upgrades {
            fill(&mut b, p);
            advance(&mut b, 60);
        }
        assert_eq!(has(&b, p, "nasti:platform:top"), stays);
        b.retreat(0, DeathReason::Killed, false, false);
        assert!(!b.actors()[1].alive);
        assert_eq!(b.actors()[p].alive, stays);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ironmns_shells_hit_with_his_attack_as_they_land() {
    let dealt = [true, false].map(|early| {
        let mut b = scenario("chess_char_4_15_b", 2, 1, None, 20, |spec| {
            bring(spec, "token_10027_ironmn_pile3", 9, 7);
        });
        let e = foes(&b)[0];
        b.reposition_enemy(e, (10., 9.));
        watch(&mut b);
        let raise = |b: &mut Battle| b.actor_mut(0).put(Buff::new("test:atk", json!({"atkPct": 1.})));
        if early {
            raise(&mut b);
        }
        fill(&mut b, 1);
        advance(&mut b, 3);
        assert!(all(&b).is_empty());
        if !early {
            raise(&mut b);
        }
        advance(&mut b, 30);
        tagged(&b, "summon")[0].2
    });
    assert_eq!(dealt[0], dealt[1]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn catherines_crawler_shields_only_who_is_in_range() {
    let mut b = scenario("chess_char_3_21_b", 0, 1, None, 20, |spec| {
        bring(spec, "token_10041_cathy_catsld", 9, 5);
        join(spec, "chess_char_4_02_a", 9, 3);
    });
    let full = shield(&b, 0);
    assert!(full > 0.);
    b.actor_mut(0).set_position((4., 7.));
    advance(&mut b, 2);
    assert_eq!([0, 2].map(|i| shield(&b, i)), [0., 0.]);
    b.actor_mut(2).set_position((6., 9.));
    advance(&mut b, 2);
    assert_eq!([0, 2].map(|i| shield(&b, i)), [0., full]);
    b.retreat(1, DeathReason::Killed, false, false);
    assert_eq!(shield(&b, 2), 0.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn catherines_overclock_refills_the_shields_of_any_crawler() {
    let mut b = scenario("chess_char_3_21_b", 1, 1, None, 20, |spec| {
        bring(spec, "token_10041_cathy_catsld", 9, 5);
        spec["players"][0]["units"][1]["ownerUid"] = json!(3);
        join(spec, "chess_char_3_21_b", 9, 3);
    });
    assert_eq!(b.actors()[1].summon_owner(), Some(2));
    let e = foes(&b)[0];
    b.deal_damage(0, crate::support::ordinary_damage(Some(e), DamageType::True, 400.));
    cast(&mut b);
    let mut grown = vec![];
    for f in 0..60 {
        let before = shield(&b, 0);
        advance(&mut b, 1);
        if shield(&b, 0) > before {
            grown.push(f);
        }
    }
    assert_eq!(grown.len(), 2, "{grown:?}");
    assert_eq!(grown[1] - grown[0], 30);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn christine_first_pulse_follows_the_spirit_to_the_tile() {
    let times = |x| {
        let mut b = scenario("chess_char_2_09_b", 1, 1, None, 20, |_| {});
        let enemy = foes(&b)[0];
        flags(&mut b, enemy, json!({"unblockable": true}));
        b.reposition_enemy(enemy, (x, 9.));
        cast(&mut b);
        b.content_mut().insert(Hits::default());
        b.hooks_mut().on_damage_applied.on(0, false, |b, j, hit, amount, _| {
            if hit.is_skill && hit.kind == DamageType::Arts {
                let tick = u64::from(b.tick);
                b.content_mut().get_or_default::<Hits>().0.push((tick, j, amount, vec![]));
            }
        });
        let start = u64::from(b.tick);
        advance(&mut b, 100);
        frames(all(&b), start)
    };
    let near = times(7.4);
    let far = times(9.4);
    assert!(near[0] < far[0] && far[0] < 30, "{near:?}, {far:?}");
    for hits in [near, far] {
        assert_eq!(hits[1] - hits[0], 30);
        assert_eq!(hits[2] - hits[1], 30);
    }
}
