use crate::damage_field::{check, field, loss, open_salt, start};
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, Buff, SkillActivation};
use simcore_model::combat::DamageType;

fn barrier(amount: f64) -> Buff {
    let mut barrier = Buff::new("test:barrier", Value::Null);
    barrier.set_absorption(amount);
    barrier
}

fn salted(stead: bool) -> (Battle, usize) {
    let mut spec = field(&["2_19", "1_16", "3_01", "1_10"]);
    spec["players"][0]["units"][0]["skillIndex"] = json!(1);
    if stead {
        spec["players"][0]["bonds"] =
            json!({"steadShip":{"active":true,"tier":2,"count":3,"layers":0}});
    }
    let (mut b, enemy) = start(&spec);
    b.actor_mut(1).put(Buff::new("test:unhealed", json!({"healingTakenMul":0.})));
    open_salt(&mut b);
    (b, enemy)
}

fn strike(b: &mut Battle, enemy: usize) -> f64 {
    let amount = b.actors()[1].defense() + 100.;
    b.deal_damage(1, crate::support::ordinary_damage(Some(enemy), DamageType::Phys, amount))
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn rosesa_defers_a_fifth_of_what_a_barrier_lets_through() {
    for (capacity, now, later) in [(0., 80., 20.), (90., 8., 2.), (100., 0., 0.)] {
        let (mut b, enemy) = salted(false);
        if capacity > 0. {
            b.actor_mut(1).put(barrier(capacity));
        }
        check(strike(&mut b, enemy), now);
        assert!(b.actors()[1].buffs().iter().all(|f| f.key != "test:barrier"));
        check(loss(&mut b, 1, 160), later);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn rosesa_defers_the_same_when_stead_members_share_the_rest() {
    let (mut b, enemy) = salted(true);
    let now = strike(&mut b, enemy);
    assert!(now < 79., "{now}");
    check(loss(&mut b, 1, 160), 20.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gavial_defers_only_what_an_older_barrier_lets_through() {
    let lost = |capacity: f64, amount: f64| {
        let mut spec = field(&["6_diy1"]);
        spec["players"][0]["units"][0]["diy"] = json!({"charId":"char_1026_gvial2","skillIndex":2});
        spec["players"][0]["units"][0]["skillIndex"] = json!(2);
        let (mut b, enemy) = start(&spec);
        if capacity > 0. {
            b.actor_mut(0).put(barrier(capacity));
        }
        b.add_skill_charge(0);
        assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
        b.deal_damage(0, crate::support::ordinary_damage(Some(enemy), DamageType::True, amount))
    };
    let bare = lost(0., 50.);
    assert!(bare > 0. && bare < 50., "{bare}");
    check(lost(150., 200.), bare);
}
