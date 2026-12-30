use crate::damage_field::{field, start};
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff};
use simcore_model::combat::DamageType;

fn guard(kind: &str) -> Buff {
    let mut guard = Buff::new("test:guard", Value::Null);
    match kind {
        "dodge" => return Buff::new("test:guard", json!({"dodgeArts":1.})),
        "layer" => guard.shield = 9,
        "block" => guard.injury.block_probability = 1.,
        "barrier" => guard.set_absorption(1e6),
        _ => {}
    }
    guard
}

fn strike(b: &mut Battle, enemy: usize) -> f64 {
    b.deal_damage(0, crate::support::ordinary_damage(Some(enemy), DamageType::Arts, 100.))
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn stopped_hits_still_stack_czerny_and_chill_for_sbell() {
    for kind in ["dodge", "layer", "block", "barrier"] {
        let mut spec = field(&["3_01"]);
        spec["players"][0]["units"][0]["skillIndex"] = json!(1);
        let (mut b, enemy) = start(&spec);
        b.actor_mut(0).resume_skill_without_events();
        b.actor_mut(0).put(guard(kind));
        assert_eq!(strike(&mut b, enemy), 0., "{kind}");
        assert_eq!(strike(&mut b, enemy), 0., "{kind}");
        let stacks = b.actors()[0].buffs().iter().find(|f| f.key == "pianst:stack").map(|f| f.stacks);
        assert_eq!(stacks, Some(2), "{kind}");

        let (mut b, enemy) = start(&field(&["5_07"]));
        b.actor_mut(0).put(guard(kind));
        assert_eq!(strike(&mut b, enemy), 0., "{kind}");
        assert!(b.actors()[enemy].has_catalogue_status("cold"), "{kind}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn stead_members_answer_stopped_hits_with_damage_and_fragile() {
    for kind in ["none", "dodge", "layer", "block", "barrier"] {
        let mut spec = field(&["1_10", "3_01", "4_14"]);
        spec["players"][0]["bonds"] =
            json!({"steadShip":{"active":true,"tier":2,"count":3,"layers":0}});
        let (mut b, enemy) = start(&spec);
        b.actor_mut(0).put(guard(kind));
        let before = b.actors()[enemy].hp();
        strike(&mut b, enemy);
        assert!(b.actors()[enemy].hp() < before, "{kind}");
        assert!(b.actors()[enemy].has_catalogue_status("fragile"), "{kind}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn czerny_counts_normal_and_splash_without_a_source_filter() {
    use simcore_engine::engine::AttackType;
    let mut spec = field(&["3_01"]);
    spec["players"][0]["units"][0]["skillIndex"] = json!(1);
    let (mut b, enemy) = start(&spec);
    b.actor_mut(0).resume_skill_without_events();
    for (source, kind, expected) in [
        (None, AttackType::Normal, 1),
        (Some(0), AttackType::Splash, 2),
        (Some(enemy), AttackType::Buff, 2),
    ] {
        let mut hit = crate::support::ordinary_damage(source, DamageType::True, 10.);
        hit.attack_type = kind;
        b.deal_damage(0, hit);
        assert_eq!(b.actors()[0].buff("pianst:stack").map(|f| f.stacks), Some(expected));
    }
}
