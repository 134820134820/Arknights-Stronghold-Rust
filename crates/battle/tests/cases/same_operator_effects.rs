use simcore_engine::engine::Cadence;
use crate::damage_field::{check, field, hit, loss, start, step};
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff, DeathReason, SkillActivation, SpGainOptions, SpSource, StatusEvent};
use simcore_model::combat::{DamageType, Status};

fn pair(id: &str, skill: usize) -> Value {
    let mut spec = field(&[id, id]);
    for unit in spec["players"][0]["units"].as_array_mut().unwrap() {
        unit["skillIndex"] = json!(skill);
        if id.starts_with("char_") {
            let slot = unit["uid"].as_u64().unwrap();
            unit["chessId"] = json!(format!("chess_char_6_diy{slot}_b"));
            unit["diy"] = json!({"charId": id, "skillIndex": skill});
        }
    }
    spec
}

fn skill_hit(b: &mut Battle, source: usize, target: usize) {
    let mut event = crate::support::true_strike(b, source);
    event.is_skill = true;
    b.deal_damage(target, event);
}

// shared
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn two_udflows_share_one_poison() {
    let (mut one, e) = start(&pair("3_10", 0));
    hit(&mut one, 0, e);
    let single = loss(&mut one, e, 31);
    assert!(single > 0.);
    let (mut b, e) = start(&pair("3_10", 0));
    hit(&mut b, 0, e);
    hit(&mut b, 1, e);
    check(loss(&mut b, e, 31), single);
}

