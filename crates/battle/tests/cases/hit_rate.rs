use crate::attack_field::{op, scenario, step};
use crate::summon_field::enemies;
use serde_json::Value;
use simcore_engine::engine::{AttackType, Battle, Buff, DamagePath};
use simcore_model::combat::DamageType;

const SMOKE: &str = "test:smoke";

fn blind(b: &Battle, i: usize, _: DamageType) -> f64 {
    f64::from(u8::from(b.actors()[i].buffs().iter().any(|buff| buff.key == SMOKE)))
}

/// Whether the first attack lands, in smoke as it begins or only from its strike on.
fn lands(smoke_at_start: bool) -> bool {
    lands_with_insert(smoke_at_start, false)
}

fn lands_with_insert(smoke_at_start: bool, insert: bool) -> bool {
    let mut b = scenario(vec![op("chess_char_1_05_a", 0, 4)], "enemy_1225_dkmage", 9, 1);
    b.lower_accuracy(blind);
    let i = enemies(&b)[0];
    b.actor_mut(i).put(Buff::new("test:atk", serde_json::json!({"atkFlat": 500.})));
    let smoke = || {
        let mut buff = Buff::new(SMOKE, Value::Null);
        buff.persist = true;
        buff
    };
    if smoke_at_start {
        b.actor_mut(i).put(smoke());
    }
    b.reposition_enemy(i, (6., 9.));
    let locked = |b: &Battle| !b.dump()["actors"][i]["swingTargets"].as_array().unwrap().is_empty();
    while !locked(&b) {
        step(&mut b, 1);
    }
    if smoke_at_start {
        b.actor_mut(i).remove(SMOKE);
    } else {
        b.actor_mut(i).put(smoke());
    }
    if insert {
        b.begin_enemy_attack(i, DamageType::Arts);
    }
    let hp = b.actors()[0].hp();
    while locked(&b) {
        step(&mut b, 1);
    }
    step(&mut b, 25);
    b.actors()[0].hp() < hp
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_attack_keeps_the_hit_rate_it_began_with() {
    assert!(!lands(true));
    assert!(lands(false));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn miss_survives_nine_later_misses() {
    let mut b = scenario(vec![op("chess_char_1_05_a", 0, 4)], "enemy_1225_dkmage", 9, 1);
    let i = enemies(&b)[0];
    b.lower_accuracy(|_, _, _| 1.);
    let first = b.begin_enemy_attack(i, DamageType::Phys);
    for _ in 0..9 {
        b.begin_enemy_attack(i, DamageType::Phys);
    }
    let hit = first.damage(DamageType::Phys, 1000., DamagePath::Melee, AttackType::Normal);
    assert_eq!(b.deal_damage(0, hit), 0.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn miss_reaches_output_then_cancelled_landing() {
    #[derive(Debug, Default)]
    struct Stages(Vec<&'static str>);

    let mut b = scenario(vec![op("chess_char_1_05_a", 0, 4)], "enemy_1225_dkmage", 9, 1);
    let i = enemies(&b)[0];
    b.lower_accuracy(|_, _, _| 1.);
    b.hooks_mut().on_damage_output.on(0, false, |b, _, d, _| {
        assert!(!d.cancel);
        b.content_mut().get_or_default::<Stages>().0.push("output");
    });
    b.hooks_mut().on_damage_landing.on(0, false, |b, _, d, amount| {
        assert!(d.missed && d.cancel && d.tags.contains(&"cancelled"));
        assert_eq!(amount, 0.);
        b.content_mut().get_or_default::<Stages>().0.push("landing");
    });
    let first = b.begin_enemy_attack(i, DamageType::Phys);
    let hit = first.damage(DamageType::Phys, 1000., DamagePath::Melee, AttackType::Normal);
    let hp = b.actors()[0].hp();
    assert_eq!(b.deal_damage(0, hit), 0.);
    assert_eq!(b.actors()[0].hp(), hp);
    assert_eq!(b.content().get::<Stages>().unwrap().0, ["output", "landing"]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn inserted_attack_does_not_replace_the_windup_die() {
    assert!(!lands_with_insert(true, true));
    assert!(lands_with_insert(false, true));
}
