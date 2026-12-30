//! Which stage of a hit each effect works on: calculation from the attack, output, or after it settled.
use crate::equipment_field::{enemy, setup};
use crate::operator_field::{cast, scenario};
use crate::support;
use serde_json::{Value, json};
use simcore_engine::engine::{AttackType, DamagePath, Battle, Buff, DamageEvent, Flag};
use simcore_model::combat::DamageType;

const OP: &str = "chess_char_1_07_a";
/// 动能单手弩: 30% for ATK +30%; every roll succeeds here.
const CROSSBOW: &str = "chess_item_4_13_e_a";
/// 双模机械臂
const WEAK_ARM: &str = "chess_item_5_01_e_a";

fn start(spec: &Value) -> Battle {
    start_with(spec, |_| {})
}

fn start_with(spec: &Value, edit: impl FnOnce(&mut Value)) -> Battle {
    let mut data = support::pack().resolve(spec).unwrap();
    data["effect"] = support::pack().effects().clone();
    data["effect"]["equipment"][CROSSBOW]["buffs"][0]["p"]["prob"] = json!(1.);
    edit(&mut data["effect"]);
    let mut b = support::build(spec, &data).unwrap();
    for _ in 0..5 {
        support::step(&mut b).unwrap();
    }
    b
}

/// 驱逐者警棍: 30% more damage to a target under a resistible status.
const BATON: &str = "chess_item_4_12_e_a";
/// 瓶装烈性反应: 30% more damage to a target in an elemental burst.
const BOTTLE: &str = "chess_item_5_10_e_a";
/// 骨刺刀: arts damage of 25% ATK after each hit.
const KNIFE: &str = "chess_item_3_14_e_a";

fn worn(items: &[&str]) -> (Battle, usize) {
    let b = start(&setup(OP, items));
    let e = enemy(&b);
    (b, e)
}

fn close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-6, "{actual} != {expected}");
}

