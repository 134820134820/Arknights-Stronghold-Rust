use crate::operator_field::{advance, cast, close, scenario};
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff, DeathReason, HealOptions};
use simcore_model::combat::DamageType;

#[derive(Debug, Default)]
struct Hits(Vec<(usize, f64, Vec<&'static str>)>);

fn watch(b: &mut Battle) {
    b.content_mut().insert(Hits::default());
    b.hooks_mut().on_damage_applied.on(999, false, |b, target, d, amount, _| {
        b.content_mut().get_or_default::<Hits>().0.push((target, amount, d.tags.to_vec()));
    });
}

/// What the hits with `tag` struck.
fn struck(b: &Battle, tag: &str) -> Vec<usize> {
    let hits = &b.content().get::<Hits>().unwrap().0;
    let mut targets: Vec<_> = hits.iter().filter(|h| h.2.contains(&tag)).map(|h| h.0).collect();
    targets.sort();
    targets
}

fn foes(b: &Battle) -> Vec<usize> {
    (0..b.actors().len()).filter(|&j| b.actors()[j].is_enemy()).collect()
}

fn join(spec: &mut Value, id: &str, row: i32, col: i32) {
    let units = spec["players"][0]["units"].as_array_mut().unwrap();
    let uid = units.len() + 1;
    units.push(json!({"uid":uid,"kind":"chess","chessId":id,"row":row,"col":col,"dir":"RIGHT","items":[],"skillIndex":0,"potential":1}));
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

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn flametail_ripostes_on_as_many_as_she_can_block() {
    let mut b = scenario("chess_char_5_24_b", 2, 3, None, 20, |_| {});
    let near = foes(&b);
    for &j in &near {
        flags(&mut b, j, json!({"unblockable": true}));
        b.reposition_enemy(j, (7., 9.));
    }
    watch(&mut b);
    b.actor_mut(0).put(Buff::new("test:dodge", json!({"dodgePhys": 1.})));
    let mut hit = crate::support::ordinary_damage(Some(near[0]), DamageType::Phys, 100.);
    hit = b.begin_enemy_attack(near[0], hit.kind).bind(hit);
    b.deal_damage(0, hit);
    advance(&mut b, 60);
    assert_eq!(b.actors()[0].block_capacity(), 2.);
    assert_eq!(struck(&b, "riposte").len(), 2);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn flametail_evades_any_physical_hit_once() {
    let mut b = scenario("chess_char_5_24_b", 0, 1, None, 20, |_| {});
    let e = foes(&b)[0];
    b.reposition_enemy(e, (12., 9.));
    cast(&mut b);
    advance(&mut b, 2);
    assert!(has(&b, 0, "flamtl:evade"));
    let hp = b.actors()[0].hp();
    b.deal_damage(0, crate::support::ordinary_damage(Some(e), DamageType::Phys, 2000.));
    assert!(!has(&b, 0, "flamtl:evade"));
    close(b.actors()[0].hp(), hp);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn flametails_red_pine_covers_who_comes_later() {
    let mut b = scenario("chess_char_5_24_b", 1, 1, None, 20, |spec| join(spec, "chess_char_4_02_a", 9, 7));
    let e = foes(&b)[0];
    b.reposition_enemy(e, (12., 9.));
    b.retreat(1, DeathReason::Retreat, false, false);
    cast(&mut b);
    advance(&mut b, 60);
    b.add_dp(0, 99.);
    assert!(b.redeploy_operator(1, None, None));
    advance(&mut b, 8);
    let held = |b: &Battle| (0..2).filter(|&i| has(b, i, "flamtl:redPine:1")).count();
    assert_eq!(held(&b), 2);
    advance(&mut b, 180);
    assert_eq!(held(&b), 2);
    advance(&mut b, 60);
    assert_eq!(held(&b), 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn flametails_red_pine_leaves_with_her() {
    let mut b = scenario("chess_char_5_24_b", 1, 1, None, 20, |spec| join(spec, "chess_char_4_02_a", 9, 7));
    cast(&mut b);
    advance(&mut b, 30);
    assert!(has(&b, 1, "flamtl:redPine:1"));
    b.retreat(0, DeathReason::Retreat, false, false);
    assert!(!has(&b, 1, "flamtl:redPine:1"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn vulpis_waits_after_her_deployment_too() {
    let mut b = scenario("chess_char_3_13_b", 1, 1, None, 5, |spec| spec["spawns"][0]["time"] = json!(60.));
    let since = b.actors()[0].deployed_at();
    while b.time() < since + 6. {
        assert_eq!(has(&b, 0, "talent:vulpis_regen"), b.time() - b.dt() >= since + 4. - 1e-6, "{}", b.time());
        advance(&mut b, 1);
    }
}

fn struck_by_attacks(b: &Battle) -> Vec<usize> {
    b.content().get::<Hits>().unwrap().0.iter().filter(|h| h.1 > 100.).map(|h| h.0).collect()
}

fn closure_base(b: &Battle) -> usize {
    b.actors().iter().position(|a| a.key() == "token_10066_closur_ourbase").unwrap()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn reaches_only_the_enemies_her_reinforcements_block() {
    let mut b = scenario("chess_char_5_21_b", 1, 2, None, 20, |spec| {
        join(spec, "chess_char_4_02_a", 9, 10);
        let base = json!({"kind":"token","uid":3,"tokenId":"token_10066_closur_ourbase","ownerUid":1,"row":9,"col":9,"dir":"RIGHT","items":[]});
        spec["players"][0]["units"].as_array_mut().unwrap().push(base);
    });
    let [held, free] = foes(&b)[..] else { panic!() };
    flags(&mut b, free, json!({"unblockable": true}));
    b.reposition_enemy(held, (10.1, 9.));
    b.reposition_enemy(free, (9.9, 9.));
    cast(&mut b);
    advance(&mut b, 40);
    let base = closure_base(&b);
    assert!(b.in_current_range(base, 1), "{:?} {:?}", b.actors()[base].tile(), b.range_tiles_of(base).collect::<Vec<_>>());
    assert!(!b.tiles_in_grid(0, b.unextended_attack_grid(0)).any(|t| t == (9, 10)), "{:?}", b.range_tiles_of(0).collect::<Vec<_>>());
    assert_eq!(b.actors()[held].blocker(), Some(1));
    assert_eq!(b.actors()[held].tile(), b.actors()[1].tile());
    watch(&mut b);
    b.actor_mut(1).put(Buff::new("test:disarmed", json!({"atkPct": -1.})));
    advance(&mut b, 120);
    let hits = struck_by_attacks(&b);
    assert!(b.actors()[0].active && !hits.is_empty(), "{:?}", b.range_tiles_of(0).collect::<Vec<_>>());
    assert!(!hits.contains(&free), "{hits:?} {free}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn closures_felled_base_still_marks_her_reinforcements() {
    for (reason, shielded) in [(DeathReason::Killed, true), (DeathReason::Retreat, false)] {
        let mut b = scenario("chess_char_5_21_b", 0, 1, None, 20, |spec| join(spec, "chess_char_4_02_a", 9, 8));
        let base = closure_base(&b);
        assert!(b.in_current_range(base, 1));
        b.retreat(base, reason, false, false);
        advance(&mut b, 5);
        assert!(!b.actors()[base].alive);
        cast(&mut b);
        advance(&mut b, 2);
        assert_eq!(has(&b, 1, "closur:s1:1"), shielded, "{reason:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lets_the_cost_fall_below_zero() {
    let mut b = scenario("chess_char_5_21_b", 0, 1, None, 20, |_| {});
    b.add_dp(0, 1.);
    b.add_dp(0, -100.);
    let floor = b.available_dp(0);
    close(floor, -4.);
    advance(&mut b, 30);
    close(b.available_dp(0), floor + 0.5 * b.dt() * 30.);
    b.add_dp(0, 5. - b.available_dp(0));
    assert!(!b.spend_dp(0, 9.5, 1e-9));
    assert!(b.spend_dp(0, 9., 1e-9));
    close(b.available_dp(0), -4.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn surtrs_first_skill_refills_on_a_kill() {
    let mut b = scenario("chess_char_6_13_b", 0, 1, None, 20, |spec| {
        spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["maxHp"] = json!(1.);
        spec["spawns"].as_array_mut().unwrap().push(json!({"time":50.,"enemyKey":"enemy_1007_slime","count":1,"interval":1.,"routeIndex":0}));
        spec["spawns"][0]["time"] = json!(1.);
    });
    cast(&mut b);
    let full = b.actors()[0].skill_points();
    let mut ticks = 0;
    while !foes(&b).iter().any(|&j| !b.actors()[j].alive) {
        advance(&mut b, 1);
        ticks += 1;
        assert!(ticks < 150);
    }
    advance(&mut b, 1);
    let cost = b.actors()[0].skill_definition().unwrap().cost;
    assert!(b.actors()[0].skill_points() >= cost - 0.1, "{full} {} of {cost}", b.actors()[0].skill_points());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn surtr_is_healed_as_twilight_begins() {
    let mut b = scenario("chess_char_6_13_b", 2, 1, None, 20, |_| {});
    b.deal_damage(0, crate::support::ordinary_damage(None, DamageType::True, 1500.));
    cast(&mut b);
    let mut seconds = 0.;
    while b.actors()[0].hp_ratio() < 0.99 {
        advance(&mut b, 1);
        seconds += b.dt();
        assert!(seconds < 3.);
    }
    // The skill opens after its 0.6 s `begin` animation.
    close(seconds, 0.6 + b.dt());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn surtrs_second_module_lets_the_ember_be_healed() {
    for (module, healed) in [("uniequip_003_surtr", true), ("uniequip_002_surtr", false)] {
        let mut b = scenario("chess_char_6_13_b", 1, 1, Some(module), 20, |_| {});
        b.deal_damage(0, crate::support::ordinary_damage(None, DamageType::True, 1e9));
        assert!(has(&b, 0, "surtr:ember"));
        let hp = b.actors()[0].hp();
        b.heal_with_options(0, 0, 500., HealOptions { regen: false, self_heal: false, ignore_heal_free: false, tags: None });
        assert_eq!(b.actors()[0].hp() > hp, healed, "{module}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mlynar_counts_hidden_enemies_around_him() {
    let mut b = scenario("chess_char_4_13_b", 0, 3, None, 20, |_| {});
    let near = foes(&b);
    for (&j, flag) in near.iter().zip(["stealth", "untargetable", "stealth"]) {
        flags(&mut b, j, json!({flag: true, "unblockable": true}));
        b.reposition_enemy(j, (7.4, 10.4));
    }
    advance(&mut b, 8);
    assert!(has(&b, 0, "mlynar:ranger"));
    b.reposition_enemy(near[0], (8.4, 10.));
    advance(&mut b, 8);
    assert!(!has(&b, 0, "mlynar:ranger"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mlynar_does_not_mark_an_enemy_that_enters_in_stealth() {
    let mut b = scenario("chess_char_4_13_b", 2, 1, None, 20, |_| {});
    let e = foes(&b)[0];
    flags(&mut b, e, json!({"stealth": true, "unblockable": true}));
    b.reposition_enemy(e, (7., 9.));
    cast(&mut b);
    advance(&mut b, 30);
    assert!(b.actors()[0].active && b.in_current_range(0, e));
    assert!(!has(&b, e, "mlynar:mark:1"));
    b.actor_mut(e).remove("test:flags");
    advance(&mut b, 12);
    assert!(has(&b, e, "mlynar:mark:1"));
    flags(&mut b, e, json!({"stealth": true, "unblockable": true}));
    advance(&mut b, 12);
    assert!(has(&b, e, "mlynar:mark:1"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn pallas_passes_over_who_cannot_be_healed() {
    let mut b = scenario("chess_char_6_20_b", 0, 1, None, 20, |spec| join(spec, "chess_char_4_02_a", 9, 7));
    let e = foes(&b)[0];
    b.reposition_enemy(e, (12., 9.));
    let gain = |b: &mut Battle| {
        b.deal_damage(1, crate::support::ordinary_damage(None, DamageType::True, 300.));
        let hp = b.actors()[1].hp();
        b.deal_damage(e, crate::support::ordinary_damage(Some(0), DamageType::Phys, 500.));
        b.actors()[1].hp() - hp
    };
    assert!(gain(&mut b) > 30.);
    flags(&mut b, 1, json!({"healFree": true}));
    close(gain(&mut b), 0.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn thorns_regenerates_two_seconds_after_his_attack_ends() {
    let mut b = scenario("chess_char_5_04_b", 0, 1, None, 20, |_| {});
    let e = foes(&b)[0];
    b.reposition_enemy(e, (7., 9.));
    advance(&mut b, 90);
    b.reposition_enemy(e, (12., 9.));
    let mut last = 0.;
    while !has(&b, 0, "talent:thorns:tide") {
        if b.actors()[0].in_attack_state(b.time()) {
            last = b.time();
        }
        advance(&mut b, 1);
        assert!(b.time() < 20.);
    }
    assert!(last > 0. && (b.time() - last - 2.).abs() < 3. * b.dt(), "{last} {}", b.time());
}

fn ines(module: Option<&str>, count: usize) -> Battle {
    let mut b = scenario("char_4087_ines", 2, count, module, 1, |_| {});
    while b.actors()[0].alive {
        advance(&mut b, 1);
        assert!(b.time() < 5.);
    }
    b
}

fn return_of_ines(b: &mut Battle) {
    b.add_dp(0, 99.);
    while !b.actors()[0].alive {
        advance(b, 1);
        assert!(b.time() < 30.);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ines_sentry_does_not_raise_her_cost() {
    let mut b = ines(None, 1);
    let first = b.actors()[0].redeployment_cost();
    close(first, b.actors()[0].base_deployment_cost());
    return_of_ines(&mut b);
    b.retreat(0, DeathReason::Retreat, false, false);
    assert!(b.actors()[0].redeployment_cost() > first);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ines_module_shortens_the_first_real_withdrawal() {
    let delay = |module| {
        let mut b = ines(Some(module), 1);
        return_of_ines(&mut b);
        b.retreat(0, DeathReason::Retreat, false, false);
        b.actors()[0].redeployment_at() - b.time()
    };
    let (with, without) = (delay("uniequip_002_ines"), delay("none"));
    assert!(with < without * 0.9, "{with} {without}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ines_recall_hits_stealthed_and_flying_enemies() {
    let mut b = ines(None, 3);
    while foes(&b).len() < 3 {
        advance(&mut b, 1);
    }
    let near = foes(&b);
    for (&j, flag) in near.iter().zip(["stealth", "float", "untargetable"]) {
        flags(&mut b, j, json!({flag: true, "unblockable": true}));
        b.reposition_enemy(j, (5., 9.));
    }
    watch(&mut b);
    return_of_ines(&mut b);
    advance(&mut b, 40);
    assert_eq!(struck(&b, "sentryRecall"), near[..2]);
}

#[derive(Debug, Default)]
struct Swings(usize);

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn saga_strikes_a_weak_enemy_twice_in_one_attack() {
    let mut b = scenario("char_362_saga", 2, 1, None, 20, |_| {});
    let e = foes(&b)[0];
    b.reposition_enemy(e, (7., 9.));
    cast(&mut b);
    advance(&mut b, 2);
    b.deal_damage(e, crate::support::ordinary_damage(None, DamageType::True, 80_000.));
    b.content_mut().insert(Swings::default());
    b.hooks_mut().on_attack.on(999, false, |b, _, _, _, _| b.content_mut().get_or_default::<Swings>().0 += 1);
    watch(&mut b);
    advance(&mut b, 90);
    let swings = b.content().get::<Swings>().unwrap().0;
    let hits = b.content().get::<Hits>().unwrap().0.len();
    assert!(swings > 1);
    assert_eq!(hits, 2 * swings);
}
