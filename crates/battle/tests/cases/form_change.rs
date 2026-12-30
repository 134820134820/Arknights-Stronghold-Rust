use crate::attack_field::{field, op, step};
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, SpGainOptions, SpSource};
use simcore_model::combat::DamageType;

fn felled(id: &str, skill: usize) -> Battle {
    let mut b = field(vec![op(id, skill, 4)], 9, 1);
    b.gain_skill_points(0, 5., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    let mut cheer = Buff::new("test:cheer", json!({"atkPct": 0.45}));
    cheer.left = 15.;
    b.actor_mut(0).put(cheer);
    let mut gear = Buff::new("test:gear", json!({"atkPct": 0.1}));
    gear.persist = true;
    b.actor_mut(0).put(gear);
    assert!(sp(&b) >= 5.);
    b.deal_damage(0, crate::support::ordinary_damage(None, DamageType::True, 1e6));
    assert!(b.actors()[0].is_alive());
    b
}

fn sp(b: &Battle) -> f64 {
    b.actors()[0].skill_points()
}

fn has(b: &Battle, key: &str) -> bool {
    b.actors()[0].buffs().iter().any(|buff| buff.key == key)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_doll_takes_neither_skill_points_nor_passing_effects() {
    for id in ["chess_char_3_23_a", "chess_char_4_10_a"] {
        let mut b = felled(id, 1);
        assert_eq!(sp(&b), 0., "{id}");
        assert!(!has(&b, "test:cheer") && has(&b, "test:gear"), "{id}");
        step(&mut b, 5);
        assert!(has(&b, "trait:substitute"), "{id}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn blaze_falls_without_passing_effects_and_keeps_her_skill_points() {
    let b = felled("chess_char_6_02_a", 0);
    assert!(sp(&b) >= 5.);
    assert!(!has(&b, "test:cheer") && has(&b, "test:gear"));
}