fn arts(amount: f64) -> DamageEvent {
    crate::support::ordinary_damage(Some(0), DamageType::Arts, amount)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn calculation_effects_leave_precomputed_damage_alone() {
    let precomputed = |amount| {
        DamageEvent::from_value(0, DamageType::Arts, amount, DamagePath::NotApplicable, AttackType::Normal)
    };
    let (mut b, e) = worn(&[CROSSBOW]);
    close(b.deal_damage(e, arts(1000.)), 1300.);
    close(b.deal_damage(e, precomputed(1000.)), 1000.);
    let (mut b, e) = worn(&[WEAK_ARM]);
    b.actor_mut(e).put(Buff::new("test:res", json!({"resFlat": 60.})));
    close(b.deal_damage(e, arts(1000.)), 1000.);
    close(b.deal_damage(e, precomputed(1000.)), 400.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn skipped_damage_keeps_the_calculation_of_its_source() {
    let tick = |items: &[&str]| {
        let (mut b, e) = worn(items);
        b.actor_mut(e).put(Buff::new("test:res", json!({"resFlat": 60.})));
        b.deal_skipped_damage(e, arts(1000.))
    };
    close(tick(&[]), 400.);
    close(tick(&[CROSSBOW]), 520.);
    close(tick(&[WEAK_ARM]), 1000.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn weak_damage_compares_without_the_arts_addition_of_the_target() {
    let (mut b, e) = worn(&[WEAK_ARM]);
    let mods = json!({"defFlat": 100., "resFlat": 30., "artsAttackAddition": 165.});
    b.actor_mut(e).put(Buff::new("test:guard", mods));
    close(b.deal_damage(e, arts(500.)), 400.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn bubble_counter_is_precomputed() {
    let mut spec = setup("chess_char_2_03_a", &[WEAK_ARM]);
    spec["players"][0]["units"][0]["skillIndex"] = json!(1);
    let mut b = start(&spec);
    let e = enemy(&b);
    b.actor_mut(e).put(Buff::new("test:def", json!({"defFlat": 1e6})));
    crate::spell_field::cast(&mut b);
    b.hooks_mut().on_damage_applied.on(0, false, |b, _, d, amount, _| {
        if d.tags.contains(&"counter") {
            assert_eq!(d.kind, DamageType::Phys);
            b.content_mut().insert(amount / d.amount);
        }
    });
    b.deal_damage(0, crate::support::ordinary_damage(Some(e), DamageType::True, 1.));
    close(*b.content().get::<f64>().unwrap(), 0.05);
}

/// The damage of each event of `tag` that unit 0 deals in one 1000-damage hit.
fn riders(items: &[&str], tag: &'static str, prepare: fn(&mut Battle, usize)) -> Vec<f64> {
    #[derive(Debug)]
    struct Riders(&'static str, Vec<f64>);
    let (mut b, e) = worn(items);
    prepare(&mut b, e);
    let atk = b.actors()[0].attack();
    b.content_mut().insert(Riders(tag, Vec::new()));
    b.hooks_mut().on_damage_applied.on(0, false, |b, _, d, amount, _| {
        let riders = b.content_mut().get_mut::<Riders>().unwrap();
        if d.tags.contains(&riders.0) {
            riders.1.push(amount);
        }
    });
    b.deal_damage(e, arts(1000.));
    let riders = &b.content().get::<Riders>().unwrap().1;
    riders.iter().map(|amount| amount / atk).collect()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn item_damage_takes_the_bonuses_of_the_other_items() {
    let burst = |b: &mut Battle, e: usize| {
        let mut buff = Buff::new("test:burst", Value::Null);
        buff.flags = json!({"burstLock": true});
        b.actor_mut(e).put(buff);
    };
    let stun = |b: &mut Battle, e: usize| {
        b.status(0, e, simcore_model::combat::Status::Stun, 9.);
    };
    let plain = |_: &mut Battle, _: usize| {};
    for (item, prepare, expected) in [
        (None, plain as fn(&mut Battle, usize), 0.25),
        (Some(CROSSBOW), plain, 0.325),
        (Some(BOTTLE), burst, 0.325),
        (Some(BATON), stun, 0.325),
    ] {
        let items: Vec<_> = [KNIFE].into_iter().chain(item).collect();
        let hits = riders(&items, "item:bone", prepare);
        assert_eq!(hits.len(), 1, "{item:?}");
        close(hits[0], expected);
    }
}

/// `id` against an elite that dodges every physical and arts hit.
fn against_dodge(id: &str, skill: usize, module: Option<&str>) -> (Battle, usize) {
    let mut b = scenario(id, skill, 1, module, 20, |spec| {
        spec["spawns"][0]["enemyKey"] = json!("enemy_1072_dlancer");
        spec["enemyOverrides"] =
            json!({"enemy_1072_dlancer":{"stats":{"atk":0,"maxHp":1e6,"moveSpeed":0.001}}});
    });
    let e = enemy(&b);
    evade(&mut b, e);
    (b, e)
}

fn activate(b: &mut Battle) {
    if !b.actors()[0].active {
        cast(b);
    }
}

fn evade(b: &mut Battle, i: usize) {
    let dodge = Buff::new("test:dodge", json!({"dodgePhys": 1., "dodgeArts": 1.}));
    b.actor_mut(i).put(dodge);
}

fn attack(b: &Battle, source: usize, kind: DamageType) -> DamageEvent {
    let mut hit = crate::support::ordinary_damage(Some(source), kind, 1000.);
    hit = b.unit_attack(source).bind(hit);
    hit.path = DamagePath::Melee;
    hit
}

fn held(b: &Battle, i: usize, key: &str) -> bool {
    b.actors()[i].buffs().iter().any(|buff| buff.key == key)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_dodged_attack_still_leaves_its_effects() {
    let (mut b, e) = against_dodge("char_4132_ascln", 0, None);
    assert_eq!(b.deal_damage(e, attack(&b, 0, DamageType::Arts)), 0.);
    assert!(held(&b, e, "ascln:dread"));

    let (mut b, e) = against_dodge("char_1028_texas2", 0, None);
    activate(&mut b);
    b.deal_damage(e, attack(&b, 0, DamageType::Phys));
    assert!(held(&b, e, "texas2:drizzleDot:1") && held(&b, e, "silence"));

    let (mut b, e) = against_dodge("char_134_ifrit", 0, Some("uniequip_003_ifrit"));
    let mut gauge = crate::support::ordinary_damage(Some(0), DamageType::Element, 1e5);
    gauge.element = Some("burn");
    b.deal_damage(e, gauge);
    let hp = b.actors()[e].hp();
    assert_eq!(b.deal_damage(e, attack(&b, 0, DamageType::Arts)), 0.);
    assert!(b.actors()[e].hp() < hp);

    let (mut b, e) = against_dodge("char_2013_cerber", 0, None);
    b.actor_mut(e).remove("test:dodge");
    b.actor_mut(e).put(Buff::new("test:dodge", json!({"dodgePhys": 1.})));
    let hp = b.actors()[e].hp();
    b.deal_damage(e, attack(&b, 0, DamageType::Phys));
    assert!(b.actors()[e].hp() < hp);

    for (id, module) in [
        ("chess_char_4_02_b", "uniequip_003_amgoat"),
        ("char_2013_cerber", "uniequip_003_cerber"),
        ("chess_char_4_18_b", "uniequip_003_heyak"),
        ("chess_char_6_08_b", "uniequip_003_logos"),
    ] {
        let (mut b, e) = against_dodge(id, 2, Some(module));
        // The running skill takes no SP.
        while b.actors()[0].active {
            crate::operator_field::advance(&mut b, 1);
        }
        let sp = b.actors()[0].skill_points();
        b.deal_damage(e, attack(&b, 0, DamageType::Arts));
        assert_eq!(b.actors()[0].skill_points() - sp, 1., "{id}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_dodged_strike_still_marks_its_target() {
    let (mut b, _) = against_dodge("char_1502_crosly", 2, None);
    activate(&mut b);
    b.content_mut().insert(Vec::<f64>::new());
    b.hooks_mut().on_attack.on(0, false, |b, i, targets, _, _| {
        if i == 0 && !targets.is_empty() {
            let now = b.time();
            b.content_mut().get_mut::<Vec<f64>>().unwrap().push(now);
        }
    });
    crate::operator_field::advance(&mut b, 400);
    let strikes = b.content().get::<Vec<f64>>().unwrap();
    assert!(strikes.len() > 1);
    assert!(strikes.windows(2).all(|w| w[1] - w[0] > 6.), "{strikes:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn items_trigger_on_outgoing_damage() {
    // 灼燃维式重锤: 10% of the calculated arts damage as burn buildup, whatever the target takes of it.
    let gauge = |dodged: bool| {
        let (mut b, e) = worn(&["chess_item_4_05_e_a"]);
        if dodged {
            evade(&mut b, e);
        }
        b.deal_damage(e, arts(1000.));
        b.actors()[e].element_gauge("burn")
    };
    assert!(gauge(false) > 0.);
    assert_eq!(gauge(true), gauge(false));
    // 天马之耀: 30% of the attack as true damage.
    let (mut b, e) = worn(&["chess_item_6_12_e_a"]);
    evade(&mut b, e);
    let hp = b.actors()[e].hp();
    b.deal_damage(e, attack(&b, 0, DamageType::Phys));
    close(hp - b.actors()[e].hp(), 300.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn siracusa_assassins_strike_through_a_dodge() {
    let mut spec = setup("chess_char_2_08_a", &[]);
    spec["players"][0]["bonds"] =
        json!({"siracusaShip":{"active":true,"tier":2,"count":6,"layers":10}});
    let mut b = start_with(&spec, |effect| {
        effect["synergies"]["siracusaShip"]["buffs"][0]["p"]["prob"] = json!(1.);
    });
    let e = enemy(&b);
    evade(&mut b, e);
    let hp = b.actors()[e].hp();
    b.deal_damage(e, attack(&b, 0, DamageType::Phys));
    close(hp - b.actors()[e].hp(), 5500. * 1.5);
    assert!(b.actors()[e].flag(Flag::Fear));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_hit_the_tea_set_turns_away_still_sets_off_effects_on_output() {
    let tea = |b: &mut Battle, e: usize| {
        let mut buff = Buff::new("test:tea", Value::Null);
        buff.persist = true;
        buff.flags = json!({"hitCountArts": true});
        b.actor_mut(e).put(buff);
    };
    let struck = |b: &mut Battle, e: usize, kind: DamageType| {
        tea(b, e);
        let hp = b.actors()[e].hp();
        b.deal_damage(e, attack(b, 0, kind));
        hp - b.actors()[e].hp()
    };
    let (mut b, e) = worn(&["chess_item_6_12_e_a"]);
    close(struck(&mut b, e, DamageType::Phys), 1.);
    let mut spec = setup("chess_char_2_08_a", &[]);
    spec["players"][0]["bonds"] =
        json!({"siracusaShip":{"active":true,"tier":2,"count":6,"layers":10}});
    let mut b = start_with(&spec, |effect| {
        effect["synergies"]["siracusaShip"]["buffs"][0]["p"]["prob"] = json!(1.);
    });
    let e = enemy(&b);
    close(struck(&mut b, e, DamageType::Phys), 1.);
    // 骨刺刀 waits for the hit to settle.
    let (mut b, e) = worn(&[KNIFE]);
    close(struck(&mut b, e, DamageType::Phys), 0.);
    let (mut b, e) = worn(&[KNIFE]);
    close(struck(&mut b, e, DamageType::Arts), 2.);
}

// The first hit's buff of 冲锋 spends the charge, and the shell leaves its fire, on a target that dodges the attack.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_dodged_enemy_attack_still_spends_its_charge_and_leaves_its_fire() {
    let field = |key: &str| {
        let mut b = scenario("chess_char_1_16_a", 0, 1, None, 5, |spec| {
            spec["routes"][0]["start"] = json!([9, 8]);
            spec["spawns"][0]["enemyKey"] = json!(key);
        });
        evade(&mut b, 0);
        let e = enemy(&b);
        (b, e)
    };
    let (mut b, e) = field("enemy_1072_dlancer");
    crate::operator_field::advance(&mut b, 20);
    assert!(held(&b, e, "ab:rush"));
    let blow = b.begin_enemy_attack(e, DamageType::Phys);
    b.deal_damage(0, blow.damage(DamageType::Phys, 1000., DamagePath::Melee, AttackType::Normal));
    assert!(!held(&b, e, "ab:rush"));

    let (mut b, e) = field("enemy_10122_uacann_2");
    b.actor_mut(0).remove("test:dodge");
    b.actor_mut(0).put(Buff::new("test:dodge", json!({"dodgePhys": 1.})));
    b.content_mut().insert(0usize);
    b.hooks_mut().on_damage_applied.on(0, false, |b, _, d, _, _| {
        if d.tags.contains(&"burning") {
            *b.content_mut().get_mut::<usize>().unwrap() += 1;
        }
    });
    let blow = b.begin_enemy_attack(e, DamageType::Phys);
    b.deal_damage(0, blow.damage(DamageType::Phys, 1000., DamagePath::Melee, AttackType::Normal));
    crate::operator_field::advance(&mut b, 32);
    assert!(*b.content().get::<usize>().unwrap() > 0);
}