// up to 3 layers whoever adds, on the first one's; it goes with her
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn two_asclns_share_three_layers_of_dread() {
    let (mut b, e) = start(&pair("char_4132_ascln", 1));
    let speed = |b: &Battle| b.actors()[e].buffs().iter().filter_map(|f| f.mods()["moveMul"].as_f64()).product::<f64>();
    for i in [0, 1, 0, 1, 0, 1] {
        hit(&mut b, i, e);
    }
    let dread = |b: &Battle| b.actors()[e].buffs().iter().filter(|f| f.key.starts_with("ascln:dread")).map(|f| f.source).collect::<Vec<_>>();
    assert_eq!(dread(&b), [Some(0)]);
    check(speed(&b), 0.46);
    b.retreat(0, DeathReason::Retreat, false, false);
    assert!(dread(&b).is_empty());
    hit(&mut b, 1, e);
    assert_eq!(dread(&b), [Some(1)]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_ascln_with_the_module_is_healed_whoever_put_the_dread_first() {
    let mut spec = pair("char_4132_ascln", 1);
    let modules: [Value; 2] = [Value::Null, json!("uniequip_003_ascln")];
    for (unit, module) in spec["players"][0]["units"].as_array_mut().unwrap().iter_mut().zip(modules) {
        unit["diy"]["uniEquipId"] = module;
    }
    for order in [[0, 1], [1, 0]] {
        let (mut b, e) = start(&spec);
        for i in order {
            hit(&mut b, i, e);
            b.lose_hp(i, 1000., None, &[]);
        }
        let hp = |b: &Battle| [0, 1].map(|i| b.actors()[i].hp());
        let before = hp(&b);
        b.deal_damage(e, crate::support::ordinary_damage(None, DamageType::True, 1e12));
        assert!(!b.actors()[e].is_alive());
        let after = hp(&b);
        assert_eq!(after[0], before[0], "{order:?}");
        assert!(after[1] > before[1], "{order:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn two_eyjafjallas_ignites_multiply() {
    let mut spec = pair("4_02", 1);
    spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["res"] = json!(80.);
    let (mut b, e) = start(&spec);
    let res = |b: &Battle| b.actors()[e].defenses().1;
    let base = res(&b);
    skill_hit(&mut b, 0, e);
    let once = res(&b);
    assert!(once < base);
    skill_hit(&mut b, 1, e);
    check(res(&b), once * once / base);
    // her own second ignite does not add
    skill_hit(&mut b, 1, e);
    check(res(&b), once * once / base);
}

// one for each source
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn two_ws_each_raise_physical_damage_to_a_stunned_enemy() {
    let taken = |ids: &[&str]| {
        let mut spec = field(ids);
        spec["routes"][0]["start"] = json!([10, 5]);
        let (mut b, e) = start(&spec);
        b.status(0, e, Status::Stun, 5.);
        b.deal_damage(e, crate::support::sourceless_damage(DamageType::Phys, 1000., None, None))
    };
    let (one, two) = (taken(&["4_17"]), taken(&["4_17", "4_17"]));
    assert!(one > 1000.);
    check(two, one * one / 1000.);
}

// one for each source
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn two_tockas_shields_coexist() {
    let shields = |casters: &[usize], raise: f64| {
        let (mut b, e) = start(&pair("5_25", 0));
        b.actor_mut(0).put(Buff::new("test:atk", json!({"atkPct": raise})));
        for &i in casters {
            b.gain_skill_points(i, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
            assert!(b.activate_ready_skill(i, SkillActivation::StoredCharge));
        }
        step(&mut b, 45);
        for j in 0..2 {
            b.deal_damage(j, crate::support::ordinary_damage(Some(e), DamageType::True, 1.));
        }
        (0..2).map(|j| b.actors()[j].buffs().iter().map(Buff::absorption).sum::<f64>()).fold(0., f64::max)
    };
    let one = shields(&[0], 0.);
    assert!(one > 0.);
    check(shields(&[0, 1], 0.), 2. * one);
    // the second keeps at least what the first has left
    let raised = shields(&[0], 1.);
    assert!(raised > one);
    check(shields(&[0, 1], 1.), 2. * raised);
}

/// Two of `id` face one enemy between them and cast `skill`, a third operator (4_02) beside it; the most `key` buffs one unit holds.
fn most_held(id: &str, skill: usize, key: &str) -> usize {
    let mut spec = pair(id, skill);
    let units = spec["players"][0]["units"].as_array_mut().unwrap();
    let mut third = units[0].clone();
    third["uid"] = json!(3);
    third["row"] = json!(9);
    third["col"] = json!(2);
    third["skillIndex"] = json!(0);
    third["chessId"] = json!("chess_char_4_02_a");
    third.as_object_mut().unwrap().remove("diy");
    units.push(third);
    units[1]["col"] = json!(3);
    units[1]["dir"] = json!("LEFT");
    spec["routes"][0]["start"] = json!([10, 2]);
    spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["res"] = json!(20.);
    let (mut b, e) = start(&spec);
    for i in 0..3 {
        b.deal_damage(i, crate::support::ordinary_damage(Some(e), DamageType::True, 200.));
    }
    b.status(0, e, Status::Cold, 10.);
    for i in 0..2 {
        b.gain_skill_points(i, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        b.activate_ready_skill(i, SkillActivation::StoredCharge);
    }
    (0..150)
        .map(|_| {
            step(&mut b, 1);
            b.actors()
                .iter()
                .map(|a| a.buffs().iter().filter(|v| v.key.starts_with(key)).count())
                .max()
                .unwrap()
        })
        .max()
        .unwrap()
}

// A unit holds one 脆弱, whoever gives it: the strongest counts.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn two_gnosises_and_other_fragility_count_once() {
    let taken = |copies: usize, other: f64| {
        let mut spec = field(&["4_09", "4_09"][..copies]);
        spec["routes"][0]["start"] = json!([10, 2]);
        let (mut b, e) = start(&spec);
        b.status(0, e, Status::Cold, 5.);
        if other > 0. {
            let mut event = StatusEvent::new(Status::Fragile, 5.);
            event.value = Some(other);
            b.apply_status(None, e, event);
        }
        step(&mut b, 2);
        b.deal_damage(e, crate::support::sourceless_damage(DamageType::True, 1000., None, None))
    };
    let one = taken(1, 0.);
    assert!(one > 1000., "{one}");
    check(taken(2, 0.), one);
    check(taken(1, 0.01), one);
    check(taken(2, 2.), 3000.);
}

// 重装侦察兵 makes its attacker take 1.2 times damage, as the one 脆弱 a unit holds.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_heavy_scouts_exposure_and_other_fragility_count_once() {
    let taken = |exposed: bool, other: f64| {
        let mut spec = field(&["4_02"]);
        spec["spawns"][0]["enemyKey"] = json!("enemy_1402_tgshd_2");
        let (mut b, e) = start(&spec);
        if exposed {
            hit(&mut b, 0, e);
        }
        if other > 0. {
            let mut event = StatusEvent::new(Status::Fragile, 5.);
            event.value = Some(other);
            b.apply_status(None, 0, event);
        }
        b.deal_damage(0, crate::support::sourceless_damage(DamageType::True, 100., None, None))
    };
    check(taken(false, 0.), 100.);
    check(taken(true, 0.), 120.);
    check(taken(true, 0.5), 150.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn independent_effects_of_two_copies_coexist() {
    let held: Vec<_> = [
        ("char_134_ifrit", 0, "ifrit:meltdown"),
        ("char_134_ifrit", 1, "ifrit:pyroDef"),
        ("char_134_ifrit", 1, "ifrit:pyroBurn"),
        ("char_134_ifrit", 2, "ifrit:scorchRes"),
        ("5_20", 0, "talent:monstr:aspd"),
        ("5_15", 0, "rosmon:stable"),
        ("1_17", 1, "meteo:def"),
        ("4_22", 1, "cgbird:barrierRes"),
        ("char_1041_angel2", 1, "angel2:barrier"),
        ("1_05", 0, "frncat:s1"),
    ]
    .into_iter()
    .map(|(id, skill, key)| (key, most_held(id, skill, key)))
    .filter(|&(_, n)| n != 2)
    .collect();
    assert!(held.is_empty(), "{held:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn shared_effects_of_two_copies_are_one() {
    let held: Vec<_> = [
        ("5_01", 0, "agoat2:mist"),
        ("1_16", 0, "leto:rush"),
        ("char_4087_ines", 0, "ines:bleed"),
        ("char_213_mostma", 1, "mostma:slow"),
    ]
    .into_iter()
    .map(|(id, skill, key)| (key, most_held(id, skill, key)))
    .filter(|&(_, n)| n != 1)
    .collect();
    assert!(held.is_empty(), "{held:?}");
}

// One for each source. A kill recasts her 剑雨.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn two_texases_cut_resistance_each() {
    let mut spec = pair("char_1028_texas2", 1);
    spec["players"][0]["units"][0]["row"] = json!(9);
    spec["players"][0]["units"][0]["col"] = json!(2);
    spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["res"] = json!(80.);
    spec["routes"][0]["start"] = json!([10, 3]);
    spec["spawns"][0]["count"] = json!(3);
    spec["spawns"][0]["interval"] = json!(0.1);
    let (mut b, _) = start(&spec);
    step(&mut b, 15);
    let enemies: Vec<_> = (0..b.actors().len()).filter(|&j| b.actors()[j].is_enemy() && b.actors()[j].alive).collect();
    let &[one, two, left] = &enemies[..] else { panic!("{enemies:?}") };
    let mut res = vec![b.actors()[left].defenses().1];
    for (i, victim) in [(0, one), (1, two)] {
        b.deal_damage(victim, crate::support::ordinary_damage(Some(i), DamageType::True, 1e9));
        step(&mut b, 20);
        res.push(b.actors()[left].defenses().1);
    }
    assert!(res[1] < res[0], "{res:?}");
    check(res[2], res[1] * res[1] / res[0]);
}

// Shared; the ally keeps it until the last of them stops.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn two_closures_raise_an_ally_once() {
    let mut spec = pair("5_21", 1);
    let units = spec["players"][0]["units"].as_array_mut().unwrap();
    units.push(json!({"uid":3,"kind":"chess","chessId":"chess_char_4_02_a","row":10,"col":3,"dir":"RIGHT","items":[],"skillIndex":0,"potential":6}));
    let peak = |casters: &[usize]| {
        let (mut b, _) = start(&spec);
        let base = b.actors()[2].defenses().0;
        for &i in casters {
            b.gain_skill_points(i, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
            assert!(b.activate_ready_skill(i, SkillActivation::StoredCharge));
        }
        step(&mut b, 60);
        let both = b.actors()[2].defenses().0;
        if casters.len() == 2 {
            b.retreat(0, DeathReason::Retreat, false, false);
            step(&mut b, 2);
            check(b.actors()[2].defenses().0, both);
        }
        both / base
    };
    let one = peak(&[0]);
    assert!(one > 1.);
    check(peak(&[0, 1]), one);
}

// It pays the deployment cost back once while it counts: the second Closure's share comes when the first one's is gone.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn two_closures_return_a_cost_one_after_the_other() {
    let mut spec = pair("5_21", 1);
    let units = spec["players"][0]["units"].as_array_mut().unwrap();
    units.push(json!({"uid":3,"kind":"chess","chessId":"chess_char_4_02_a","row":10,"col":3,"dir":"RIGHT","items":[],"skillIndex":0,"potential":6}));
    let refunds = |casters: &[usize]| {
        let (mut b, _) = start(&spec);
        b.retreat(2, DeathReason::Retreat, false, false);
        for &i in casters {
            b.gain_skill_points(i, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
            assert!(b.activate_ready_skill(i, SkillActivation::StoredCharge));
        }
        step(&mut b, 60);
        b.add_dp(0, -100.);
        let mut paid = vec![];
        let mut watch = |b: &mut Battle, deploy: bool| {
            let before = b.available_dp(0);
            if deploy {
                assert!(b.redeploy_operator(2, None, None));
            }
            step(b, 2);
            // DP also comes in by itself, a fraction of a point
            paid.push((b.available_dp(0) - before).floor());
        };
        watch(&mut b, true);
        watch(&mut b, false);
        b.retreat(0, DeathReason::Retreat, false, false);
        watch(&mut b, false);
        paid
    };
    let once = refunds(&[0]);
    assert!(once[0] > 0.);
    assert_eq!(once[1..], [0., 0.]);
    assert_eq!(refunds(&[0, 1]), [once[0], 0., once[0]]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ines_bleed_keeps_the_attack_of_its_stab() {
    let bled = |raise: bool| {
        let mut spec = pair("char_4087_ines", 0);
        spec["players"][0]["units"].as_array_mut().unwrap().truncate(1);
        spec["routes"][0]["start"] = json!([10, 2]);
        let (mut b, e) = start(&spec);
        b.gain_skill_points(0, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        b.activate_ready_skill(0, SkillActivation::StoredCharge);
        let bleeds = |b: &Battle| b.actors()[e].buffs().iter().any(|v| v.key.starts_with("ines:bleed"));
        for _ in 0..90 {
            if !bleeds(&b) {
                step(&mut b, 1);
            }
        }
        assert!(bleeds(&b));
        // only the bleed is left to hurt it
        b.status(e, 0, Status::Stun, 5.);
        if raise {
            b.actor_mut(0).put(Buff::new("test:atk", json!({"atkPct": 1.})));
        }
        loss(&mut b, e, 31)
    };
    let one = bled(false);
    assert!(one > 0.);
    check(bled(true), one);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_next_stab_renews_ines_bleed_at_its_own_attack() {
    let mut spec = pair("char_4087_ines", 0);
    spec["routes"][0]["start"] = json!([10, 2]);
    let (mut b, e) = start(&spec);
    let bleed = |b: &Battle| {
        b.actors()[e].buffs().iter().find(|v| v.key == "ines:bleed").map(|v| (v.source, v.ticker.as_ref().unwrap().data))
    };
    let stab = |b: &mut Battle, i: usize, before: Option<(Option<usize>, f64)>| {
        b.gain_skill_points(i, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        b.activate_ready_skill(i, SkillActivation::StoredCharge);
        for _ in 0..90 {
            if bleed(b) == before {
                step(b, 1);
            }
        }
        bleed(b).unwrap()
    };
    let (source, first) = stab(&mut b, 0, None);
    assert_eq!(source, Some(0));
    for i in 0..2 {
        b.actor_mut(i).set_no_attack(true);
    }
    check(loss(&mut b, e, 25), 0.);
    check(loss(&mut b, e, 3), first);
    b.actor_mut(1).set_no_attack(false);
    b.actor_mut(1).put(Buff::new("test:atk", json!({"atkPct": 1.})));
    let (source, second) = stab(&mut b, 1, Some((source, first)));
    assert_eq!(source, Some(0));
    check(second, 2. * first);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_mon3tr_gains_nothing_by_healing_a_mon3tr() {
    let held = |target: usize| {
        let (mut b, _) = start(&field(&["5_20", "5_20", "4_02"]));
        b.deal_damage(target, crate::support::sourceless_damage(DamageType::True, 100., None, None));
        b.heal(0, target, 50., false);
        [0, target].map(|j| b.actors()[j].buffs().iter().any(|v| v.key == "talent:monstr:aspd:1"))
    };
    assert_eq!(held(2), [true, true]);
    assert_eq!(held(1), [false, true]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn two_cathys_forge_an_ally_once() {
    let attack = |count: usize| {
        let mut spec = field(&["4_02", "3_21", "3_21"][..=count]);
        spec["routes"][0]["start"] = json!([10, 5]);
        let (mut b, _) = start(&spec);
        let base = b.actors()[0].attack();
        b.actor_mut(0).put(Buff::new("cathy:shield", Value::Null));
        step(&mut b, 15);
        b.actors()[0].attack() / base
    };
    let one = attack(1);
    assert!(one > 1.);
    check(attack(2), one);

    // Neither her own skill nor another's adds a second share to a 凯瑟琳 with a shield.
    let mut spec = field(&["4_02", "3_21", "3_21"]);
    spec["routes"][0]["start"] = json!([10, 5]);
    let (mut b, _) = start(&spec);
    let base = b.actors()[1].attack();
    b.actor_mut(1).put(Buff::new("cathy:shield", Value::Null));
    step(&mut b, 15);
    check(b.actors()[1].attack(), base);

    // The other does not take over when the giver leaves, only once the ally gets a new shield.
    let base = b.actors()[0].attack();
    let shield = |b: &mut Battle| {
        b.actor_mut(0).put(Buff::new("cathy:shield", Value::Null));
        step(b, 2);
        b.actors()[0].attack() / base
    };
    check(shield(&mut b), one);
    let giver = b.actors()[0].buffs().iter().find(|f| f.key == "cathy:forge").and_then(|f| f.source).unwrap();
    b.retreat(giver, DeathReason::Retreat, false, false);
    step(&mut b, 2);
    check(b.actors()[0].attack(), base);
    b.actor_mut(0).remove("cathy:shield");
    step(&mut b, 2);
    check(shield(&mut b), one);
}

// Shared; the mark that came first answers a 卡西米尔 attack.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn two_mlynars_marks_answer_an_attack_once() {
    let lost = |casters: &[usize]| {
        let mut spec = pair("4_13", 2);
        spec["routes"][0]["start"] = json!([10, 3]);
        let (mut b, e) = start(&spec);
        for &i in casters {
            b.gain_skill_points(i, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
            assert!(b.activate_ready_skill(i, SkillActivation::StoredCharge));
        }
        step(&mut b, 5);
        let hp = b.actors()[e].hp();
        let mut event = crate::support::ordinary_damage(Some(0), DamageType::True, 1.);
        event = b.unit_attack(0).bind(event);
        b.deal_damage(e, event);
        hp - b.actors()[e].hp()
    };
    let one = lost(&[0]);
    assert!(one > 1., "{one}");
    check(lost(&[0, 1]), one);
}

/// Two of `id` left and right of one enemy, the second one casting; the source that holds `key` on the enemy, then the
/// one that does once the first has left.
fn holders(id: &str, skill: usize, module: Option<&str>, key: &str) -> [Option<usize>; 2] {
    let mut spec = pair(id, skill);
    let units = spec["players"][0]["units"].as_array_mut().unwrap();
    units[1]["col"] = json!(3);
    units[1]["dir"] = json!("LEFT");
    if let Some(module) = module {
        for unit in units {
            unit["diy"]["uniEquipId"] = json!(module);
        }
    }
    spec["routes"][0]["start"] = json!([10, 2]);
    let (mut b, e) = start(&spec);
    let holder = |b: &Battle| b.actors()[e].buffs().iter().find(|f| f.key == key).and_then(|f| f.source);
    assert_eq!(holder(&b), Some(0));
    b.gain_skill_points(1, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!(b.activate_ready_skill(1, SkillActivation::StoredCharge));
    step(&mut b, 30);
    let first = holder(&b);
    b.retreat(0, DeathReason::Retreat, false, false);
    step(&mut b, 1);
    [first, holder(&b)]
}

// The slow scales the final value: the first one stays, unless the module ranks it by its strength.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_first_mostimas_slow_stays_unless_her_module_ranks_them() {
    let slow = |module| holders("char_213_mostma", 2, module, "mostma:slow");
    assert_eq!(slow(None), [Some(0), Some(1)]);
    assert_eq!(slow(Some("uniequip_002_mostma")), [Some(1), Some(1)]);
}

// Each its own effect, a scaler of the final value: the first one stays.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn slows_of_two_kinds_multiply_and_of_one_kind_the_first_stays() {
    let (mut b, e) = start(&field(&["2_23", "1_13", "1_13"]));
    let slow = |b: &Battle| b.actors()[e].buffs().iter().filter_map(|f| f.mods()["moveMul"].as_f64()).product::<f64>();
    let give = |b: &mut Battle, i, group, value| b.apply_status(Some(i), e, StatusEvent::scaler(Status::Slow, group, 5., value));
    give(&mut b, 0, "cuttle:slow", 0.5);
    give(&mut b, 1, "frostl:slow", 0.2);
    check(slow(&b), 0.4);
    give(&mut b, 2, "frostl:slow", 0.4);
    check(slow(&b), 0.4);
    b.actor_mut(e).remove("cuttle:slow");
    check(slow(&b), 0.8);
}

// One for each source.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn two_specters_dolls_each_slow() {
    let mut spec = pair("4_10", 0);
    spec["players"][0]["units"][1]["col"] = json!(3);
    spec["routes"][0]["start"] = json!([10, 2]);
    let (mut b, e) = start(&spec);
    for i in 0..2 {
        b.deal_damage(i, crate::support::ordinary_damage(Some(e), DamageType::True, 1e6));
    }
    let slows = (0..150).map(|_| {
        step(&mut b, 1);
        b.actors()[e].buffs().iter().filter(|f| f.key.starts_with("ghost2:embrace")).count()
    });
    assert_eq!(slows.max(), Some(2));
}

// The shields two of her give one ally take turns.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_ally_robbed_by_two_exusiais_wears_one_shield_at_a_time() {
    let mut spec = pair("char_1041_angel2", 1);
    let units = spec["players"][0]["units"].as_array_mut().unwrap();
    units[1]["row"] = json!(9);
    units[1]["col"] = json!(1);
    let mut robbed = units[0].clone();
    robbed["uid"] = json!(3);
    robbed["col"] = json!(2);
    robbed["skillIndex"] = json!(0);
    robbed["chessId"] = json!("chess_char_4_02_a");
    robbed.as_object_mut().unwrap().remove("diy");
    units.push(robbed);
    let (mut b, e) = start(&spec);
    let worn = |b: &Battle, j: usize| {
        let shields = b.actors()[j].buffs().iter().filter(|f| f.key.starts_with("angel2:barrier"));
        shields.map(|f| (f.source.unwrap(), f.absorption())).collect::<Vec<_>>()
    };
    let cast = |b: &mut Battle, i: usize| {
        b.gain_skill_points(i, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        assert!(b.activate_ready_skill(i, SkillActivation::StoredCharge));
    };
    b.actor_mut(1).put(Buff::new("test:hp", json!({"hpMul": 2.})));
    cast(&mut b, 0);
    step(&mut b, 20);
    let first = worn(&b, 2);
    assert_eq!(first.len(), 1);
    // The amount scales with the giver's max HP.
    let whole = first[0].1;
    let share = whole / b.actors()[0].max_hp();
    assert!((share * 100. - (share * 100.).round()).abs() < 1e-9, "{share}");
    cast(&mut b, 1);
    step(&mut b, 20);
    let one = worn(&b, 2);
    assert_eq!((one.len(), one[0].0), (1, 0));
    // the second one's own shield is hers alone, and the waiting one has not begun to fade when its turn comes
    assert_eq!(worn(&b, 1).len(), 1);
    let left = one[0].1;
    b.deal_damage(2, crate::support::ordinary_damage(Some(e), DamageType::True, left));
    let next = worn(&b, 2);
    assert_eq!((next.len(), next[0].0), (1, 1));
    check(next[0].1, 2. * whole);
    // it loses its share once a second
    step(&mut b, 29);
    check(worn(&b, 2)[0].1, 2. * whole);
    step(&mut b, 2);
    assert!(worn(&b, 2)[0].1 < 2. * whole);
    b.end_skill(0);
    assert_eq!(b.actors()[2].buff("angel2:stolen").unwrap().source, Some(1));
    b.end_skill(1);
    assert!(b.actors()[2].buff("angel2:stolen").is_none());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn pith_nearby_attack_stacks_per_caster() {
    let mut spec = field(&["3_02", "3_02"]);
    for unit in spec["players"][0]["units"].as_array_mut().unwrap() {
        unit["standIn"] = json!(true);
    }
    let (mut b, _) = start(&spec);
    let bonus = |b: &Battle| b.actors()[0].buffs().iter().filter(|f| f.key == "talent:accast")
        .map(|f| f.mods()["atkPct"].as_f64().unwrap()).sum::<f64>();
    check(bonus(&b), 0.2);
    b.retreat(1, DeathReason::Retreat, false, false);
    step(&mut b, 1);
    check(bonus(&b), 0.1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn bubble_first_spike_keeps_its_own_expiry() {
    let mut spec = field(&["2_03", "2_03"]);
    spec["players"][0]["units"][1]["chessId"] = json!("chess_char_2_03_b");
    spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["atk"] = json!(100.);
    let (mut b, e) = start(&spec);
    hit(&mut b, e, 0);
    let first = b.actors()[e].buffs().iter().find(|f| f.key == "bubble:spike").unwrap().mods().as_object().unwrap().values().next().unwrap().as_f64().unwrap();
    step(&mut b, 30);
    hit(&mut b, e, 1);
    check(b.actors()[e].buffs().iter().find(|f| f.key == "bubble:spike").unwrap().mods().as_object().unwrap().values().next().unwrap().as_f64().unwrap(), first);
    step(&mut b, 125);
    assert!(b.actors()[e].buffs().iter().find(|f| f.key == "bubble:spike").unwrap().mods().as_object().unwrap().values().next().unwrap().as_f64().unwrap() < first);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn nian_fortifies_by_one_layer_per_fifth_second() {
    let mut spec = pair("char_2014_nian", 0);
    for u in spec["players"][0]["units"].as_array_mut().unwrap() {
        u["diy"]["uniEquipId"] = json!("uniequip_003_nian");
    }
    let (mut b, _) = start(&spec);
    let hp = |b: &Battle| b.actors()[0].buffs().iter()
        .find(|f| f.key == "trait:nian:fortify").unwrap().mods()["hpPct"].as_f64().unwrap();
    step(&mut b, 2);
    let first = hp(&b);
    step(&mut b, 6);
    check(hp(&b), 2. * first);
    b.retreat(1, DeathReason::Retreat, false, false);
    step(&mut b, 1);
    check(hp(&b), 2. * first);
    step(&mut b, 5);
    check(hp(&b), first);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn nian_iron_guard_falls_back_without_a_gap() {
    let mut spec = pair("char_2014_nian", 2);
    let mut ally = field(&["2_03"])["players"][0]["units"][0].take();
    ally["uid"] = json!(3);
    ally["col"] = json!(2);
    spec["players"][0]["units"][1]["col"] = json!(3);
    spec["players"][0]["units"].as_array_mut().unwrap().push(ally);
    let (mut b, _) = start(&spec);
    let base = b.actors()[2].defense();
    for i in 0..2 {
        b.gain_skill_points(i, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        assert!(b.activate_ready_skill(i, SkillActivation::StoredCharge));
        step(&mut b, 30);
    }
    let both = b.actors()[2].defense();
    assert!(both > base);
    b.end_skill(0);
    check(b.actors()[2].defense(), both);
    b.end_skill(1);
    check(b.actors()[2].defense(), base);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn two_exusiais_can_bless_the_same_ally() {
    let mut spec = pair("char_103_angel", 0);
    for u in spec["players"][0]["units"].as_array_mut().unwrap() {
        u["diy"]["uniEquipId"] = json!("uniequip_002_angel");
    }
    let mut ally = field(&["2_03"])["players"][0]["units"][0].take();
    ally["uid"] = json!(3);
    ally["col"] = json!(3);
    spec["players"][0]["units"].as_array_mut().unwrap().push(ally);
    let (mut b, _) = start(&spec);
    let sources = |b: &Battle| b.actors()[2].buffs().iter().filter(|f| f.key == "talent:angel_bless_ally")
        .map(|f| f.source.unwrap()).collect::<Vec<_>>();
    assert_eq!(sources(&b), [0, 1]);
    b.retreat(0, DeathReason::Retreat, false, false);
    assert_eq!(sources(&b), [1]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn suzuran_first_aura_owns_the_sluggish_check() {
    let mut spec = pair("5_12", 2);
    spec["players"][0]["units"][1]["chessId"] = json!("chess_char_5_12_b");
    spec["routes"][0]["start"] = json!([10, 3]);
    let (mut b, e) = start(&spec);
    b.status(0, e, Status::Sluggish, 10.);
    step(&mut b, 1);
    let fragile = |b: &mut Battle| {
        b.deal_damage(e, crate::support::ordinary_damage(None, DamageType::True, 100.)) / 100. - 1.
    };
    let first = fragile(&mut b);
    b.gain_skill_points(1, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!(b.activate_ready_skill(1, SkillActivation::StoredCharge));
    step(&mut b, 35);
    check(fragile(&mut b), first);
    b.retreat(0, DeathReason::Retreat, false, false);
    step(&mut b, 2);
    assert!(fragile(&mut b) > first);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn pramanix_first_aura_owns_the_low_hp_check() {
    let mut spec = field(&["3_09", "3_09"]);
    spec["players"][0]["units"][0]["potential"] = json!(1);
    spec["routes"][0]["start"] = json!([10, 3]);
    let (mut b, e) = start(&spec);
    b.actor_mut(e).set_current_hp(100000.);
    step(&mut b, 1);
    let fragile = |b: &mut Battle| {
        b.deal_damage(e, crate::support::ordinary_damage(None, DamageType::True, 100.)) / 100. - 1.
    };
    check(fragile(&mut b), 0.3);
    b.retreat(0, DeathReason::Retreat, false, false);
    step(&mut b, 2);
    check(fragile(&mut b), 0.33);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn virtuosa_first_aura_owns_decay_amplification() {
    let mut spec = pair("char_245_cello", 0);
    spec["players"][0]["units"][0]["potential"] = json!(1);
    spec["routes"][0]["start"] = json!([10, 3]);
    let (mut b, e) = start(&spec);
    let mut event = crate::support::ordinary_damage(None, DamageType::Element, 100.);
    event.element = Some("apoptosis");
    b.deal_damage(e, event);
    check(b.actors()[e].element_gauge("apoptosis"), 120.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn virtuosa_second_skill_adds_decay_once_per_hit() {
    let mut spec = pair("char_245_cello", 1);
    let mut ally = field(&["2_03"])["players"][0]["units"][0].take();
    ally["uid"] = json!(3);
    ally["col"] = json!(3);
    spec["players"][0]["units"].as_array_mut().unwrap().push(ally);
    let (mut b, e) = start(&spec);
    b.actor_mut(2).put(Buff::new("test:atk", json!({"atkFlat":5000.})));
    let mut amounts = Vec::new();
    for i in 0..2 {
        b.gain_skill_points(i, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        assert!(b.activate_ready_skill(i, SkillActivation::StoredCharge));
        step(&mut b, 30);
        let before = b.actors()[e].element_gauge("apoptosis");
        hit(&mut b, 2, e);
        amounts.push(b.actors()[e].element_gauge("apoptosis") - before);
    }
    assert!(amounts[0] > 0.);
    check(amounts[1], amounts[0]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ascalon_dread_keeps_longer_remaining_time_at_cap() {
    let mut spec = pair("char_4132_ascln", 1);
    spec["players"][0]["units"][1]["diy"]["uniEquipId"] = json!("uniequip_002_ascln");
    let (mut b, e) = start(&spec);
    let duration = |b: &Battle| b.actors()[e].buff("ascln:dread").unwrap().left;
    hit(&mut b, 0, e);
    check(duration(&b), 25.);
    hit(&mut b, 1, e);
    check(duration(&b), 30.);
    for _ in 0..2 {
        step(&mut b, 3);
        hit(&mut b, 0, e);
    }
    check(duration(&b), 29.8);
    assert_eq!(b.actors()[e].buff("ascln:dread").unwrap().source, Some(0));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn siege_self_and_neighbor_reduce_physical_damage_separately() {
    let (mut b, e) = start(&pair("5_14", 0));
    let raw = b.actors()[0].defense() + 500.;
    let loss = b.deal_damage(0, crate::support::ordinary_damage(Some(e), DamageType::Phys, raw));
    check(loss, 500. * 0.78 * 0.78);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn two_theresas_reduce_a_sarkaz_hit_once() {
    let mut spec = field(&["6_12", "6_12", "2_03"]);
    spec["spawns"][0]["enemyKey"] = json!("enemy_1010_demon");
    let (mut b, e) = start(&spec);
    let damage = b.deal_damage(2, crate::support::ordinary_damage(Some(e), DamageType::True, 500.));
    check(damage, 425.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn chen_reprimand_gives_one_point_per_period() {
    let (mut b, _) = start(&pair("char_010_chen", 2));
    let before = b.actors()[0].skill_points();
    step(&mut b, 120);
    check(b.actors()[0].skill_points() - before, 1.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn chongyue_can_lift_another_chongyues_mark() {
    let mut spec = pair("char_2024_chyue", 1);
    spec["routes"][0]["start"] = json!([10, 3]);
    let (mut b, e) = start(&spec);
    let mut mark = Buff::new("talent:chyue:mark#1", Value::Null);
    mark.source = Some(0);
    b.actor_mut(e).put(mark);
    b.gain_skill_points(1, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!(b.activate_ready_skill(1, SkillActivation::StoredCharge));
    assert!((0..60).any(|_| {
        step(&mut b, 1);
        b.actors()[e].flag(simcore_engine::engine::Flag::Levitate)
    }));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wisadel_afterimages_are_unique_across_hosts() {
    let mut spec = pair("char_1035_wisdel", 0);
    spec["routes"][0]["start"] = json!([10, 3]);
    let (mut b, e) = start(&spec);
    for i in 0..2 {
        assert!(b.force_attack(i, Some(&[e]), false));
    }
    let mut peak = 0;
    for _ in 0..30 {
        step(&mut b, 1);
        peak = peak.max(b.actors()[e].buffs().iter().filter(|f| f.key.starts_with("wisdel:mark")).count());
    }
    assert_eq!(peak, 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn dusk_refreshes_another_dusks_freeling_on_the_tile() {
    use crate::attack_field::{field, op};
    let mut b = field(vec![op("chess_char_6_17_b", 0, 6), op("chess_char_6_17_b", 0, 5)], 8, 1);
    let e = crate::operator_field::enemy(&b);
    assert!(b.force_attack(0, Some(&[e]), false));
    let token = b.actors().iter().position(|a| a.summon_owner() == Some(0)).unwrap();
    let hp = b.actors()[token].max_hp();
    b.actor_mut(token).set_current_hp(1.);
    assert!(b.force_attack(1, Some(&[e]), false));
    check(b.actors()[token].hp(), hp);
    assert_eq!(b.actors()[token].summon_owner(), Some(0));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn shu_second_field_cannot_keep_another_teleport_origin() {
    let mut spec = pair("5_05", 2);
    spec["routes"][0]["start"] = json!([10, 3]);
    let (mut b, e) = start(&spec);
    for i in 0..2 {
        b.heal(i, 1, 100., false);
        b.gain_skill_points(i, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        assert!(b.activate_ready_skill(i, SkillActivation::StoredCharge));
    }
    step(&mut b, 35);
    b.reposition_enemy(e, (4., 10.));
    step(&mut b, 2);
    b.end_skill(0);
    b.reposition_enemy(e, (9., 10.));
    step(&mut b, 2);
    assert_eq!(b.actors()[e].tile(), (10, 9));
}

#[derive(Default, Debug)]
struct Slashes(Vec<(u32, f64)>);

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn silverash_stored_slashes_use_the_first_givers_skill() {
    let hits = |tiers: [&str; 2], casters: &[usize]| {
        let mut spec = field(&["5_08", "5_08", "1_12"]);
        for i in 0..2 {
            spec["players"][0]["units"][i]["chessId"] = json!(tiers[i]);
            spec["players"][0]["units"][i]["skillIndex"] = json!(1);
        }
        spec["routes"][0]["start"] = json!([10, 4]);
        let (mut b, e) = start(&spec);
        b.retreat(2, DeathReason::Retreat, false, false);
        for &i in casters {
            b.gain_skill_points(i, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
            assert!(b.activate_ready_skill(i, SkillActivation::StoredCharge));
            b.actor_mut(i).clear_skill_points();
            step(&mut b, 60);
        }
        b.hooks_mut().on_damage_hit.on(0, false, |b, _, hit| {
            if hit.source.is_none() && hit.tags.contains(&"svash2") {
                let at = b.tick;
                b.content_mut().get_or_default::<Slashes>().0.push((at, hit.amount));
            }
        });
        assert!(b.redeploy_operator(2, None, None));
        let atk = b.actors()[2].attack();
        b.reposition_enemy(e, (4., 10.));
        step(&mut b, 50);
        let hits = &b.content().get::<Slashes>().unwrap().0;
        hits.iter().map(|&(at, amount)| (at, amount / atk)).collect::<Vec<_>>()
    };
    const A: &str = "chess_char_5_08_a";
    const B: &str = "chess_char_5_08_b";
    let (low, high) = (hits([A, B], &[0]), hits([A, B], &[1]));
    assert_eq!((low.len(), high.len()), (1, 1));
    assert!(high[0].1 > low[0].1);
    let both = hits([A, B], &[0, 1]);
    assert_eq!(both.len(), 2);
    assert_eq!(both[1].0 - both[0].0, 12);
    for hit in both {
        check(hit.1, low[0].1);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn raidian_speed_stacks_per_adjacent_source() {
    let mut spec = field(&["4_09", "2_03", "4_09"]);
    for j in [0, 2] {
        spec["players"][0]["units"][j]["standIn"] = json!(true);
    }
    let (mut b, _) = start(&spec);
    let speed = |b: &Battle| b.actors()[1].buffs().iter().filter(|f| f.key == "acsupo:t1")
        .map(|f| f.mods()["aspd"].as_f64().unwrap()).sum::<f64>();
    check(speed(&b), 20.);
    b.retreat(0, DeathReason::Retreat, false, false);
    step(&mut b, 1);
    check(speed(&b), 10.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn typhon_rain_can_reach_the_other_mark() {
    #[derive(Debug, Default)]
    struct Rain(Vec<(usize, usize)>);
    let mut spec = pair("char_2012_typhon", 2);
    for i in 0..2 {
        spec["players"][0]["units"][i]["row"] = json!(9);
        spec["players"][0]["units"][i]["col"] = json!(5 + i * 5);
    }
    spec["spawns"][0]["count"] = json!(2);
    let (mut b, e) = start(&spec);
    step(&mut b, 8);
    let other = b.actors().iter().enumerate().find(|(j, a)| *j != e && a.is_enemy() && a.is_alive()).unwrap().0;
    b.reposition_enemy(e, (8., 9.));
    b.reposition_enemy(other, (13., 9.));
    b.hooks_mut().on_damage_hit.on(0, false, |b, j, hit| {
        if hit.tags.contains(&"typhon:rain") {
            b.content_mut().get_or_default::<Rain>().0.push((hit.source.unwrap(), j));
        }
    });
    for i in 0..2 {
        b.gain_skill_points(i, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        assert!(b.activate_ready_skill(i, SkillActivation::StoredCharge));
    }
    step(&mut b, 240);
    let rain = &b.content().get::<Rain>().unwrap().0;
    assert!(rain.contains(&(0, e)) && rain.contains(&(1, other)), "{rain:?}");
    assert!(rain.contains(&(1, e)) && rain.contains(&(0, other)), "{rain:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lappland_drone_fields_share_a_damage_pulse() {
    #[derive(Debug, Default)]
    struct Pulses(usize);
    let pulses = |count: usize| {
        let mut spec = pair("6_06", 2);
        spec["routes"][0]["start"] = json!([10, 3]);
        let (mut b, _) = start(&spec);
        b.hooks_mut().on_damage_hit.on(0, false, |b, _, hit| {
            if hit.tags.contains(&"dot") && hit.tags.contains(&"drone") {
                b.content_mut().get_or_default::<Pulses>().0 += 1;
            }
        });
        for i in 0..count {
            b.gain_skill_points(i, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
            assert!(b.activate_ready_skill(i, SkillActivation::StoredCharge));
        }
        step(&mut b, 180);
        b.content().get::<Pulses>().unwrap().0
    };
    let one = pulses(1);
    assert!(one > 0);
    assert_eq!(pulses(2), one);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn shining_barriers_take_turns_by_defense_bonus() {
    let mut spec = pair("char_147_shining", 1);
    spec["players"][0]["units"][0]["chessId"] = json!("chess_char_5_diy1_a");
    let mut tank = field(&["2_03"])["players"][0]["units"][0].take();
    tank["uid"] = json!(3);
    tank["col"] = json!(3);
    spec["players"][0]["units"].as_array_mut().unwrap().push(tank);
    let (mut b, e) = start(&spec);
    b.actor_mut(2).set_current_hp(100.);
    for i in 0..2 {
        b.gain_skill_points(i, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    }
    step(&mut b, 40);
    let active = |b: &Battle| b.actors()[2].buffs().iter().filter(|f| f.key == "shining:barrier")
        .map(|f| f.source.unwrap()).collect::<Vec<_>>();
    assert_eq!(active(&b), [1]);
    let shield = b.actors()[2].buff("shining:barrier").unwrap().absorption();
    b.deal_damage(2, crate::support::ordinary_damage(Some(e), DamageType::True, shield));
    assert_eq!(active(&b), [0]);
}

fn check_hit_rate(spec: &Value, rate: f64, activate: bool) {
    let mut spec = spec.clone();
    let mut target = field(&["2_03"])["players"][0]["units"][0].take();
    target["uid"] = json!(3);
    target["col"] = json!(4);
    spec["players"][0]["units"].as_array_mut().unwrap().push(target);
    let run = || {
        let (mut b, e) = start(&spec);
        step(&mut b, 30);
        if activate {
            for i in 0..2 {
                b.actor_mut(i).resume_skill_without_events();
            }
        }
        (b, e)
    };
    let (mut dice, _) = run();
    let (mut b, e) = run();
    let shots: Vec<_> = (0..8).map(|_| {
        (dice.rng_draw(), b.begin_enemy_attack(e, DamageType::Arts))
    }).collect();
    for (roll, attack) in shots {
        let mut hit = crate::support::ordinary_damage(Some(e), DamageType::Arts, 100.);
        hit = attack.bind(hit);
        assert_eq!(b.deal_damage(2, hit) > 0., roll < rate, "roll {roll}, target {} hp {} enemy {e}", b.actors()[2].key(), b.actors()[2].hp());
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn raidian_lures_multiply_hit_rates() {
    let mut spec = field(&["4_09", "4_09"]);
    for unit in spec["players"][0]["units"].as_array_mut().unwrap() {
        unit["standIn"] = json!(true);
    }
    spec["routes"][0]["start"] = json!([10, 3]);
    check_hit_rate(&spec, 0.81, false);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn crownslayer_smokes_multiply_hit_rates() {
    let mut spec = pair("char_1502_crosly", 0);
    spec["routes"][0]["start"] = json!([10, 2]);
    check_hit_rate(&spec, 0.8 * 0.8, true);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ascalon_cloak_ranks_signed_additions() {
    let mut spec = pair("char_4132_ascln", 2);
    spec["players"][0]["units"][0]["chessId"] = json!("chess_char_5_diy1_a");
    spec["routes"][0]["start"] = json!([10, 2]);
    check_hit_rate(&spec, 0.85, true);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn reed_s3_burn_belongs_to_the_reed_who_hit() {
    let (mut b, e) = start(&pair("char_1020_reed2", 2));
    for i in 0..2 {
        b.gain_skill_points(i, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        assert!(b.activate_ready_skill(i, SkillActivation::StoredCharge));
    }
    step(&mut b, 30);
    skill_hit(&mut b, 0, e);
    let one = loss(&mut b, e, 30);
    assert!(one > 0.);
    skill_hit(&mut b, 1, e);
    check(loss(&mut b, e, 30), one * 2.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn pramanix_snow_damage_has_one_clock_per_enemy() {
    #[derive(Debug, Default)]
    struct Pulses(usize);
    let pulses = |count: usize| {
        let mut spec = pair("5_07", 1);
        for i in 0..2 {
            let u = &mut spec["players"][0]["units"][i];
            u["row"] = json!(9);
            u["col"] = json!(5 + i);
            u["chessId"] = json!("chess_char_5_07_b");
        }
        spec["routes"][0]["start"] = json!([9, 7]);
        let (mut b, e) = start(&spec);
        let p = b.range_tiles_of(0).find(|&p| b.battlefield().ground_terrain(p)
            && b.range_tiles_of(1).any(|q| p == q)).unwrap();
        b.reposition_enemy(e, (p.1 as f64, p.0 as f64));
        b.hooks_mut().on_damage_hit.on(0, false, |b, _, hit| {
            if hit.tags.contains(&"skill") && hit.tags.contains(&"snow") {
                b.content_mut().get_or_default::<Pulses>().0 += 1;
            }
        });
        for i in 0..count {
            b.gain_skill_points(i, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
            assert!(b.activate_ready_skill(i, SkillActivation::StoredCharge));
        }
        step(&mut b, 450);
        b.content().get::<Pulses>().unwrap().0
    };
    let one = pulses(1);
    assert!(one > 0);
    assert_eq!(pulses(2), one);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn chen_dash_death_awards_one_extra_slash() {
    #[derive(Default, Debug)]
    struct Slashes(usize);
    let slashes = |kill: bool| {
        let mut spec = pair("char_1050_chen3", 1);
        spec["spawns"][0]["count"] = json!(2);
        spec["routes"][0]["start"] = json!([10, 2]);
        let (mut b, e) = start(&spec);
        let other = b.actors().iter().enumerate().find(|(j, a)| *j != e && a.is_enemy() && a.is_alive()).unwrap().0;
        b.reposition_enemy(e, (2., 10.));
        b.reposition_enemy(other, (3., 10.));
        b.hooks_mut().on_damage_hit.on(0, false, |b, _, hit| {
            if hit.tags.contains(&"chen3:slash") {
                b.content_mut().get_or_default::<Slashes>().0 += 1;
            }
        });
        for i in 0..2 {
            b.gain_skill_points(i, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
            assert!(b.activate_ready_skill(i, SkillActivation::StoredCharge));
        }
        step(&mut b, 23);
        assert_eq!(b.content().get::<Slashes>().unwrap().0, 2);
        if kill {
            b.deal_damage(e, crate::support::ordinary_damage(None, DamageType::True, 1e9));
        }
        step(&mut b, 160);
        b.content().get::<Slashes>().unwrap().0
    };
    assert_eq!(slashes(true), slashes(false) + 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn leizi_current_bounces_off_a_grounded_clone() {
    #[derive(Default, Debug)]
    struct Hits(usize);
    let mut spec = pair("char_1043_leizi2", 2);
    for (i, (r, c)) in [(9, 3), (10, 4)].into_iter().enumerate() {
        spec["players"][0]["units"][i]["row"] = json!(r);
        spec["players"][0]["units"][i]["col"] = json!(c);
    }
    spec["routes"][0]["start"] = json!([9, 4]);
    let (mut b, e) = start(&spec);
    b.hooks_mut().on_damage_hit.on(0, false, |b, _, d| {
        if d.source == Some(0) && d.tags.contains(&"leizi2:current") {
            b.content_mut().get_or_default::<Hits>().0 += 1;
        }
    });
    for i in 0..2 {
        b.gain_skill_points(i, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        assert!(b.activate_ready_skill(i, SkillActivation::StoredCharge));
    }
    step(&mut b, 30);
    assert_eq!(b.content().get::<Hits>().unwrap().0, 1);
    b.actor_mut(e).set_position((4., 10.));
    step(&mut b, 20);
    assert_eq!(b.content().get::<Hits>().unwrap().0, 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn silverash_opening_points_are_unique() {
    let points = |second: &str| {
        let (mut b, _) = start(&field(&["5_08", second, "1_12"]));
        b.retreat(2, DeathReason::Retreat, false, false);
        b.actor_mut(2).set_base_deployment_cost(0.);
        b.actor_mut(2).set_sp_cost(100.);
        assert!(b.redeploy_operator(2, None, None));
        b.actors()[2].skill_points()
    };
    let base = points("2_03");
    assert!(base >= 4.);
    check(points("5_08"), base);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn silverash_first_swap_is_shared_across_casters() {
    let mut spec = field(&["5_08", "5_08", "3_17", "4_24"]);
    spec["routes"][0]["start"] = json!([10, 3]);
    for i in 0..2 {
        spec["players"][0]["units"][i]["skillIndex"] = json!(2);
    }
    let (mut b, _) = start(&spec);
    for j in [2, 3] {
        b.retreat(j, DeathReason::Retreat, false, false);
    }
    let costs = |b: &Battle| [2, 3].map(|j| b.actors()[j].redeployment_cost());
    let before = costs(&b);
    assert_ne!(before[0], before[1]);
    for i in 0..2 {
        if i == 1 {
            for j in [2, 3] {
                assert!(b.redeploy_operator(j, None, None));
                b.retreat(j, DeathReason::Retreat, false, false);
            }
        }
        b.gain_skill_points(i, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        assert!(b.activate_ready_skill(i, SkillActivation::StoredCharge));
        step(&mut b, 30);
        if i == 1 {
            assert_eq!(costs(&b)[0] < costs(&b)[1], before[0] < before[1]);
            continue;
        }
        assert!(if before[0] < before[1] { costs(&b)[0] > costs(&b)[1] } else { costs(&b)[0] < costs(&b)[1] });
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn phantom_dream_checks_enemy_attack_once() {
    let mut spec = pair("6_07", 0);
    spec["players"][0]["units"][1]["chessId"] = json!("chess_char_6_07_b");
    for i in 0..2 {
        spec["players"][0]["units"][i]["row"] = json!(9);
        spec["players"][0]["units"][i]["col"] = json!(4 + i);
    }
    spec["enemyOverrides"]["enemy_1007_slime"]["stats"]["atk"] = json!(100.);
    let mut tank = field(&["3_26"])["players"][0]["units"][0].take();
    tank["uid"] = json!(3);
    tank["row"] = json!(9);
    tank["col"] = json!(6);
    spec["players"][0]["units"].as_array_mut().unwrap().push(tank);
    spec["routes"][0]["start"] = json!([9, 8]);
    let (mut b, e) = start(&spec);
    step(&mut b, 20);
    b.reposition_enemy(e, (6., 9.));
    b.search_blockees(2);
    assert!(b.actors()[2].is_blocking());
    #[derive(Default, Debug)]
    struct Gauge(f64);
    b.hooks_mut().on_enemy_attack_start.on(100, false, |b, j, _| {
        b.actor_mut(j).reset_element_gauges();
    });
    b.hooks_mut().on_enemy_attack_start.on(-100, false, |b, j, _| {
        let gauge = b.actors()[j].element_gauge("neural");
        b.content_mut().insert(Gauge(gauge));
    });
    for _ in 0..150 {
        step(&mut b, 1);
        if b.content().get::<Gauge>().is_some() {
            break;
        }
    }
    check(b.content().get::<Gauge>().unwrap().0, 90.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn phantom_theatres_share_break_recovery() {
    let mut spec = pair("6_07", 2);
    spec["routes"][0]["start"] = json!([10, 3]);
    let (mut b, e) = start(&spec);
    for i in 0..2 {
        b.gain_skill_points(i, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        assert!(b.activate_ready_skill(i, SkillActivation::StoredCharge));
    }
    step(&mut b, 35);
    let mut burst = Buff::new("neuralBurst", Value::Null);
    burst.left = 10.;
    b.actor_mut(e).put(burst);
    step(&mut b, 6);
    check(b.actors()[e].buff("neuralBurst").unwrap().left, 9.7);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn phantom_theatres_share_the_neural_pulse() {
    #[derive(Default, Debug)]
    struct Hits(usize);
    let (mut b, e) = start(&pair("6_07", 2));
    b.hooks_mut().on_element_hit.on(0, false, |b, _, d| {
        if d.tags.contains(&"phatm2:theatre") {
            b.content_mut().get_or_default::<Hits>().0 += 1;
        }
    });
    for i in 0..2 {
        b.gain_skill_points(i, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        assert!(b.activate_ready_skill(i, SkillActivation::StoredCharge));
    }
    step(&mut b, 30);
    for i in 0..2 {
        let mut hit = crate::support::ordinary_damage(Some(i), DamageType::Element, 10.);
        hit.element = Some("neural");
        b.deal_damage(e, hit);
    }
    step(&mut b, 5);
    assert_eq!(b.content().get::<Hits>().unwrap().0, 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn brigid_cuts_do_not_pulse_twice_on_one_target() {
    #[derive(Debug, Default)]
    struct Hits(usize);
    let hits = |count: usize| {
        let mut spec = pair("3_15", 1);
        spec["players"][0]["units"][1]["row"] = json!(9);
        spec["players"][0]["units"][1]["col"] = json!(1);
        spec["routes"][0]["start"] = json!([10, 3]);
        let (mut b, _) = start(&spec);
        b.hooks_mut().on_damage_hit.on(0, false, |b, _, hit| {
            if hit.tags.contains(&"brigid:cut") {
                b.content_mut().get_or_default::<Hits>().0 += 1;
            }
        });
        for i in 0..count {
            b.gain_skill_points(i, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
            assert!(b.activate_ready_skill(i, SkillActivation::StoredCharge));
        }
        for _ in 0..90 {
            step(&mut b, 1);
            if b.content().get::<Hits>().is_some() {
                break;
            }
        }
        step(&mut b, 16);
        b.content().get::<Hits>().unwrap().0
    };
    let one = hits(1);
    assert!(one > 0);
    assert_eq!(hits(2), one);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn crownslayer_mark_blocks_another_module_on_entry() {
    let duration = |marked: bool| {
        let mut spec = pair("char_1502_crosly", 0);
        spec["players"][0]["units"][1]["diy"]["uniEquipId"] = json!("uniequip_003_crosly");
        let (mut b, e) = start(&spec);
        b.retreat(1, DeathReason::Retreat, false, false);
        if marked {
            assert!(b.deal_damage(0, crate::support::ordinary_damage(Some(e), DamageType::True, 100.)) > 0.);
        }
        assert!(b.redeploy_operator(1, None, None));
        step(&mut b, 3);
        assert!(b.status(1, e, Status::Stun, 1.));
        b.actors()[e].buff(Status::Stun.key()).unwrap().left
    };
    assert!(duration(false) > 1.);
    check(duration(true), 1.);
}

fn add_devices(spec: &mut Value, key: &str, cols: [i32; 2]) {
    for (i, col) in cols.into_iter().enumerate() {
        let mut token = crate::summon_field::token(key, col);
        token["ownerUid"] = json!(i + 1);
        token["uid"] = json!(i + 3);
        spec["players"][0]["units"].as_array_mut().unwrap().push(token);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn phantom_call_responds_to_another_callers_lure() {
    let mut spec = pair("6_07", 1);
    add_devices(&mut spec, "token_10054_phatm2_encdool", [5, 7]);
    spec["routes"][0]["start"] = json!([9, 6]);
    let (mut b, e) = start(&spec);
    let (first, second) = (2, 3);
    assert!(b.actors()[first].is_alive() && b.actors()[second].is_alive());
    assert!(b.status(first, e, Status::Attract, 5.));
    b.reposition_enemy(e, (7., 9.));
    step(&mut b, 2);
    assert!(b.actors()[first].is_alive());
    assert!(!b.actors()[second].is_alive());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wang_stones_link_only_with_the_same_skill() {
    let fires = |other: usize| {
        let mut spec = pair("char_2027_wang", 0);
        spec["players"][0]["units"][1]["diy"]["skillIndex"] = json!(other);
        spec["players"][0]["units"][1]["skillIndex"] = json!(other);
        for (i, (r, c)) in [(9, 4), (10, 5)].into_iter().enumerate() {
            spec["players"][0]["units"][i]["row"] = json!(r);
            spec["players"][0]["units"][i]["col"] = json!(c);
        }
        spec["routes"][0]["start"] = json!([9, 8]);
        add_devices(&mut spec, "token_10064_wang_stone1", [5, 6]);
        let (mut b, e) = start(&spec);
        let first = 2;
        assert!(b.actors()[first].is_alive() && b.actors()[3].is_alive());
        b.reposition_enemy(e, (5., 9.));
        step(&mut b, 12);
        !b.actors()[first].is_alive()
    };
    assert!(!fires(1));
    assert!(fires(0));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_waiting_pulse_keeps_no_time() {
    #[derive(Default, Debug)]
    struct Pulses(Vec<(u32, Option<usize>)>);
    let pulses = |second: f64, leave: Option<u32>| {
        let (mut b, e) = start(&field(&["2_03", "2_03"]));
        let clock = Cadence::delayed(0.25).ticker(0., |b, _, buff| {
            let at = b.tick;
            b.content_mut().get_or_default::<Pulses>().0.push((at, buff.source));
        });
        let from = b.tick;
        b.apply_strongest_ticking(e, "test:pulse", 1., 0., Value::Null, Some(0), Some(clock));
        step(&mut b, 6);
        b.apply_strongest_ticking(e, "test:pulse", second, 0., Value::Null, Some(1), Some(clock));
        for t in 6..60 {
            if leave == Some(t) {
                b.withdraw_strongest(e, "test:pulse", 0);
            }
            step(&mut b, 1);
        }
        let seen = &b.content().get::<Pulses>().unwrap().0;
        seen.iter().map(|&(at, source)| (at - from, source.unwrap())).collect::<Vec<_>>()
    };
    let alone = pulses(1., None);
    assert_eq!(alone.len(), 4);
    assert!(alone.iter().all(|p| p.1 == 0));
    let next = pulses(2., Some(10));
    let own: Vec<_> = next.iter().filter(|p| p.1 == 1).map(|p| p.0).collect();
    assert!((17..=18).contains(&own[0]), "{next:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_first_of_two_overlapping_snows_alone_hits_and_is_trodden_away() {
    #[derive(Debug, Default)]
    struct Hits(Vec<usize>);
    let mut spec = pair("5_07", 1);
    for i in 0..2 {
        let u = &mut spec["players"][0]["units"][i];
        u["row"] = json!(9);
        u["col"] = json!(5 + i);
        u["chessId"] = json!("chess_char_5_07_b");
    }
    spec["routes"][0]["start"] = json!([9, 7]);
    let (mut b, e) = start(&spec);
    b.hooks_mut().on_damage_hit.on(0, false, |b, _, hit| {
        if hit.tags.contains(&"talent") && hit.tags.contains(&"snow") {
            b.content_mut().get_or_default::<Hits>().0.push(hit.source.unwrap());
        }
    });
    let hits = |b: &Battle| b.content().get::<Hits>().map_or(Vec::new(), |h| h.0.clone());
    let both = |b: &Battle| b.range_tiles_of(0).find(|&p| b.battlefield().ground_terrain(p)
        && b.range_tiles_of(1).any(|q| p == q)).unwrap();
    // Park the enemy off the snow until both have laid theirs.
    step(&mut b, 200);
    b.reposition_enemy(e, (15., 9.));
    step(&mut b, 1);
    let before = hits(&b).len();
    let p = both(&b);
    b.reposition_enemy(e, (p.1 as f64, p.0 as f64));
    step(&mut b, 1);
    assert_eq!(hits(&b)[before..], [0]);
    // Leaving takes away the first snow only, so the second one meets it next.
    b.reposition_enemy(e, (15., 9.));
    step(&mut b, 1);
    b.reposition_enemy(e, (p.1 as f64, p.0 as f64));
    step(&mut b, 1);
    assert_eq!(hits(&b)[before..], [0, 1]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn specter_stand_pulses_from_each_enemy_entry() {
    use crate::operator_field::{scenario, enemy, advance};
    let mut b = scenario("chess_char_4_10_a", 0, 1, None, 20, |_| {});
    let e = enemy(&b);
    b.reposition_enemy(e, (10., 9.));
    b.deal_damage(0, crate::support::ordinary_damage(Some(e), DamageType::True, 1e6));
    advance(&mut b, 50);
    let hp = b.actors()[e].hp();
    b.reposition_enemy(e, (7., 9.));
    advance(&mut b, 24);
    assert_eq!(b.actors()[e].hp(), hp);
    advance(&mut b, 6);
    let first = b.actors()[e].hp();
    assert!(first < hp);
    advance(&mut b, 30);
    assert!((2. * first - hp - b.actors()[e].hp()).abs() < 1e-6);
}
