//! Two copies of one operator on one target. Some effects count once per source; the others share one.
use crate::damage_field::{check, field, hit, loss, start, step};
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff, DamageEvent, DeathReason, SkillActivation, SpGainOptions, SpSource, StatusEvent};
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
    let mut event = DamageEvent::new(Some(source), DamageType::True, 1.);
    event.is_attack = true;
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

// one for each source, multiplied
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
        b.deal_damage(e, DamageEvent::sourceless(DamageType::Phys, 1000., None, None))
    };
    let (one, two) = (taken(&["4_17"]), taken(&["4_17", "4_17"]));
    assert!(one > 1000.);
    check(two, one * one / 1000.);
}

// one for each source
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn two_tockas_shields_coexist() {
    let shields = |casters: &[usize]| {
        let (mut b, e) = start(&pair("5_25", 0));
        for &i in casters {
            b.gain_skill_points(i, 150., SpSource::Init, SpGainOptions::IGNORE_LOCK);
            assert!(b.activate_ready_skill(i, SkillActivation::StoredCharge));
        }
        step(&mut b, 45);
        for j in 0..2 {
            b.deal_damage(j, DamageEvent::new(Some(e), DamageType::True, 1.));
        }
        (0..2).map(|j| b.actors()[j].buffs().iter().map(Buff::absorption).sum::<f64>()).fold(0., f64::max)
    };
    let one = shields(&[0]);
    assert!(one > 0.);
    check(shields(&[0, 1]), 2. * one);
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
        b.deal_damage(i, DamageEvent::new(Some(e), DamageType::True, 200.));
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
        b.deal_damage(e, DamageEvent::sourceless(DamageType::True, 1000., None, None))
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
        b.deal_damage(0, DamageEvent::sourceless(DamageType::True, 100., None, None))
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
        b.deal_damage(victim, DamageEvent::new(Some(i), DamageType::True, 1e9));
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

// The bleed keeps the value it starts with.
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

// Shared.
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
        let mut event = DamageEvent::new(Some(0), DamageType::True, 1.);
        event.is_attack = true;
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
        b.deal_damage(i, DamageEvent::new(Some(e), DamageType::True, 1e6));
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
    // a share of the giver's max HP, not of the robbed one's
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
    b.deal_damage(2, DamageEvent::new(Some(e), DamageType::True, left));
    let next = worn(&b, 2);
    assert_eq!((next.len(), next[0].0), (1, 1));
    check(next[0].1, 2. * whole);
    // it loses its share once a second
    step(&mut b, 29);
    check(worn(&b, 2)[0].1, 2. * whole);
    step(&mut b, 2);
    assert!(worn(&b, 2)[0].1 < 2. * whole);
}
